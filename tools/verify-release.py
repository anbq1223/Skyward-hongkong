#!/usr/bin/env python3
"""Read back a hongkong vendor_boot against the selected stock image (Python 3.11+)."""

import argparse
import hashlib
import io
import zipfile
import struct
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from root_assets import ASSETS, checked
from vendor_boot import PARTITION_SIZE, build_id, check_original, stock_metadata

PAGE = 4096
AVB_MAGIC = b"AVBf"
# The legacy LZ4 framing's magic number, 0x184C2102 little endian.
LZ4_LEGACY_MAGIC = b"\x02\x21\x4c\x18"
NEWC_MAGIC = b"070701"

S_IFMT = 0o170000
S_IFREG = 0o100000
S_IFDIR = 0o040000
S_IFLNK = 0o120000

RECOVERY = "system/bin/recovery"
PROP_DEFAULT = "prop.default"
# What the packer puts in besides the device's own extra files: the first
# program of the system installed beside this one, the phone's configuration,
# the two typefaces, logd's scheduling profiles and file transfer's init rules.
PACKED = [
    "skyward/system-init",
    "skyward/device.toml",
    *("skyward/" + name for name in ASSETS),
    "skyward/MiSansVF.ttf",
    "skyward/KirkMono-Regular.ttf",
    "skyward/KirkMono-OFL.txt",
    "system/etc/task_profiles.json",
    "system/etc/init/skyward-mtp.rc",
]
# Every command a stock recovery lacks, as links to the recovery binary, each
# started as the name it is linked under (crates/skyward-config/src/lib.rs,
# ramdisk::COMMANDS).
COMMANDS = ["7za", "avbctl", "resetprop", "unzip", "zstd"]


def lz4_block(src):
    """Unpack one LZ4 block, as lib/lz4 in the kernel does."""
    dst = bytearray()
    i, n = 0, len(src)
    while i < n:
        token = src[i]
        i += 1
        literals = token >> 4
        if literals == 15:
            while True:
                b = src[i]
                i += 1
                literals += b
                if b != 255:
                    break
        dst += src[i : i + literals]
        i += literals
        if i >= n:
            # The last sequence of a block may hold literals alone.
            break
        offset = src[i] | (src[i + 1] << 8)
        i += 2
        if offset == 0 or offset > len(dst):
            raise ValueError(f"a match at {i} reaches back {offset} bytes, past the {len(dst)} unpacked")
        length = token & 15
        if length == 15:
            while True:
                b = src[i]
                i += 1
                length += b
                if b != 255:
                    break
        length += 4
        at = len(dst) - offset
        for k in range(length):
            dst.append(dst[at + k])
    return bytes(dst)


def lz4_legacy(data):
    """Unpack an LZ4 legacy stream: the magic, then each block with its length before it."""
    if data[:4] != LZ4_LEGACY_MAGIC:
        raise ValueError(f"starts {data[:4].hex()}, not LZ4 legacy's 02214c18")
    out = bytearray()
    i = 4
    while i < len(data):
        if i + 4 > len(data):
            raise ValueError("the last block has no length before it")
        size = struct.unpack_from("<I", data, i)[0]
        i += 4
        if size == 0 and i == len(data):
            break
        # A block stored as it is has the top bit set, as the kernel reads it.
        stored = bool(size & 0x8000_0000)
        size &= 0x7FFF_FFFF
        block = data[i : i + size]
        if len(block) != size:
            raise ValueError(f"a block at {i} runs {size} bytes past the stream")
        i += size
        out += block if stored else lz4_block(block)
    return bytes(out)


class Entry:
    def __init__(self, name, mode, data):
        self.name = name
        self.mode = mode
        self.data = data

    def is_link(self):
        return self.mode & S_IFMT == S_IFLNK

    def is_file(self):
        return self.mode & S_IFMT == S_IFREG


def newc_entries(archive):
    """Every entry of a newc archive, its name, mode and data."""
    entries = []
    i = 0
    while True:
        if archive[i : i + 6] != NEWC_MAGIC:
            raise ValueError(f"no newc header at {i}")
        # The fields are hex text, eight characters each.
        fields = [int(archive[i + 6 + 8 * k : i + 14 + 8 * k], 16) for k in range(13)]
        mode, _, _, _, _, size, _, _, _, _, namesize, _ = fields[1:]
        name_at = i + 110
        name = archive[name_at : name_at + namesize - 1].decode("utf-8", "replace")
        i = (name_at + namesize + 3) & ~3
        data = archive[i : i + size]
        i = (i + size + 3) & ~3
        if name == "TRAILER!!!":
            return entries
        entries.append(Entry(name, mode, data))
        if i >= len(archive):
            raise ValueError("the archive ends before its trailer")


def elf_needed(data):
    """The libraries an ELF object asks for by name, or None when it is no ELF."""
    if len(data) < 64 or data[:4] != b"\x7fELF":
        return None
    # Only what a phone's recovery carries: 64-bit, little endian.
    if data[4] != 2 or data[5] != 1:
        return None
    shoff = struct.unpack_from("<Q", data, 0x28)[0]
    shentsize, shnum, _ = struct.unpack_from("<HHH", data, 0x3A)
    sections = []
    for k in range(shnum):
        at = shoff + k * shentsize
        sh_type = struct.unpack_from("<I", data, at + 4)[0]
        sh_offset = struct.unpack_from("<Q", data, at + 0x18)[0]
        sh_size = struct.unpack_from("<Q", data, at + 0x20)[0]
        sh_link = struct.unpack_from("<I", data, at + 0x28)[0]
        sections.append((sh_type, sh_offset, sh_size, sh_link))
    for sh_type, sh_offset, sh_size, sh_link in sections:
        if sh_type != 6:  # SHT_DYNAMIC
            continue
        _, str_offset, str_size, _ = sections[sh_link]
        needed = []
        for k in range(0, sh_size, 16):
            tag, value = struct.unpack_from("<qQ", data, sh_offset + k)
            if tag == 0:  # DT_NULL
                break
            if tag == 1:  # DT_NEEDED
                raw = data[str_offset + value : str_offset + str_size]
                needed.append(raw.split(b"\0")[0].decode("utf-8", "replace"))
        return needed
    return None


def require(ok, message):
    if not ok:
        raise ValueError(message)


def layout(img):
    """Return everything that must be invariant, and the decoded recovery files."""
    require(len(img) == PARTITION_SIZE and img[:8] == b"VNDRBOOT", "wrong size or image type")
    require(struct.unpack_from("<II", img, 8) == (4, PAGE), "expected vendor_boot v4")
    def page(n):
        return (n + PAGE - 1) & -PAGE
    size, = struct.unpack_from("<I", img, 24)
    h, dt = struct.unpack_from("<II", img, 2096)
    ts, count, step, bc = struct.unpack_from("<IIII", img, 2112)
    require(h == 2128 and count > 0 and step == 108 and ts == count * step, "unexpected header or table")
    d = PAGE + page(size)
    t = d + page(dt)
    b = t + page(ts)
    require(img[-64:-60] == AVB_MAGIC, "no AVB footer")
    length, offset, n = struct.unpack_from(">QQQ", img, len(img) - 52)
    require(length == offset == page(b + bc) and offset + n <= len(img) - PAGE, "invalid body length")
    vb, (size_at, digest_at, _) = stock_metadata(img)
    vb[digest_at:digest_at+32] = bytes(32)
    vb[size_at:size_at+8] = bytes(8)
    for left, right in [(h, PAGE), (PAGE+size, d), (d+dt, t), (t+ts, b), (b+bc, offset), (offset+n, len(img)-64)]:
        require(img.count(b"\0", left, right) == right - left, "unexpected bytes in image padding")
    fixed = [img[:24], img[28:h], img[d:d+dt], img[b:b+bc], vb, img[-64:-52], img[-36:]]
    cursor = 0
    entries = None
    for i in range(count):
        row = t + i * step
        length, start, kind = struct.unpack_from("<III", img, row)
        require(start == cursor and length and start + length <= size, "unexpected ramdisk layout")
        cursor += length
        fixed.append(img[row+8:row+step])
        data = img[PAGE+start:PAGE+cursor]
        if kind == 2:
            require(entries is None, "multiple recovery fragments")
            entries = newc_entries(lz4_legacy(data))
        else:
            fixed.append(data)
    require(cursor == size, "unaccounted ramdisk bytes")
    require(entries is not None, "no recovery fragment")
    files = {e.name: e for e in entries}
    require(len(entries) == len(files), "duplicate cpio entries")
    return fixed, files


def verify(stock, image, config):
    cfg = tomllib.loads(config.read_text(encoding="utf-8"))
    require(cfg["device"]["codename"] == "hongkong", "unexpected codename")
    source = stock.read_bytes()
    source_hash = hashlib.sha256(source).hexdigest()
    before, original = layout(source)
    check_original(original, original[PROP_DEFAULT].data)
    del source
    raw = image.read_bytes()
    after, files = layout(raw)
    require(before == after, "header, non-recovery fragments, DTB, bootconfig or AVB properties changed")
    print("OK  Layout, stock components and AVB digest")
    commands = {"system/bin/" + name for name in COMMANDS}
    require(set(files) == set(original) | set(PACKED) | commands | {"skyward"}, "unexpected file list")
    for name in ASSETS:
        entry = files["skyward/" + name]
        checked(name, entry.data)
        require(entry.mode == 0o100600, "wrong mode: " + name)
    print("OK  Pinned SukiSU Nova, KernelSU and Magisk assets")
    for key, old in original.items():
        if key in commands or key in (PROP_DEFAULT, RECOVERY):
            continue
        require((files[key].mode, files[key].data) == (old.mode, old.data), "changed stock file: " + key)
    for key in commands:
        require(files[key].is_link() and files[key].data == b"recovery", "invalid command link: " + key)
    embedded = tomllib.loads(files["skyward/device.toml"].data.decode("utf-8"))
    base = embedded.pop("image_base")
    require(embedded == cfg, "embedded configuration mismatch")
    require(base["partition"] == "vendor_boot" and base["sha256"] == source_hash,
            "image was not packed from the supplied vendor_boot.img")
    # R6 recorded the full OTA label, which may differ from the recovery build ID.
    if "track" not in base:
        require(base["version"] == build_id(original[PROP_DEFAULT].data), "stock build ID mismatch")
    print("OK  Stock vendor_boot SHA-256", source_hash)
    for name in ("MiSansVF.ttf", "KirkMono-Regular.ttf", "KirkMono-OFL.txt"):
        require(files["skyward/" + name].data == (ROOT / "resources/fonts" / name).read_bytes(), "font mismatch")
    for name, path in [("system/etc/init/skyward-mtp.rc", "mtp.rc"), ("system/etc/task_profiles.json", "task_profiles.json")]:
        expected = original[name].data if name in original else (ROOT / "crates/skyward-pack/src" / path).read_bytes()
        require(files[name].data == expected, "unexpected service file: " + name)
    removed = {b"ro.build.version.release", b"ro.build.version.security_patch", b"ro.vendor.build.security_patch"}
    props = [line for line in original[PROP_DEFAULT].data.split(b"\n") if line.partition(b"=")[0].strip() not in removed]
    require(b"\n".join(props) == files[PROP_DEFAULT].data, "unexpected recovery properties")
    print("OK  Stock security properties, original OTA files, device profile, fonts and links")
    binaries = {}
    for key in [RECOVERY, "skyward/system-init"]:
        entry = files[key]
        require(entry.is_file() and entry.mode & 0o111, "not executable: " + key)
        for prefix in (b"\\Users\\", b"/Users/", b"/home/", b"/root/.cargo/"):
            require(prefix not in entry.data, "host user directory in " + key + ", rebuild with path remapping")
        binaries[key] = entry.data
    for name, lib in [("KernelSU", "libksud.so"), ("SukiSU-Nova", "liblaapkjdiji.so")]:
        with zipfile.ZipFile(io.BytesIO(files["skyward/" + name + ".apk"].data)) as apk:
            binaries[name] = apk.read("lib/arm64-v8a/" + lib)
            require(b"boot-patch" in binaries[name], "missing boot-patch in " + name)
    for key, data in binaries.items():
        require(data[:6] == b"\x7fELF\x02\x01" and data[18:20] == b"\xb7\x00", "wrong architecture: " + key)
        start, = struct.unpack_from("<Q", data, 32)
        step, count = struct.unpack_from("<HH", data, 54)
        headers = [struct.unpack_from("<II6Q", data, start + i * step) for i in range(count)]
        loads = [h for h in headers if h[0] == 1]
        require(loads and all(h[7] >= 16384 and (h[2] - h[3]) % 16384 == 0 and h[2] + h[5] <= len(data) for h in loads),
                "incompatible ELF segment: " + key)
        interp = [data[h[2]:h[2]+h[5]].rstrip(b"\0") for h in headers if h[0] == 3]
        require(interp == ([b"/system/bin/linker64"] if key != "skyward/system-init" else []), "wrong interpreter: " + key)
        deps = elf_needed(data) or []
        require(all("system/lib64/" + lib in files for lib in deps), "missing dependencies: " + key)
        if key == "skyward/system-init":
            require(not deps, "system-init must be static")
    with zipfile.ZipFile(io.BytesIO(files["skyward/Magisk.apk"].data)) as apk:
        for script in ("boot_patch.sh", "util_functions.sh"):
            require(apk.getinfo("assets/" + script).file_size > 0, "missing Magisk script: " + script)
        for tool in ("busybox", "magisk", "magiskboot", "magiskinit", "init-ld"):
            data = apk.read("lib/arm64-v8a/lib" + tool + ".so")
            require(data[:6] == b"\x7fELF\x02\x01" and data[18:20] == b"\xb7\x00", "wrong architecture: " + tool)
            require(all("system/lib64/" + lib in files for lib in elf_needed(data) or []), "missing libraries: " + tool)
    for marker in ("小安", "暂不解密", "模块管理", "module.prop", "qcom-hv-haptics", "SukiSU Nova", "KernelSU", "Magisk", "android17-6.18"):
        require(marker.encode() in files[RECOVERY].data, "missing recovery feature: " + marker)
    require(b"android.system.suspend.ISystemSuspend/default" in files[RECOVERY].data, "no suspend service")
    print("OK  arm64 executables, 16 KiB alignment and shared libraries")
    print("SHA256", hashlib.sha256(raw).hexdigest(), image.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--stock", type=Path, required=True)
    parser.add_argument("--config", type=Path, default=ROOT / "devices/hongkong.toml")
    args = parser.parse_args()
    try:
        verify(args.stock, args.image, args.config)
    except (ValueError, KeyError, IndexError, TypeError, struct.error, OSError) as error:
        sys.exit("verification failed: " + str(error))

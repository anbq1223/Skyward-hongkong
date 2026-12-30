#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Build Xiaomi 18 Pro (hongkong) recovery from the matching stock vendor_boot.

Uses the project's Skyward packing layout and the original v4 ramdisk table.
Requires Python 3.11+ and lz4. No device access is performed.
"""

import argparse
import hashlib
import struct
import sys
import tomllib
from pathlib import Path

from root_assets import ramdisk_files

try:
    import lz4.block
except ImportError:  # pragma: no cover
    sys.exit("build-hongkong.py needs the Python lz4 package: pip install lz4")

BLK = 8 << 20
PAGE = 4096
FOOTER_LEN, HEADER_LEN, TAG_HASH = 64, 256, 2
AL = lambda n: (n + PAGE - 1) // PAGE * PAGE


def parse(d):
    """Parse a newc cpio archive into [header, name, body] entries."""
    i, out = 0, []
    while i + 110 <= len(d) and d[i:i + 6] == b"070701":
        f = lambda o: int(d[i + o:i + o + 8], 16)
        h = dict(
            ino=f(6), mode=f(14), uid=f(22), gid=f(30), nlink=f(38), mtime=f(46),
            size=f(54), devmaj=f(62), devmin=f(70), rdevmaj=f(78), rdevmin=f(86),
            namesize=f(94), check=f(102),
        )
        name = d[i + 110:i + 110 + h["namesize"] - 1]
        s = i + 110 + h["namesize"]
        s += (4 - s % 4) % 4
        body = d[s:s + h["size"]]
        i = s + h["size"]
        i += (4 - i % 4) % 4
        out.append([h, name, body])
        if name == b"TRAILER!!!":
            break
    return out


def build_cpio(ents):
    o = bytearray()
    for h, name, body in ents:
        h["size"] = len(body)
        h["namesize"] = len(name) + 1
        o += b"070701" + (
            "%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x" % (
                h["ino"], h["mode"], h["uid"], h["gid"], h["nlink"], h["mtime"],
                h["size"], h["devmaj"], h["devmin"], h["rdevmaj"], h["rdevmin"],
                h["namesize"], h["check"],
            )
        ).encode()
        o += name + b"\0"
        o += b"\0" * ((4 - len(o) % 4) % 4)
        o += body
        o += b"\0" * ((4 - len(o) % 4) % 4)
    return bytes(o)


def lz4_legacy(data):
    out = bytearray(struct.pack("<I", 0x184C2102))
    for i in range(0, len(data), BLK):
        c = lz4.block.compress(data[i:i + BLK], store_size=False, mode="high_compression", compression=12)
        out += struct.pack("<I", len(c)) + c
    return bytes(out)


def unframe(d):
    if d[:4] != b"\x02\x21\x4c\x18":
        sys.exit("the recovery ramdisk is not LZ4 legacy framed")
    p, parts = 4, []
    while p + 4 <= len(d):
        n = struct.unpack("<I", d[p:p + 4])[0]
        p += 4
        if n == 0:
            break
        if p + n > len(d):
            sys.exit("truncated recovery LZ4 block")
        parts.append(lz4.block.decompress(d[p:p + n], uncompressed_size=BLK))
        p += n
    return b"".join(parts)


def stock_device(props):
    keys = {b"ro.product.vendor.device", b"ro.product.odm.device",
            b"ro.product.system.device", b"ro.product.device"}
    devices = set()
    for line in props.splitlines():
        key, _, value = line.partition(b"=")
        if key.strip() in keys and value.strip():
            devices.add(value.strip())
    if len(devices) != 1:
        sys.exit("missing or conflicting device names in stock prop.default")
    device = devices.pop()
    if device != b"hongkong":
        sys.exit("unsupported stock device: %r" % device)
    return device.decode("ascii")


def ent(name, mode, body, ino):
    return [
        dict(
            ino=ino, mode=mode, uid=0, gid=0, nlink=1, mtime=0, size=len(body),
            devmaj=0, devmin=0, rdevmaj=0, rdevmin=0, namesize=len(name) + 1, check=0,
        ),
        name.encode(),
        body,
    ]


def stock_metadata(img):
    """Keep the unsigned AVB layout, salt and build properties used by the official base."""
    footer = img[-FOOTER_LEN:]
    if footer[:4] != b"AVBf":
        sys.exit("missing vendor_boot footer")
    body, offset, length = struct.unpack_from(">QQQ", footer, 12)
    if body != offset or length < HEADER_LEN or offset + length > len(img) - PAGE:
        sys.exit("invalid stock AVB offsets")
    vb = bytearray(img[offset:offset + length])
    auth, aux, alg = struct.unpack_from(">QQI", vb, 12)
    if vb[:4] != b"AVB0" or auth or alg or HEADER_LEN + aux != length:
        sys.exit("unsupported AVB layout, refusing to modify the image")
    rel, size = struct.unpack_from(">QQ", vb, 96)
    at = HEADER_LEN + rel
    end = at + size
    if end > len(vb):
        sys.exit("invalid AVB descriptor area")
    found = None
    while at < end:
        if end - at < 16:
            sys.exit("truncated AVB descriptor")
        tag, rest = struct.unpack_from(">QQ", vb, at)
        stop = at + 16 + rest
        if stop > end or rest % 8:
            sys.exit("invalid AVB descriptor length")
        if tag == TAG_HASH:
            if found is not None or rest < 116:
                sys.exit("invalid vendor_boot hash descriptor")
            n, algo, ns, ss, ds = struct.unpack_from(">Q32sIII", vb, at + 16)
            name = at + 132
            digest = name + ns + ss
            if (n != body or algo.rstrip(b"\0") != b"sha256" or ds != 32 or digest + ds > stop
                    or vb[name:name + ns] != b"vendor_boot"):
                sys.exit("unexpected vendor_boot hash descriptor")
            salt = bytes(vb[name + ns:digest])
            if hashlib.sha256(salt + img[:body]).digest() != vb[digest:digest + ds]:
                sys.exit("vendor_boot hash does not match its descriptor")
            found = (at + 16, digest, salt)
        elif tag != 0:
            sys.exit("unexpected AVB descriptor in stock image")
        at = stop
    if not found:
        sys.exit("missing vendor_boot hash descriptor")
    return vb, found


def executable(path, static=False):
    """Require little-endian AArch64 ELF64 programs with 16 KiB-compatible loads."""
    data = path.read_bytes()
    if len(data) < 64 or data[:6] != b"\x7fELF\x02\x01" or struct.unpack_from("<H", data, 18)[0] != 183:
        sys.exit("expected an Android arm64 executable: %s" % path)
    phoff, = struct.unpack_from("<Q", data, 32)
    step, count = struct.unpack_from("<HH", data, 54)
    if step < 56 or phoff + step * count > len(data):
        sys.exit("invalid ELF headers: %s" % path)
    loads = 0
    for i in range(count):
        typ, _, pos, addr, _, size, _, align = struct.unpack_from("<IIQQQQQQ", data, phoff + i * step)
        if typ == 1:
            if align < 16384 or (addr - pos) % 16384 or pos + size > len(data):
                sys.exit("rebuild with -Wl,-z,max-page-size=16384: %s" % path)
            loads += 1
        if static and typ == 3:
            sys.exit("system-init needs a static build")
    if not loads:
        sys.exit("executable has no loadable segments")
    return data


def main():
    root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(
        description="Build Skyward for Xiaomi 18 Pro (hongkong).",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    ap.add_argument("--stock", default=root / "vendor_boot/vendor_boot.img", type=Path,
                    help="stock vendor_boot.img from the matching system build")
    ap.add_argument("--binary", type=Path,
                    default=root / "target/aarch64-linux-android/release/skyward",
                    help="built skyward recovery binary")
    ap.add_argument("--system-init", type=Path,
                    default=root / "target/system-init/aarch64-linux-android/release/system-init",
                    help="built static system-init binary")
    ap.add_argument("--config", type=Path,
                    help="device configuration (default: devices/<stock device>.toml)")
    ap.add_argument("--font-dir", type=Path, default=root / "resources/fonts",
                    help="directory with MiSansVF.ttf, KirkMono-Regular.ttf and KirkMono-OFL.txt")
    ap.add_argument("--out", type=Path, help="output image (default: target/skyward-<stock device>.img)")
    ap.add_argument("--check", action="store_true",
                    help="check stock layout and device configuration without building an image")
    args = ap.parse_args()

    if not args.stock.is_file():
        sys.exit("missing stock vendor_boot: %s" % args.stock)
    img = args.stock.read_bytes()
    if len(img) < 2128 or img[:8] != b"VNDRBOOT":
        sys.exit("%s is not a vendor_boot image" % args.stock)
    if struct.unpack_from("<II", img, 8) != (4, PAGE):
        sys.exit("expected vendor_boot v4 with 4096-byte pages")
    part = len(img)

    rsize, = struct.unpack("<I", img[24:28])
    hsize, dsize = struct.unpack("<II", img[2096:2104])
    tsize, tnum, tes, bcfg = struct.unpack("<IIII", img[2112:2128])
    r = AL(hsize)
    d = AL(r + rsize)
    t = AL(d + dsize)
    b = AL(t + tsize)
    if hsize < 2128 or tes < 108 or tnum * tes > tsize or b + bcfg > part:
        sys.exit("invalid vendor_boot layout")

    offs, lens, types, names = [], [], [], []
    for i in range(tnum):
        sz, off, typ = struct.unpack_from("<III", img, t + i * tes)
        if off + sz > rsize:
            sys.exit("ramdisk fragment exceeds vendor ramdisk size")
        nm = img[t + i * tes + 12:t + i * tes + 44].split(b"\0")[0].decode("latin-1")
        names.append(nm)
        lens.append(sz)
        offs.append(off)
        types.append(typ)
    print("stock fragments:", list(zip(names, types, lens, offs)))
    if types.count(2) != 1:
        sys.exit("expected exactly one recovery fragment (type 2)")
    rec = types.index(2)
    start = r + offs[rec]
    rec_cpio = unframe(img[start:start + lens[rec]])
    print("recovery ramdisk: %d bytes compressed, %d bytes cpio" % (lens[rec], len(rec_cpio)))

    vbmeta, (hash_size, digest, salt) = stock_metadata(img)
    print("stock SHA-256:", hashlib.sha256(img).hexdigest())

    ents = parse(rec_cpio)
    if not ents or ents[-1][1] != b"TRAILER!!!":
        sys.exit("incomplete stock recovery cpio archive")
    byname = {e[1]: e for e in ents}
    for needed in (b"system/bin/recovery", b"prop.default"):
        if needed not in byname:
            sys.exit("the stock recovery ramdisk has no %s" % needed.decode())

    props = byname[b"prop.default"][2]
    device = stock_device(props)
    config = args.config or root / "devices" / (device + ".toml")
    if not config.is_file():
        sys.exit("missing device configuration: %s" % config)
    cfg = config.read_bytes()
    try:
        profile = tomllib.loads(cfg.decode("utf-8"))
        codename = profile["device"]["codename"]
        base = profile["image_base"]
        if base["partition"] != "vendor_boot" or base["sha256"] != hashlib.sha256(img).hexdigest():
            sys.exit("wrong stock image for %s, verify the original full OTA and its SHA-256" % base["version"])
        if "update" in profile:
            server = profile["update"]["server"]
            if not isinstance(server, str) or not server.startswith("https://"):
                raise ValueError("expected an HTTPS update server")
    except (ValueError, KeyError, TypeError) as error:
        sys.exit("invalid configuration %s: %s" % (config, error))
    if device != "hongkong":
        sys.exit("this packer only supports Xiaomi 18 Pro (hongkong)")
    if codename != device:
        sys.exit("stock device %s does not match configuration %s" % (device, codename))
    print("stock device:", device, "configuration:", config)
    if "update" in profile:
        if "wlan" not in profile or b"system/bin/update_engine_sideload" not in byname:
            sys.exit("online updates need WLAN configuration and stock update_engine_sideload")
        print("update server:", server)
    if args.check:
        return

    args.out = args.out or root / "target" / ("skyward-" + device + ".img")
    if args.out.exists() and args.out.samefile(args.stock):
        sys.exit("output must not overwrite stock vendor_boot")
    for label, path in (("skyward binary", args.binary), ("system-init binary", args.system_init)):
        if not path.is_file():
            sys.exit("missing %s: %s" % (label, path))
    sky = executable(args.binary)
    sysinit = executable(args.system_init, static=True)
    fonts = {
        "skyward/" + f: (args.font_dir / f).read_bytes()
        for f in ("MiSansVF.ttf", "KirkMono-Regular.ttf", "KirkMono-OFL.txt")
    }
    tprof = (root / "crates/skyward-pack/src/task_profiles.json").read_bytes()
    mtprc = (root / "crates/skyward-pack/src/mtp.rc").read_bytes()

    byname[b"system/bin/recovery"][2] = sky
    byname[b"system/bin/recovery"][0]["mode"] = 0o100755
    drop = (b"ro.build.version.release", b"ro.build.version.security_patch", b"ro.vendor.build.security_patch")
    byname[b"prop.default"][2] = b"\n".join(
        line for line in props.split(b"\n") if line.partition(b"=")[0].strip() not in drop
    )

    new, ino = [ent("skyward", 0o40755, b"", 900000)], 900001
    for nm, mode, body in (
        ("skyward/system-init", 0o100755, sysinit),
        ("skyward/device.toml", 0o100644, cfg),
        *ramdisk_files(),
    ):
        new.append(ent(nm, mode, body, ino))
        ino += 1
    for nm, body in fonts.items():
        new.append(ent(nm, 0o100644, body, ino))
        ino += 1
    if b"system/etc/task_profiles.json" not in byname:
        new.append(ent("system/etc/task_profiles.json", 0o100644, tprof, ino))
        ino += 1
    new.append(ent("system/etc/init/skyward-mtp.rc", 0o100644, mtprc, ino))
    ino += 1
    for cmd in ("7za", "avbctl", "resetprop", "unzip", "zstd"):
        p = ("system/bin/" + cmd).encode()
        if p in byname:
            byname[p][2] = b"recovery"
            byname[p][0]["mode"] = 0o120777
        else:
            new.append(ent("system/bin/" + cmd, 0o120777, b"recovery", ino))
            ino += 1

    out_ents, done = [], False
    for e in ents:
        if e[1] == b"TRAILER!!!" and not done:
            out_ents.extend(new)
            done = True
        out_ents.append(e)

    frames = [img[r + offs[i]:r + offs[i] + lens[i]] for i in range(tnum)]
    frames[rec] = lz4_legacy(build_cpio(out_ents))
    newlens = [len(f) for f in frames]
    newoffs, acc = [], 0
    for length in newlens:
        newoffs.append(acc)
        acc += length
    table = bytearray(img[t:t + tsize])
    for i in range(tnum):
        struct.pack_into("<II", table, i * tes, newlens[i], newoffs[i])

    hdr = bytearray(img[:hsize])
    struct.pack_into("<I", hdr, 24, acc)
    image = bytearray(hdr)
    for blob in (b"".join(frames), img[d:d + dsize], bytes(table), img[b:b + bcfg]):
        image += b"\0" * (AL(len(image)) - len(image))
        image += blob
    # Like the stock image and W1, include the page padding in the hash.
    image += b"\0" * (AL(len(image)) - len(image))
    struct.pack_into(">Q", vbmeta, hash_size, len(image))
    vbmeta[digest:digest + 32] = hashlib.sha256(salt + image).digest()
    voff = AL(len(image))
    if voff + AL(len(vbmeta)) + PAGE > part:
        sys.exit("the patched vendor_boot does not fit in %d bytes" % part)
    final = bytearray(image)
    final += b"\0" * (voff - len(final)) + vbmeta
    final += b"\0" * (part - FOOTER_LEN - len(final))
    final += b"AVBf" + struct.pack(">II", 1, 0) + struct.pack(">QQQ", len(image), voff, len(vbmeta))
    final += b"\0" * (part - len(final))
    if len(final) != part:
        sys.exit("internal size error")

    if stock_metadata(final)[0] != vbmeta:
        sys.exit("repacked AVB metadata did not verify")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    # Never overwrite a stock backup, the input programs or an earlier build.
    try:
        with args.out.open("xb") as dest:
            dest.write(final)
    except FileExistsError:
        sys.exit("output already exists, choose a new --out path")

    print("vbmeta %d bytes at %d" % (len(vbmeta), voff))
    print("wrote", args.out)
    print("sha256:", hashlib.sha256(final).hexdigest())


if __name__ == "__main__":
    main()

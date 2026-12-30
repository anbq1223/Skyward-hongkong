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
from pathlib import Path

from root_assets import ramdisk_files
from vendor_boot import AL, BLK, FOOTER_LEN, PAGE, PARTITION_SIZE, read_stock, stock_metadata

try:
    import lz4.block
except ImportError:  # pragma: no cover
    sys.exit("build-hongkong.py needs the Python lz4 package: pip install lz4")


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


def ent(name, mode, body, ino):
    return [
        dict(
            ino=ino, mode=mode, uid=0, gid=0, nlink=1, mtime=0, size=len(body),
            devmaj=0, devmin=0, rdevmaj=0, rdevmin=0, namesize=len(name) + 1, check=0,
        ),
        name.encode(),
        body,
    ]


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
    ap.add_argument("--stock-sha256", help="ensure the input did not change since preflight")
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
    ap.add_argument("--out", type=Path, help="output image (default: under target, named after the stock build)")
    ap.add_argument("--check", action="store_true",
                    help="check stock layout and device configuration without building an image")
    args = ap.parse_args()

    stock = read_stock(args.stock, args.config)
    if args.stock_sha256 and args.stock_sha256.lower() != stock.sha256:
        sys.exit("stock image changed after preflight, run the build again")
    if args.check:
        stock.report()
        return

    args.out = args.out or root / "target" / stock.output_name
    ents = stock.entries
    byname = {e[1]: e for e in ents}
    props = byname[b"prop.default"][2]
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
        ("skyward/device.toml", 0o100644, stock.config),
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

    frames = stock.frames
    frames[stock.recovery] = lz4_legacy(build_cpio(out_ents))
    table = bytearray(stock.table)
    acc = 0
    for i, frame in enumerate(frames):
        struct.pack_into("<II", table, i * 108, len(frame), acc)
        acc += len(frame)

    hdr = bytearray(stock.header)
    struct.pack_into("<I", hdr, 24, acc)
    image = bytearray(hdr)
    for blob in (b"".join(frames), stock.dtb, bytes(table), stock.bootconfig):
        image += b"\0" * (AL(len(image)) - len(image))
        image += blob
    # The stock hash covers the final page padding too.
    vbmeta = stock.vbmeta
    hash_size, digest, salt = stock.hash_fields
    part = PARTITION_SIZE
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
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, struct.error) as error:
        sys.exit(str(error))

#!/usr/bin/env python3
"""Build and verify one hongkong vendor_boot. Never invokes adb or fastboot."""

import argparse
from datetime import datetime, timezone
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from root_assets import fetch, ramdisk_files

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
STOCK = ROOT / "vendor_boot/vendor_boot.img"
TRIPLE = "aarch64-linux-android"


def toolchain():
    ndk = os.environ.get("ANDROID_NDK_HOME") or os.environ.get("ANDROID_NDK_ROOT")
    if not ndk:
        sys.exit("Set ANDROID_NDK_HOME to the Android NDK r29 directory.")
    host = "windows-x86_64" if os.name == "nt" else "linux-x86_64"
    folder = Path(ndk).resolve() / "toolchains/llvm/prebuilt" / host / "bin"
    ext = ".exe" if os.name == "nt" else ""
    clang, ar = (folder / (tool + ext) for tool in ("clang", "llvm-ar"))
    if not clang.is_file() or not ar.is_file():
        sys.exit(f"Android NDK tools missing in {folder}")
    if not shutil.which("cargo") or not shutil.which("rustc"):
        sys.exit("Rust not found. Install Rust using rustup and reopen the terminal, see README.md.")
    return str(clang), str(ar)


def compile_package(package, target, stamp, offline, tools, static=False):
    clang, ar = tools
    cargo = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo").resolve()
    android = f"--target={TRIPLE}30"
    flags = [
        "-C", "link-arg=" + android, "-C", "link-arg=-Wl,-z,max-page-size=16384",
        f"--remap-path-prefix={ROOT}=/skyward", f"--remap-path-prefix={cargo}=/cargo",
    ]
    if static:
        flags.extend(["-C", "target-feature=+crt-static"])
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags),
               CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=clang,
               CC_aarch64_linux_android=clang, AR_aarch64_linux_android=ar,
               CFLAGS_aarch64_linux_android=android, SKYWARD_BUILD_AT=stamp)
    env.pop("RUSTFLAGS", None)
    cmd = ["cargo", "build", "--locked", "--target", TRIPLE, "--release",
           "-p", package, "--target-dir", str(target)]
    if offline:
        cmd.append("--offline")
    subprocess.run(cmd, check=True, cwd=ROOT, env=env)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stock", type=Path, default=STOCK, help="default: vendor_boot/vendor_boot.img")
    parser.add_argument("--out", type=Path, help="new .img path, defaults to target/ with stock build and hash")
    parser.add_argument("--check", action="store_true", help="validate stock and device profile only")
    parser.add_argument("--from-binaries", action="store_true", help="use existing release binaries")
    parser.add_argument("--cached-assets", action="store_true", help="use only cached Root assets")
    parser.add_argument("--offline", action="store_true", help="use local assets and Cargo dependencies")
    args = parser.parse_args()
    if sys.version_info < (3, 11):
        parser.error("Python 3.11 or newer is required")
    from vendor_boot import read_stock
    stock = args.stock.resolve()
    info = read_stock(stock)
    info.report()
    output = (args.out or TARGET / info.output_name).resolve()
    if args.check:
        print("Planned output:", output)
        return
    checksum = output.with_suffix(".img.sha256")
    if output.suffix.lower() != ".img" or output == stock or output.exists() or checksum.exists():
        parser.error("use --out with a new .img path without an existing checksum")
    python = [sys.executable, "-B"]
    pack = [*python, str(ROOT / "scripts/build-hongkong.py"), "--stock", str(stock),
            "--stock-sha256", info.sha256]
    del info
    if args.from_binaries:
        for path in (TARGET / TRIPLE / "release/skyward",
                     TARGET / "system-init" / TRIPLE / "release/system-init"):
            if not path.is_file():
                sys.exit(f"Missing {path.name} binary. Run a full build without --from-binaries first.")
    else:
        tools = toolchain()
    if args.cached_assets or args.offline:
        for _ in ramdisk_files():
            pass
    else:
        fetch()
    if not args.from_binaries:
        epoch = os.environ.get("SOURCE_DATE_EPOCH")
        when = datetime.fromtimestamp(int(epoch), timezone.utc) if epoch else datetime.now(timezone.utc)
        stamp = when.strftime("%Y-%m-%d %H:%M UTC")
        compile_package("skyward", TARGET, stamp, args.offline, tools)
        compile_package("skyward-system-init", TARGET / "system-init", stamp, args.offline, tools, static=True)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as staging:
        image = Path(staging) / output.name
        subprocess.run([*pack, "--out", str(image)], check=True, cwd=ROOT)
        subprocess.run([*python, str(ROOT / "tools/verify-release.py"), str(image),
                        "--stock", str(stock)], check=True, cwd=ROOT)
        with image.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        # Never replace an earlier build, even if another job finished first.
        with image.open("rb") as src, output.open("xb") as dst:
            while block := src.read(1 << 20):
                dst.write(block)
    with checksum.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write(f"{digest}  {output.name}\n")
    print("Verified:", output)
    print("Checksum:", checksum)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

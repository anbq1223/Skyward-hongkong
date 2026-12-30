#!/usr/bin/env python3
"""Fetch only pinned Android release assets. Packaging itself is offline."""

import hashlib
import os
import shutil
import tempfile
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / "root-assets"
SUKISU = "SukiSU-Nova/SukiSU-Nova/releases/download/v3.0.0"
KERNELSU = "tiann/KernelSU/releases/download/v3.3.1"
MAGISK = "topjohnwu/Magisk/releases/download/v31.1"
MODULE = "lkm-aarch64-android17-6.18_kernelsu.ko"
# Local name, upstream path and SHA-256 from the corresponding release.
ASSETS = {
    "sukisu-installer.sh": ("https://raw.githubusercontent.com/SukiSU-Nova/SukiSU-Nova/v3.0.0/userspace/ksud/src/installer.sh",
                            "7edc6ec924e9a2ff4cf803816256bdcc6d0fd5e367cb2b9df8f47825ddb6a569"),
    "kernelsu-installer.sh": ("https://raw.githubusercontent.com/tiann/KernelSU/v3.3.1/userspace/ksud/src/installer.sh",
                              "c0fb7d6340348decc8821783a173ec91b5bb3b3597e1175e759f22f7e8094422"),
    "SukiSU-Nova.apk": (f"{SUKISU}/SukiSU_Nova_v3.0.0_35000-arm64-v8a-release.apk",
                       "1202adb835a64d8b3df703da7884a2966f8728c131cffb29fb5f48d31d81ac85"),
    "sukisu.ko": (f"{SUKISU}/{MODULE}", "823a82a7a40c46ef3ff19fa3ec58356af794a149399cece09c93ab0ae97d48a2"),
    "KernelSU.apk": (f"{KERNELSU}/KernelSU_v3.3.1_32680-release.apk",
                     "b4a059ace71de2fa65cc7f12b1c58d55fc23ab25e057ee4230ce779742abe450"),
    "kernelsu.ko": (f"{KERNELSU}/{MODULE}", "d848bcbeb3f4daffeea4b2ad2d70aac8f79211ce9f15f200dd87c7b8d68ebe30"),
    "Magisk.apk": (f"{MAGISK}/Magisk-v31.1.apk", "89cefac0a318afa39fb3880c45c87b036c05bc1ebf02a7a715b7f8d7c26ac6e7"),
}


def checked(name, data):
    if hashlib.sha256(data).hexdigest() != ASSETS[name][1]:
        raise ValueError(f"SHA-256 mismatch: {name}")
    return data


def asset_path(name):
    path = CACHE / name
    # Reuse downloads from older checkouts, including during offline repacks.
    old = ROOT / "target" / "root-assets" / name
    if not path.exists() and old.is_file() and not old.is_symlink():
        checked(name, old.read_bytes())
        CACHE.mkdir(exist_ok=True)
        shutil.move(old, path)
    return path


def ramdisk_files():
    for name in ASSETS:
        path = asset_path(name)
        if not path.is_file():
            raise SystemExit(f"Missing {path}. Run scripts/root_assets.py with Python first.")
        yield "skyward/" + name, 0o100600, checked(name, path.read_bytes())


def fetch():
    CACHE.mkdir(parents=True, exist_ok=True)
    for name, (url, _) in ASSETS.items():
        target = asset_path(name)
        if target.exists():
            checked(name, target.read_bytes())
            print("Verified", name, "(local)")
            continue
        print("Downloading", name)
        source = url if url.startswith("https://") else "https://github.com/" + url
        with urllib.request.urlopen(source, timeout=90) as response:
            data = checked(name, response.read(32 << 20))
        with tempfile.NamedTemporaryFile(dir=CACHE, delete=False) as tmp:
            tmp.write(data)
        os.replace(tmp.name, target)
        print("Verified", name)


if __name__ == "__main__":
    fetch()

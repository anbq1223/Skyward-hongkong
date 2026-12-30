#!/usr/bin/env python3
"""Create a reproducible source-only archive without the local build tree."""

import argparse
import hashlib
from pathlib import Path
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TOP = ("build.cmd", "build.sh", "README.md", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "LICENSE", ".gitignore", ".gitattributes")
FOLDERS = (".github", "crates", "devices", "resources", "scripts", "tools", "assets")
SKIP = {".git", ".env", "__pycache__", ".venv", "target", ".idea", ".vscode"}
FORBIDDEN = {".img", ".apk", ".ko", ".pyc", ".zip", ".jks", ".keystore", ".pem", ".p12", ".log", ".key"}


def files():
    for name in TOP:
        yield ROOT / name
    for folder in FOLDERS:
        for path in sorted((ROOT / folder).rglob("*")):
            relative = path.relative_to(ROOT)
            if SKIP.intersection(relative.parts) or path.name.startswith(".env."):
                continue
            if path.is_symlink() or ROOT not in path.resolve().parents:
                raise ValueError(f"Unexpected link: {relative}")
            fixture = relative.match("crates/skyward-install/tests/signature/signed-*.zip")
            if path.is_file() and (fixture or path.suffix.lower() not in FORBIDDEN):
                yield path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "target/Skyward-hongkong-source.zip")
    dest = parser.parse_args().out
    dest.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(dest, "x") as archive:
        for path in files():
            name = "Skyward-hongkong/" + path.relative_to(ROOT).as_posix()
            item = zipfile.ZipInfo(name)
            item.create_system = 3
            executable = path.suffix == ".sh" or path.name == "program"
            item.external_attr = (0o100755 if executable else 0o100644) << 16
            archive.writestr(item, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(dest) as archive:
        bad = archive.testzip()
        if bad:
            raise ValueError(f"CRC failure: {bad}")
        print(len(archive.namelist()), "files")
    with dest.open("rb") as stream:
        print("SHA256", hashlib.file_digest(stream, "sha256").hexdigest(), dest.name)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Package a macOS app and the source installer after release verification."""
import hashlib
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile

from installer.source import version_tuple


def package(root, tag, architecture):
    version_tuple(tag)
    if architecture not in ("ARM64", "X64"):
        raise ValueError("Unsupported release architecture")
    binary = root / "target/release/aether-foyer"
    version = subprocess.check_output([str(binary), "--version"], text=True).strip()
    if version != "aether-foyer " + tag[1:]:
        raise ValueError("Release binary reports the wrong version")
    dist = root / "dist"
    dist.mkdir(exist_ok=True)
    name = "foyer-" + tag + "-macos-" + architecture.lower()
    archive = dist / (name + ".tar.gz")
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp) / name
        contents = folder / "Foyer.app/Contents"
        (contents / "MacOS").mkdir(parents=True)
        (contents / "Resources").mkdir()
        shutil.copy2(binary, contents / "MacOS/aether-foyer")
        shutil.copy2(root / "assets/brand/Foyer.icns", contents / "Resources/Foyer.icns")
        with (contents / "Info.plist").open("wb") as stream:
            plistlib.dump(dict(
                CFBundleName="Foyer", CFBundleDisplayName="Foyer",
                CFBundleIdentifier="dev.aether.foyer", CFBundlePackageType="APPL",
                CFBundleExecutable="aether-foyer", CFBundleIconFile="Foyer.icns",
                CFBundleShortVersionString=tag[1:], CFBundleVersion=tag[1:],
                NSHighResolutionCapable=True,
            ), stream)
        shutil.copytree(root / "scripts", folder / "scripts", ignore=shutil.ignore_patterns("__pycache__"))
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(folder, arcname=name)
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    (dist / (archive.name + ".sha256")).write_text(checksum + "  " + archive.name + "\n")
    return archive


def main():
    print(package(Path(__file__).resolve().parents[1], *sys.argv[1:]))


if __name__ == "__main__":
    main()

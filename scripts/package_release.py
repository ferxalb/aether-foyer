#!/usr/bin/env python3
"""Combine two checked macOS slices into one self-contained universal app."""
import hashlib
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile

from installer.source import version_tuple


def check_binary(binary, architectures):
    actual = set(subprocess.check_output(["lipo", "-archs", str(binary)], text=True).split())
    if actual != set(architectures):
        raise ValueError(f"Wrong architectures in {binary}: {actual}")
    libraries = subprocess.check_output(["otool", "-L", str(binary)], text=True)
    for line in libraries.splitlines():
        if " (compatibility version" in line:
            library = line.strip().split(" (compatibility version")[0]
            if not library.startswith(("/usr/lib/", "/System/Library/")):
                raise ValueError("Non-system runtime dependency: " + library)
    # Each slice is executed by its native CI runner before packaging.


def package(root, tag, slices=None):
    version_tuple(tag)
    slices = slices or {
        arch: root / f"target/{target}-apple-darwin/release/aether-foyer"
        for arch, target in (("arm64", "aarch64"), ("x86_64", "x86_64"))
    }
    if set(slices) != {"arm64", "x86_64"}:
        raise ValueError("Both macOS architectures are required")
    for arch, binary in slices.items():
        check_binary(binary, [arch])
    dist = root / "dist"
    dist.mkdir(exist_ok=True)
    name = "foyer-" + tag + "-macos-universal"
    archive = dist / (name + ".tar.gz")
    if archive.exists():
        raise ValueError("Refusing to overwrite an existing release archive")
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp) / name
        contents = folder / "Foyer.app/Contents"
        (contents / "MacOS").mkdir(parents=True)
        (contents / "Resources").mkdir()
        binary = contents / "MacOS/aether-foyer"
        subprocess.run(["lipo", "-create", *map(str, slices.values()), "-output", str(binary)], check=True)
        check_binary(binary, ["arm64", "x86_64"])
        reported = subprocess.check_output([str(binary), "--version"], text=True).strip()
        if reported != "aether-foyer " + tag[1:]:
            raise ValueError("Release binary reports the wrong version")
        shutil.copy2(root / "assets/brand/Foyer.icns", contents / "Resources/Foyer.icns")
        with (contents / "Info.plist").open("wb") as stream:
            plistlib.dump(dict(
                CFBundleName="Foyer", CFBundleDisplayName="Foyer",
                CFBundleIdentifier="dev.aether.foyer", CFBundlePackageType="APPL",
                CFBundleExecutable="aether-foyer", CFBundleIconFile="Foyer.icns",
                CFBundleShortVersionString=tag[1:], CFBundleVersion=tag[1:],
                LSMinimumSystemVersion="12.0", NSHighResolutionCapable=True,
            ), stream)
        # lipo changes the executable; re-sign the final bundle, including resources.
        # Ad-hoc signing is structural integrity, NOT Developer ID / notarization.
        subprocess.run(["codesign", "--force", "--sign", "-", str(contents.parent)], check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(contents.parent)], check=True)
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(folder, arcname=name)
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    (dist / "SHA256SUMS").write_text(checksum + "  " + archive.name + "\n")
    return archive


if __name__ == "__main__":
    print(package(Path(__file__).resolve().parents[1], sys.argv[1]))

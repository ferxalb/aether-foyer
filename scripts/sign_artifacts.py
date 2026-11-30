#!/usr/bin/env python3
"""Maintainer-only offline artifact signing. Never uploads or publishes a release."""
import argparse
import hashlib
from pathlib import Path
import plistlib
import subprocess
import tarfile
import tempfile

from installer import source
from package_release import check_binary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("--key", required=True, type=Path, help="Existing SSH signing key (or agent-backed public key)")
    parser.add_argument("--directory", type=Path, default=Path("dist"))
    args = parser.parse_args()
    source.version_tuple(args.tag)
    root = Path(__file__).resolve().parents[1]
    # Use the public half; never read or print private key material.
    public_file = args.key if args.key.suffix == ".pub" else Path(str(args.key) + ".pub")
    key = source.public_key(public_file.read_text())
    if "key='" + key + "'" not in (root / "scripts/install.sh").read_text():
        raise ValueError("Signing key does not match the binary installer pin")
    name = "foyer-" + args.tag + "-macos-universal"
    archive = args.directory / (name + ".tar.gz")
    manifest = args.directory / "SHA256SUMS"
    expected = hashlib.sha256(archive.read_bytes()).hexdigest() + "  " + archive.name + "\n"
    if manifest.read_text() != expected:
        raise ValueError("Artifact does not match the release manifest")
    if Path(str(manifest) + ".sig").exists():
        raise ValueError("Artifact signature already exists; refusing to overwrite")
    with tempfile.TemporaryDirectory(prefix="foyer-sign-") as temp:
        temp = Path(temp)
        source.fetch(temp / "source", args.tag, key, root.as_uri())
        with tarfile.open(archive) as tar:
            tar.extractall(temp / "bundle", filter="data")
        app = temp / "bundle" / name / "Foyer.app"
        check_binary(app / "Contents/MacOS/aether-foyer", ["arm64", "x86_64"])
        with (app / "Contents/Info.plist").open("rb") as stream:
            if plistlib.load(stream)["CFBundleShortVersionString"] != args.tag[1:]:
                raise ValueError("Bundle/tag version mismatch")
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    subprocess.run(["ssh-keygen", "-Y", "sign", "-f", str(args.key), "-n", "foyer-artifact", str(manifest)], check=True)
    with tempfile.TemporaryDirectory() as temp:
        signers = Path(temp) / "signers"
        signers.write_text('foyer-release namespaces="foyer-artifact" ' + key + "\n")
        with manifest.open("rb") as stream:
            subprocess.run(["ssh-keygen", "-Y", "verify", "-f", str(signers), "-I", "foyer-release",
                            "-n", "foyer-artifact", "-s", str(manifest) + ".sig"], stdin=stream, check=True)
    print("Verified artifact signature. Review the archive before uploading SHA256SUMS.sig and publishing.")


if __name__ == "__main__":
    main()

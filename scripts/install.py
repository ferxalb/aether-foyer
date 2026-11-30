#!/usr/bin/env python3
"""Verified Cargo source installs for macOS and Linux. No elevated privileges."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import urllib.error

if os.name != "posix":
    sys.exit("This installer currently supports macOS and Linux only.")
from installer import source
from installer.storage import Store


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    result.add_argument("command", choices=["install", "update", "rollback", "status"])
    result.add_argument("--version", help="Stable signed tag (default: latest published release)")
    result.add_argument("--key", type=Path, help="Trusted maintainer SSH public key, required for first install")
    result.add_argument("--cargo-home", type=Path,
                        default=Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")))
    return result


def install(store, args, current):
    for tool in ("git", "ssh-keygen", "cargo"):
        if not shutil.which(tool):
            raise ValueError("Required tool not found: " + tool)
    if current:
        key = source.public_key(current[1]["key"])
        if args.key and source.public_key(args.key.read_text()) != key:
            raise ValueError("Signing key changes require a separate, reviewed migration")
    elif args.key:
        key = source.public_key(args.key.read_text())
    else:
        raise ValueError("First install requires --key with an independently verified release public key")
    tag = args.version or source.latest()
    requested = source.version_tuple(tag)
    if current:
        installed = source.version_tuple(current[1]["tag"])
        if requested < installed:
            raise ValueError("Downgrades are refused; use rollback for the previous verified build")
        if requested == installed:
            print("Already installed: " + tag)
            return
    print("Verifying " + tag + " before building with Cargo…", flush=True)
    with tempfile.TemporaryDirectory(prefix="foyer-build-", dir=store.root) as temp:
        work = Path(temp)
        checkout = work / "source"
        commit = source.fetch(checkout, tag, key)
        binary = source.build(checkout, work / "cargo-stage", tag)
        store.publish(binary, tag, commit, key, current[0].name if current else None)
    print("Installed " + tag + ": " + str(store.link))
    print("Restart Foyer to use this version. Existing sessions are not stopped.")


def main(argv=None):
    args = parser().parse_args(argv)
    if args.command in ("status", "rollback") and (args.key or args.version):
        raise ValueError("--key and --version apply only to install/update")
    store = Store(args.cargo_home)
    with store.locked():
        current = store.current()
        if args.command == "status":
            print(current[1]["tag"] + " " + current[1]["commit"] if current else "Not installed")
        elif args.command == "rollback":
            print("Restored " + store.rollback() + ". Restart Foyer to use it.")
        else:
            if args.command == "update" and not current:
                raise ValueError("Foyer is not installed; use install first")
            install(store, args, current)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, urllib.error.URLError) as error:
        detail = error.stderr if isinstance(error, subprocess.CalledProcessError) else str(error)
        sys.exit("Foyer installation failed: " + str(detail))

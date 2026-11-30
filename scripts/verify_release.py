#!/usr/bin/env python3
"""Release gate shared by maintainers and CI; never creates or signs tags."""
import os
from pathlib import Path
import sys
import tempfile

from installer import source


def main():
    tag = sys.argv[1]
    key = source.public_key(os.environ.get("FOYER_RELEASE_PUBLIC_KEY", ""))
    repository = Path(__file__).resolve().parents[1]
    installer = (repository / "scripts/install.sh").read_text()
    if "key='" + key + "'" not in installer:
        raise ValueError("Binary installer public key differs from the pinned release signer")
    with tempfile.TemporaryDirectory(prefix="foyer-release-") as temp:
        commit = source.fetch(Path(temp) / "source", tag, key, repository.as_uri())
    head = source.git(["rev-parse", "HEAD"], repository)
    if head != commit:
        raise ValueError("Checked-out commit does not match the signed release tag")
    print("Verified " + tag + " at " + commit)


if __name__ == "__main__":
    main()

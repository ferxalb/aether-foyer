"""One atomic symlink publishes a binary together with its immutable receipt."""
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import uuid

BINARY = "aether-foyer"


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def sync_directory(path):
    descriptor = os.open(path, os.O_RDONLY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


class Store:
    def __init__(self, cargo_home):
        self.home = Path(cargo_home).expanduser().resolve()
        self.root = self.home / "foyer"
        self.releases = self.root / "releases"
        self.link = self.home / "bin" / BINARY

    @contextmanager
    def locked(self):
        self.releases.mkdir(parents=True, exist_ok=True)
        self.link.parent.mkdir(parents=True, exist_ok=True)
        with (self.root / "install.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise ValueError("Another Foyer installation is running") from error
            try:
                yield
            finally:
                fcntl.flock(lock, fcntl.LOCK_UN)

    def current(self):
        if not self.link.is_symlink():
            if self.link.exists():
                raise ValueError("Existing binary is not managed by this installer; move it aside first")
            return None
        binary = self.link.resolve(strict=True)
        if binary.parent.parent.parent != self.releases:
            raise ValueError("Existing symlink is not managed by this installer")
        receipt = self.verify(binary.parent.parent)
        return binary.parent.parent, receipt

    def verify(self, release):
        if release.parent != self.releases or release.is_symlink():
            raise ValueError("Invalid release directory")
        receipt = json.loads((release / "receipt.json").read_text())
        if receipt.get("schema") != 1 or digest(release / "bin" / BINARY) != receipt["sha256"]:
            raise ValueError("Installed binary does not match its receipt; refusing to proceed")
        return receipt

    def activate(self, release):
        self.verify(release)
        # The temporary link and destination are on the same filesystem.
        temporary = self.link.parent / (".foyer-" + uuid.uuid4().hex)
        try:
            temporary.symlink_to(release / "bin" / BINARY)
            os.replace(temporary, self.link)
            sync_directory(self.link.parent)
        finally:
            temporary.unlink(missing_ok=True)

    def publish(self, binary, tag, commit, key, previous):
        name = tag + "-" + commit
        destination = self.releases / name
        if destination.exists():
            receipt = self.verify(destination)
            if (receipt["commit"], receipt["key"], receipt["tag"]) != (commit, key, tag):
                raise ValueError("Existing release receipt conflicts with requested release")
        else:
            with tempfile.TemporaryDirectory(prefix=".staging-", dir=self.releases) as temp:
                staged = Path(temp) / "release"
                (staged / "bin").mkdir(parents=True)
                target = staged / "bin" / BINARY
                shutil.copyfile(binary, target)
                target.chmod(0o755)
                with target.open("rb") as stream:
                    os.fsync(stream.fileno())
                receipt = dict(schema=1, tag=tag, commit=commit, key=key,
                               sha256=digest(target), previous=previous)
                with (staged / "receipt.json").open("w") as stream:
                    json.dump(receipt, stream, indent=2)
                    stream.write("\n")
                    stream.flush()
                    os.fsync(stream.fileno())
                sync_directory(staged / "bin")
                sync_directory(staged)
                os.rename(staged, destination)
                sync_directory(self.releases)
        self.activate(destination)

    def rollback(self):
        current = self.current()
        if not current or not current[1].get("previous"):
            raise ValueError("No previous installation is available")
        name = current[1]["previous"]
        if Path(name).name != name:
            raise ValueError("Invalid rollback receipt")
        previous = self.releases / name
        receipt = self.verify(previous)
        if receipt["key"] != current[1]["key"]:
            raise ValueError("Rollback release has a different signing key")
        self.activate(previous)
        return receipt["tag"]

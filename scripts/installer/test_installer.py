"""Run with: python3 -m unittest discover -s scripts/installer -p 'test_*.py'."""
from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import install as cli
from installer import source
from installer.storage import Store


class InstallerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.fixture = tempfile.TemporaryDirectory()
        cls.root = Path(cls.fixture.name).resolve()
        cls.keyfile = cls.root / "signer"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(cls.keyfile)], check=True)
        cls.key = source.public_key(cls.keyfile.with_suffix(".pub").read_text())
        cls.repository = cls.root / "repository"
        cls.repository.mkdir()
        source.git(["init", "--quiet"], cls.repository)
        (cls.repository / "src").mkdir()
        for version in ("0.5.0", "0.5.1", "0.5.2"):
            (cls.repository / "Cargo.toml").write_text(
                '[package]\nname = "aether-foyer"\nversion = "' + version + '"\nedition = "2021"\n')
            (cls.repository / "src/main.rs").write_text(
                'fn main() { println!("aether-foyer {}", env!("CARGO_PKG_VERSION")); }\n')
            subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=cls.repository, check=True, capture_output=True)
            source.git(["add", "."], cls.repository)
            source.git(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                        "-c", "commit.gpgsign=false", "commit", "-qm", version], cls.repository)
            if version == "0.5.2":
                source.git(["tag", "v" + version], cls.repository)  # deliberately unsigned
            else:
                source.git(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                            "-c", "gpg.format=ssh", "-c", "user.signingkey=" + str(cls.keyfile),
                            "tag", "-s", "v" + version, "-m", version], cls.repository)

        source.git(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                    "-c", "gpg.format=ssh", "-c", "user.signingkey=" + str(cls.keyfile),
                    "tag", "-s", "v0.5.3", "-m", "mismatched package version"], cls.repository)

    @classmethod
    def tearDownClass(cls):
        cls.fixture.cleanup()

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.work = Path(self.temp.name).resolve()
        self.store = Store(self.work / "cargo")
        with self.store.locked():
            pass

    def publish(self, version="v0.5.0", previous=None):
        binary = self.work / "binary"
        binary.write_bytes(version.encode())
        self.store.publish(binary, version, version[-1] * 40, self.key, previous)
        return self.store.current()[0]

    def run_cli(self, *args):
        with redirect_stdout(io.StringIO()):
            cli.main([*args, "--cargo-home", str(self.store.home)])

    def test_real_signed_source_build_install_update_and_rollback(self):
        real_fetch = source.fetch
        def fixture_fetch(path, tag, key):
            return real_fetch(path, tag, key, str(self.repository))
        with patch.object(source, "fetch", side_effect=fixture_fetch):
            self.run_cli("install", "--version", "v0.5.0", "--key", str(self.keyfile.with_suffix(".pub")))
            first = self.store.current()
            self.assertEqual(first[1]["tag"], "v0.5.0")
            self.run_cli("update", "--version", "v0.5.1")
            self.assertEqual(self.store.current()[1]["previous"], first[0].name)
            self.run_cli("rollback")
            self.assertEqual(self.store.current()[1]["tag"], "v0.5.0")
            self.assertEqual(subprocess.check_output([str(self.store.link), "--version"], text=True).strip(),
                             "aether-foyer 0.5.0")

    def test_unsigned_release_rejected(self):
        with self.assertRaises(subprocess.CalledProcessError):
            source.fetch(self.work / "source", "v0.5.2", self.key, str(self.repository))

    def test_signed_tag_with_wrong_package_version_rejected(self):
        with self.assertRaisesRegex(ValueError, "package version disagree"):
            source.fetch(self.work / "source", "v0.5.3", self.key, str(self.repository))

    def test_wrong_signing_key_rejected(self):
        other = self.work / "other"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(other)], check=True)
        with self.assertRaises(subprocess.CalledProcessError):
            source.fetch(self.work / "source", "v0.5.0", other.with_suffix(".pub").read_text(), str(self.repository))

    def test_first_install_requires_trusted_key_before_network(self):
        with patch.object(source, "latest") as latest:
            with self.assertRaisesRegex(ValueError, "First install requires"):
                self.run_cli("install")
            latest.assert_not_called()

    def test_build_failure_leaves_current_binary_unchanged(self):
        original = self.publish()
        with patch.object(source, "fetch", return_value="a" * 40), \
             patch.object(source, "build", side_effect=ValueError("build failed")):
            with self.assertRaisesRegex(ValueError, "build failed"):
                self.run_cli("update", "--version", "v0.5.1")
        self.assertEqual(self.store.current()[0], original)

    def test_atomic_activation_failure_keeps_previous_binary(self):
        with self.store.locked():
            original = self.publish()
            with patch("installer.storage.os.replace", side_effect=OSError("disk failure")):
                with self.assertRaises(OSError):
                    self.publish("v0.5.1", original.name)
            self.assertEqual(self.store.current()[0], original)
            self.assertEqual(list(self.store.link.parent.glob(".foyer-*")), [])

    def test_downgrade_rejected(self):
        with self.store.locked():
            self.publish("v0.5.1")
        with self.assertRaisesRegex(ValueError, "Downgrades"):
            self.run_cli("update", "--version", "v0.5.0")

    def test_parallel_install_rejected(self):
        with self.store.locked():
            with self.assertRaisesRegex(ValueError, "Another Foyer"):
                self.run_cli("status")

    def test_existing_unmanaged_binary_preserved(self):
        self.store.link.parent.mkdir(parents=True, exist_ok=True)
        self.store.link.write_text("other installation")
        with self.assertRaisesRegex(ValueError, "not managed"):
            self.run_cli("install")
        self.assertEqual(self.store.link.read_text(), "other installation")

    def test_tampered_binary_blocks_update(self):
        with self.store.locked():
            release = self.publish()
        (release / "bin/aether-foyer").write_text("changed")
        with self.assertRaisesRegex(ValueError, "does not match"):
            self.run_cli("update", "--version", "v0.5.1")

    def test_tampered_backup_blocks_rollback(self):
        with self.store.locked():
            old = self.publish()
            current = self.publish("v0.5.1", old.name)
            (old / "bin/aether-foyer").write_text("changed")
            with self.assertRaisesRegex(ValueError, "does not match"):
                self.store.rollback()
            self.assertEqual(self.store.current()[0], current)

    def test_versions_cannot_inject_refs_or_paths(self):
        for value in ("../v0.5.0", "v0.5.0-rc1", "v0.05.0", "--upload-pack=x", "main"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                source.version_tuple(value)

    def test_repeated_install_does_not_rebuild(self):
        with self.store.locked():
            self.publish()
        with patch.object(source, "fetch") as fetch:
            self.run_cli("update", "--version", "v0.5.0")
            fetch.assert_not_called()


if __name__ == "__main__":
    unittest.main()

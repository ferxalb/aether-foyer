"""Validate release artifacts without packaging a developer's application binary."""
import hashlib
from pathlib import Path
import plistlib
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from package_release import package


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "target/release").mkdir(parents=True)
        binary = self.root / "target/release/aether-foyer"
        binary.write_text('#!/bin/sh\nprintf "aether-foyer 0.5.0\\n"\n')
        binary.chmod(0o755)
        (self.root / "assets/brand").mkdir(parents=True)
        (self.root / "assets/brand/Foyer.icns").write_bytes(b"fixture icon")
        (self.root / "scripts/__pycache__").mkdir(parents=True)
        (self.root / "scripts/install.py").write_text("# fixture installer\n")
        (self.root / "scripts/__pycache__/cache.pyc").write_bytes(b"cache")

    def test_archive_has_app_metadata_icon_executable_and_no_python_cache(self):
        archive = package(self.root, "v0.5.0", "ARM64")
        with tarfile.open(archive) as tar:
            prefix = "foyer-v0.5.0-macos-arm64/"
            info = plistlib.loads(tar.extractfile(prefix + "Foyer.app/Contents/Info.plist").read())
            self.assertEqual(info["CFBundleExecutable"], "aether-foyer")
            self.assertEqual(info["CFBundleIconFile"], "Foyer.icns")
            self.assertEqual(info["CFBundleShortVersionString"], "0.5.0")
            self.assertEqual(tar.extractfile(prefix + "Foyer.app/Contents/Resources/Foyer.icns").read(), b"fixture icon")
            self.assertTrue(tar.getmember(prefix + "Foyer.app/Contents/MacOS/aether-foyer").mode & 0o111)
            self.assertIn(prefix + "scripts/install.py", tar.getnames())
            self.assertFalse(any("__pycache__" in name for name in tar.getnames()))
        checksum = archive.with_name(archive.name + ".sha256").read_text().split()[0]
        self.assertEqual(checksum, hashlib.sha256(archive.read_bytes()).hexdigest())

    def test_wrong_binary_version_produces_no_archive(self):
        with self.assertRaisesRegex(ValueError, "wrong version"):
            package(self.root, "v0.5.1", "ARM64")
        self.assertFalse((self.root / "dist").exists())

    def test_unknown_architecture_rejected(self):
        with self.assertRaisesRegex(ValueError, "architecture"):
            package(self.root, "v0.5.0", "universal")

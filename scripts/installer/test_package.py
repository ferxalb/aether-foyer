"""Exercise real Mach-O slices, lipo, bundle signing and archive contents."""
import hashlib
from pathlib import Path
import plistlib
import subprocess
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from package_release import package


@unittest.skipUnless(sys.platform == "darwin", "Requires macOS build tools")
class PackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "assets/brand").mkdir(parents=True)
        (self.root / "assets/brand/Foyer.icns").write_bytes(b"fixture icon")
        source = self.root / "main.c"
        source.write_text('#include <stdio.h>\nint main(void) { puts("aether-foyer 0.5.0"); }\n')
        self.slices = {}
        for arch in ("arm64", "x86_64"):
            binary = self.root / arch
            subprocess.run(["cc", "-arch", arch, "-mmacosx-version-min=12.0", str(source), "-o", str(binary)], check=True)
            self.slices[arch] = binary

    def test_universal_signed_bundle_without_development_scripts(self):
        archive = package(self.root, "v0.5.0", self.slices)
        with tarfile.open(archive) as tar:
            prefix = "foyer-v0.5.0-macos-universal/Foyer.app/Contents/"
            info = plistlib.loads(tar.extractfile(prefix + "Info.plist").read())
            self.assertEqual(info["CFBundleShortVersionString"], "0.5.0")
            self.assertEqual(info["LSMinimumSystemVersion"], "12.0")
            self.assertIn(prefix + "_CodeSignature/CodeResources", tar.getnames())
            self.assertFalse(any("scripts/" in name for name in tar.getnames()))
            tar.extractall(self.root / "unpacked", filter="data")
        app = self.root / "unpacked/foyer-v0.5.0-macos-universal/Foyer.app"
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)
        binary = app / "Contents/MacOS/aether-foyer"
        self.assertEqual(set(subprocess.check_output(["lipo", "-archs", str(binary)], text=True).split()), {"arm64", "x86_64"})
        self.assertEqual(subprocess.check_output([str(binary)], text=True).strip(), "aether-foyer 0.5.0")
        self.assertEqual((self.root / "dist/SHA256SUMS").read_text(), hashlib.sha256(archive.read_bytes()).hexdigest() + "  " + archive.name + "\n")
        with self.assertRaisesRegex(ValueError, "overwrite"):
            package(self.root, "v0.5.0", self.slices)

    def test_missing_or_mislabelled_slice_rejected(self):
        with self.assertRaisesRegex(ValueError, "Both"):
            package(self.root, "v0.5.0", {"arm64": self.slices["arm64"]})
        with self.assertRaisesRegex(ValueError, "architectures"):
            package(self.root, "v0.5.0", {"arm64": self.slices["x86_64"], "x86_64": self.slices["arm64"]})

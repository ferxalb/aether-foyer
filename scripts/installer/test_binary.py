"""Run the real shell installer against signed fixtures; never touch a real install."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from package_release import package


@unittest.skipUnless(sys.platform == "darwin", "Requires macOS tools; run in macOS CI")
class BinaryInstallerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory()
        cls.base = Path(cls.temp.name)
        cls.key = cls.base / "key"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(cls.key)], check=True)
        cls.public = cls.key.with_suffix(".pub").read_text().split()
        cls.public = " ".join(cls.public[:2])
        cls.assets = cls.base / "assets"
        cls.assets.mkdir()
        for version in ("0.5.0", "0.5.1"):
            root = cls.base / version
            (root / "assets/brand").mkdir(parents=True)
            (root / "assets/brand/Foyer.icns").write_bytes(b"icon")
            src = root / "main.c"
            src.write_text('#include <stdio.h>\nint main(void) { puts("aether-foyer ' + version + '"); }\n')
            slices = {}
            for arch in ("arm64", "x86_64"):
                slices[arch] = root / arch
                subprocess.run(["cc", "-arch", arch, "-mmacosx-version-min=12.0", str(src), "-o", str(slices[arch])], check=True)
            package(root, "v" + version, slices)
            subprocess.run(["ssh-keygen", "-Y", "sign", "-f", str(cls.key), "-n", "foyer-artifact", str(root / "dist/SHA256SUMS")], check=True, capture_output=True)
            shutil.copytree(root / "dist", cls.assets / ("v" + version))

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.work = Path(self.temp.name)
        self.home = self.work / "home"
        self.home.mkdir()
        self.mockbin = self.work / "bin"
        self.mockbin.mkdir()
        self.assets = self.work / "assets"
        shutil.copytree(self.__class__.assets, self.assets)
        self.root = self.home / "Library/Application Support/AETHER Foyer/distribution"
        self.link = self.home / "Applications/Foyer.app"
        template = (Path(__file__).resolve().parents[1] / "install.sh").read_text()
        # Only the isolated test copy substitutes the signer and network tool.
        template = template.replace("PATH=/usr/bin:", "PATH=" + str(self.mockbin) + ":/usr/bin:")
        template = template.replace("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMd8b3rT2UE3Yq/xt2jUQOD2l/dgGvzd4baCumQw/zDO", self.public)
        self.script = self.work / "install.sh"
        self.script.write_text(template)
        curl = self.mockbin / "curl"
        curl.write_text("#!" + sys.executable + '''
import os, pathlib, shutil, sys
args = sys.argv[1:]
url = next(x for x in args if x.startswith("https://"))
if url.endswith("/latest"):
    print("https://github.com/ferxalb/aether-foyer/releases/tag/v0.5.1", end="")
else:
    tag, name = url.split("/download/")[1].split("/")
    shutil.copyfile(pathlib.Path(os.environ["FIXTURE_ASSETS"]) / tag / name, args[args.index("-o")+1])
''')
        curl.chmod(0o755)
        self.env = dict(os.environ, HOME=str(self.home), FIXTURE_ASSETS=str(self.assets))

    def run_installer(self, *args, success=True):
        result = subprocess.run(["/bin/sh", str(self.script), *args], env=self.env, text=True, capture_output=True)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        return result

    def install(self):
        self.run_installer("install", "v0.5.0")

    def test_install_latest_update_status_and_rollback(self):
        self.install()
        self.assertIn("v0.5.0", self.run_installer("status").stdout)
        self.run_installer("update")
        self.assertIn("v0.5.1", os.readlink(self.link))
        self.run_installer("rollback")
        self.assertIn("v0.5.0", os.readlink(self.link))
        self.run_installer("update")  # reuse retained release after rollback
        self.assertIn("v0.5.1", os.readlink(self.link))

    def test_invalid_signature_or_archive_keeps_active_app(self):
        self.install()
        manifest = self.assets / "v0.5.1/SHA256SUMS"
        original = manifest.read_bytes()
        manifest.write_bytes(original.replace(b"foyer", b"other"))
        self.run_installer("update", success=False)
        manifest.write_bytes(original)
        archive = next((self.assets / "v0.5.1").glob("*.tar.gz"))
        archive.write_bytes(b"broken archive")
        self.run_installer("update", success=False)
        self.assertIn("v0.5.0", os.readlink(self.link))

    def test_downgrade_and_tampered_rollback_are_rejected(self):
        self.install()
        self.run_installer("update")
        self.run_installer("update", "v0.5.0", success=False)
        backup = self.root / "releases/v0.5.0/Foyer.app/Contents/Resources/Foyer.icns"
        backup.write_bytes(b"tampered")
        self.run_installer("rollback", success=False)
        self.assertIn("v0.5.1", os.readlink(self.link))

    def test_unmanaged_app_and_concurrent_operation_are_preserved(self):
        self.link.mkdir(parents=True)
        self.run_installer("install", "v0.5.0", success=False)
        self.assertTrue(self.link.is_dir())
        self.link.rmdir()
        (self.root / "lock").mkdir()
        self.run_installer("install", "v0.5.0", success=False)
        self.assertFalse(self.link.exists())

    def test_failed_activation_preserves_previous_app(self):
        self.install()
        mv = self.mockbin / "mv"
        mv.write_text('#!/bin/sh\nif [ "$1" = -fh ]; then exit 1; fi\nexec /bin/mv "$@"\n')
        mv.chmod(0o755)
        self.run_installer("update", success=False)
        self.assertIn("v0.5.0", os.readlink(self.link))
        self.assertFalse((self.root / "lock").exists())
        mv.unlink()
        self.run_installer("update")
        self.assertIn("v0.5.1", os.readlink(self.link))

    def test_unstable_version_rejected_before_download(self):
        for tag in ("../v0.5.0", "v0.5.0-rc1", "v00.5.0", "main"):
            with self.subTest(tag=tag):
                self.run_installer("install", tag, success=False)

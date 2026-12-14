"""Operate a pair of disposable app and CLI destinations; never touch the user's install."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class InstallTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.apps = self.root / "Applications"
        self.bin = self.root / "bin"
        self.link = self.bin / "cadio"
        self.bundle = self.apps / "Cadio.app"

    def run_installer(self, *args, ok=True, installed=False):
        paths = ["--installed-app", self.bundle] if installed else ["--app-dir", self.apps, "--bin-dir", self.bin]
        proc = subprocess.run(["sh", ROOT / "scripts/install.sh", *paths, *args], capture_output=True, text=True,
                              env={**os.environ, "HOME": str(self.root / "home")})
        self.assertEqual(proc.returncode == 0, ok, proc.stdout + proc.stderr)
        return proc.stdout if ok else proc.stderr

    def fixture(self, version):
        app = self.root / version / "Cadio.app"
        exe = app / "Contents/MacOS/cadio"
        exe.parent.mkdir(parents=True)
        exe.write_text(f"#!/bin/sh\necho {version}\n")
        exe.chmod(0o755)
        numeric = version.split("-")[0]
        build = version.split("-beta.")[-1] if "-beta." in version else numeric
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps({
            "CFBundleIdentifier": "systems.thinksmart.cadio", "CFBundleExecutable": "cadio",
            "CFBundleShortVersionString": numeric, "CFBundleVersion": build,
            "CadioReleaseVersion": version, "CFBundlePackageType": "APPL"}))
        return app

    def test_local_install_update_uses_one_bundle_and_preserves_documents(self):
        self.run_installer("--local", self.fixture("0.1.0"))
        self.assertEqual(self.link.resolve(), self.bundle / "Contents/MacOS/cadio")
        doc = self.root / "part.cadio"
        doc.write_text("unchanged")
        self.run_installer("--local", self.fixture("0.1.1"), installed=True)
        self.assertEqual(subprocess.check_output([self.link], text=True).strip(), "0.1.1")
        self.assertEqual(doc.read_text(), "unchanged")
        self.run_installer("channel", "beta", installed=True)
        self.assertIn("beta", self.run_installer("channel", installed=True))

    def test_unowned_entry_and_failed_upgrade_leave_existing_install_untouched(self):
        self.bin.mkdir()
        self.link.write_text("another binary")
        app = self.fixture("0.1.0")
        self.run_installer("--local", app, ok=False)
        self.assertEqual(self.link.read_text(), "another binary")
        self.assertFalse(self.bundle.exists())
        self.link.unlink()
        self.run_installer("--local", app)
        archive = self.root / "corrupt.zip"
        archive.write_bytes(b"corrupt")
        target = subprocess.check_output(["uname", "-m"], text=True).strip()
        target = {"arm64":"aarch64", "x86_64":"x86_64"}[target] + "-apple-darwin"
        manifest = self.root / "latest.json"
        manifest.write_text(json.dumps({"product":"cadio", "schema_version":1,
            "channel":"stable", "version":"0.2.0", "targets":{target:{
            "url":archive.as_uri(), "notarized":True, "sha256":hashlib.sha256(b"expected").hexdigest()}}}))
        self.assertIn("archive checksum mismatch", self.run_installer("--manifest-url", manifest.as_uri(), ok=False, installed=True))
        self.assertEqual(subprocess.check_output([self.link], text=True).strip(), "0.1.0")
        self.assertTrue(self.link.is_symlink())

    def test_passive_check_caches_the_selected_channel_and_manual_check_refreshes(self):
        self.run_installer("--local", self.fixture("0.1.0"))
        target = {"arm64":"aarch64", "x86_64":"x86_64"}[os.uname().machine] + "-apple-darwin"
        manifest = self.root / "feed.json"
        def feed(version, channel):
            manifest.write_text(json.dumps({"product":"cadio", "schema_version":1,
                "channel":channel, "version":version, "targets":{target:{
                "url":"https://example.invalid/release.zip","notarized":True,"sha256":"0"*64}}}))
        def check(passive):
            args = ["--passive"] if passive else []
            return json.loads(self.run_installer("--check", "--json", "--manifest-url",
                              manifest.as_uri(), *args, installed=True))["version"]
        feed("0.1.1", "stable")
        self.assertEqual(check(True), "0.1.1")
        feed("0.1.2", "stable")
        self.assertEqual(check(True), "0.1.1")
        self.assertEqual(check(False), "0.1.2")
        self.run_installer("channel", "beta", installed=True)
        feed("0.1.3-beta.1", "beta")
        self.assertEqual(check(True), "0.1.3-beta.1")
        self.assertEqual(subprocess.check_output([self.link], text=True).strip(), "0.1.0")

    def test_receipt_write_failure_restores_the_original_bundle(self):
        self.run_installer("--local", self.fixture("0.1.0"))
        before = (self.apps / ".cadio-install.json").read_bytes()
        new = self.fixture("0.1.1")
        # Fail at the last durable step, after the two bundles have exchanged names.
        hook = self.root / "python-hook"
        hook.mkdir()
        (hook / "sitecustomize.py").write_text(
            "import os\nfrom pathlib import Path\nsaved=os.replace\n"
            "def replace(a,b,*args,**kwargs):\n"
            "    if Path(b).name=='.cadio-install.json': raise OSError('receipt write failed')\n"
            "    return saved(a,b,*args,**kwargs)\nos.replace=replace\n")
        proc = subprocess.run(["sh", ROOT/"scripts/install.sh", "--installed-app", self.bundle,
                               "--local", new], capture_output=True, text=True,
                              env={**os.environ, "PYTHONPATH":str(hook)})
        self.assertNotEqual(proc.returncode, 0)
        self.assertIn("receipt write failed", proc.stderr)
        self.assertEqual((self.apps / ".cadio-install.json").read_bytes(), before)
        self.assertEqual(subprocess.check_output([self.link], text=True).strip(), "0.1.0")

    def test_one_line_bootstrap_reads_the_whole_stream_and_keeps_its_arguments(self):
        local = self.fixture("0.1.0")
        stream = (ROOT / "scripts/install.sh").read_bytes()
        result = subprocess.run(["sh", "-s", "--", "--channel", "beta", "--local", local,
                                 "--app-dir", self.apps, "--bin-dir", self.bin],
                                input=stream, capture_output=True,
                                env={**os.environ, "HOME": str(self.root/"home")})
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertEqual(self.run_installer("channel", installed=True).strip(), "beta")
        self.assertEqual(self.link.resolve(), self.bundle/"Contents/MacOS/cadio")

    def test_dry_run_and_channel_guard(self):
        self.run_installer("--dry-run", "--local", self.fixture("0.2.0"))
        self.assertFalse(self.apps.exists())
        self.assertFalse(self.bin.exists())
        self.run_installer("--channel", "dev", "--local", self.fixture("0.2.1"), ok=False)

    def test_dated_beta_semver_ordering_and_update_checks(self):
        self.run_installer("--channel", "beta", "--local", self.fixture("0.1.0-beta.20261214.42"))
        target = {"arm64":"aarch64", "x86_64":"x86_64"}[os.uname().machine] + "-apple-darwin"
        manifest = self.root / "beta-feed.json"
        def check(version, channel="beta"):
            manifest.write_text(json.dumps({"product":"cadio", "schema_version":1,
                "channel":channel, "version":version, "targets":{target:{
                "url":"https://example.invalid/release.zip", "signed":True, "notarized":True, "sha256":"0"*64}}}))
            return json.loads(self.run_installer("--check", "--json", "--channel", channel,
                                                 "--manifest-url", manifest.as_uri(), installed=True))
        self.assertFalse(check("0.1.0-beta.1")["available"])
        self.assertFalse(check("0.1.0-beta.20261214.42")["available"])
        nxt = check("0.1.0-beta.20261214.43")
        self.assertTrue(nxt["available"])
        self.assertEqual(nxt["version"], "0.1.0-beta.20261214.43")
        next_patch = check("0.1.1-beta.20261214.44")
        self.assertTrue(next_patch["available"])
        self.assertEqual(next_patch["version"], "0.1.1-beta.20261214.44")
        stable = check("0.1.0", channel="stable")
        self.assertTrue(stable["available"])
        self.assertEqual(stable["version"], "0.1.0")


if __name__ == "__main__":
    unittest.main()

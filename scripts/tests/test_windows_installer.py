"""Cross-platform Windows packaging checks and Windows disposable-home installer verification."""
import hashlib
import importlib.util
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS_DIR = ROOT / "scripts"


def load_package_windows():
    sys.path.insert(0, str(SCRIPTS_DIR))
    try:
        spec = importlib.util.spec_from_file_location(
            "package_windows", SCRIPTS_DIR / "package-windows.py"
        )
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod
    finally:
        if str(SCRIPTS_DIR) in sys.path:
            sys.path.remove(str(SCRIPTS_DIR))


class WindowsPackagingMetadataTest(unittest.TestCase):
    """Runs on every host OS to validate Windows packaging metadata and zero-interpreter bootstrap."""

    def test_version_triple_manifest_and_zip_contract(self):
        mod = load_package_windows()

        # Semantic version & channel validation matches Linux/macOS packaging rules.
        mod.validate_version("0.1.0", "0.1.0", "stable")
        mod.validate_version("0.1.0-beta.42", "0.1.0", "beta")
        mod.validate_version("0.1.0-beta.20261225.1", "0.1.0", "beta")
        mod.validate_version("0.1.1-beta.20261225.2", "0.1.0", "beta")
        for bad_ver, chan in [
            ("v0.1.0", "stable"),
            ("0.1.2-beta.1", "beta"),
            ("0.1.0-beta.1", "stable"),
            ("0.1.0", "beta"),
            ("0.1.1", "stable"),
        ]:
            with self.assertRaises(ValueError, msg=f"{bad_ver}/{chan}"):
                mod.validate_version(bad_ver, "0.1.0", chan)

        # Target triple normalization.
        self.assertEqual(mod.target_triple("AMD64"), "x86_64-pc-windows-msvc")
        self.assertEqual(mod.target_triple("x86_64"), "x86_64-pc-windows-msvc")
        self.assertEqual(mod.target_triple("ARM64"), "aarch64-pc-windows-msvc")
        with self.assertRaises(ValueError):
            mod.target_triple("i686")

        # Deterministic archive + v1 manifest contract.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bundle = root / "Cadio"
            (bundle / "bin").mkdir(parents=True)
            (bundle / "share" / "cadio").mkdir(parents=True)
            (bundle / "bin" / "cadio.exe").write_bytes(b"MZ-placeholder-cadio")
            (bundle / "bin" / "cadio-installer.exe").write_bytes(b"MZ-placeholder-installer")
            (bundle / "share" / "cadio" / "release.json").write_text(
                json.dumps({"product": "cadio", "version": "0.1.0", "target": "x86_64-pc-windows-msvc"}),
                encoding="utf-8",
            )
            archive = root / "cadio-0.1.0-x86_64-pc-windows-msvc.zip"
            mod.create_windows_zip(bundle, archive)
            with zipfile.ZipFile(archive, "r") as zf:
                names = set(zf.namelist())
                self.assertIn("Cadio/bin/cadio.exe", names)
                self.assertIn("Cadio/bin/cadio-installer.exe", names)
                self.assertIn("Cadio/share/cadio/release.json", names)
                self.assertTrue(all("\\" not in name for name in names))

            raw = archive.read_bytes()
            sha = hashlib.sha256(raw).hexdigest()
            manifest = mod.build_manifest(
                version="0.1.0",
                channel="stable",
                triple="x86_64-pc-windows-msvc",
                archive_name=archive.name,
                sha256_hex=sha,
                size_bytes=len(raw),
                commit="cd45adf",
                target_sha="cd45adf" + "0" * 33,
            )
            self.assertEqual(manifest["schema_version"], 1)
            self.assertEqual(manifest["product"], "cadio")
            self.assertEqual(manifest["channel"], "stable")
            self.assertEqual(manifest["version"], "0.1.0")
            self.assertEqual(manifest["commit"], "cd45adf")
            self.assertEqual(manifest["target_sha"], "cd45adf" + "0" * 33)
            neutral_meta = mod.build_release_metadata(
                "0.1.0-beta.20261225.1",
                "x86_64-pc-windows-msvc",
                commit="cd45adf",
                channel_neutral=True,
            )
            self.assertEqual(neutral_meta["version"], "0.1.0")
            self.assertEqual(neutral_meta["commit"], "cd45adf")
            entry = manifest["targets"]["x86_64-pc-windows-msvc"]
            self.assertTrue(entry["url"].startswith("https://github.com/thinksmart-systems/cadio/releases/download/v0.1.0/"))
            self.assertTrue(re.fullmatch(r"[0-9a-f]{64}", entry["sha256"]))
            self.assertEqual(entry["size"], len(raw))

            with self.assertRaises(ValueError):
                mod.build_manifest(
                    version="0.1.0",
                    channel="stable",
                    triple="x86_64-pc-windows-msvc",
                    archive_name=archive.name,
                    sha256_hex=sha.upper(),
                    size_bytes=len(raw),
                )

    def test_install_ps1_uses_only_powershell_builtins_and_forbids_interpreters(self):
        script = (SCRIPTS_DIR / "install.ps1").read_text(encoding="utf-8")
        self.assertIn("Tls12", script)
        self.assertIn("Get-FileHash", script)
        self.assertIn("System.IO.Compression.ZipFile", script)
        self.assertIn("--bootstrap-manifest", script)
        self.assertIn("--bootstrap-archive", script)
        self.assertIn("Cadio/bin/cadio-installer.exe", script)

        non_comment = "\n".join(
            line for line in script.splitlines() if not line.lstrip().startswith("#")
        ).lower()
        for forbidden in ("python", "python3", "node", "jq", "cargo", "winget", "choco", "scoop", "curl"):
            self.assertNotRegex(
                non_comment,
                rf"\b{re.escape(forbidden)}\b",
                f"install.ps1 must never probe or invoke `{forbidden}`",
            )


def _find_powershell():
    for exe in ("pwsh", "powershell.exe", "powershell"):
        found = shutil.which(exe)
        if found:
            return found
    raise RuntimeError("PowerShell executable not found")


def _build_windows_helper():
    if os.environ.get("TEST_INSTALLER"):
        return Path(os.environ["TEST_INSTALLER"]).resolve()
    source = ROOT / "tools" / "cadio-installer"
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"],
            cwd=source,
        )
    )
    subprocess.run(["cargo", "build", "--locked"], cwd=source, check=True)
    return Path(metadata["target_directory"]) / "debug" / "cadio-installer.exe"


@unittest.skipUnless(sys.platform == "win32", "Windows native installation")
class WindowsInstallDisposableHomeTest(unittest.TestCase):
    """End-to-end disposable-home verification of install.ps1 and cadio-installer.exe on Windows."""

    def setUp(self):
        self.helper = _build_windows_helper()
        self.ps = _find_powershell()
        self.pkg = load_package_windows()
        self.triple = self.pkg.target_triple()
        self.tmp = tempfile.TemporaryDirectory(prefix="cadio-win-inst-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.home = self.root / "home"
        self.local_app_data = self.home / "AppData" / "Local"
        self.docs = self.home / "Documents"
        self.docs.mkdir(parents=True)
        self.local_app_data.mkdir(parents=True)

        # User document that installer transactions must never modify.
        self.user_doc = self.docs / "bracket.cadio"
        self.user_doc.write_text("# user-owned-cadio-doc\n", encoding="utf-8")

        # Prepend failing interpreter traps onto PATH for every installer/bootstrap invocation.
        self.traps = self.root / "traps"
        self.traps.mkdir()
        self.trap_log = self.root / "trap-invocations.log"
        for tool in ("python", "python3", "python2", "node", "jq", "cargo", "winget", "choco", "scoop"):
            shim = self.traps / f"{tool}.cmd"
            shim.write_bytes(
                f'@echo off\r\necho {tool}>> "%CADIO_TRAP_LOG%"\r\nexit /b 99\r\n'.encode("ascii")
            )

        self.trap_env = {
            **os.environ,
            "USERPROFILE": str(self.home),
            "HOME": str(self.home),
            "LOCALAPPDATA": str(self.local_app_data),
            "CADIO_TRAP_LOG": str(self.trap_log),
            "PATH": f"{self.traps};{os.environ.get('PATH', '')}",
        }
        self.addCleanup(self._assert_no_traps_fired)

    def _assert_no_traps_fired(self):
        if self.trap_log.exists():
            self.fail(f"end-user Windows install probed forbidden tool(s):\n{self.trap_log.read_text()}")

    def _build_fixture_exe(self, version, dest_exe):
        src = self.root / f"stub_{version.replace('.', '_').replace('-', '_')}.rs"
        src.write_text(
            f'fn main() {{ println!("cadio {version}"); }}\n',
            encoding="utf-8",
        )
        subprocess.run(
            ["rustc", "-C", "opt-level=0", "-o", str(dest_exe), str(src)],
            check=True,
        )

    def _make_release(self, version, channel):
        release_dir = self.root / f"rel-{version}"
        bundle = release_dir / "stage" / "Cadio"
        (bundle / "bin").mkdir(parents=True)
        (bundle / "share" / "cadio").mkdir(parents=True)
        self._build_fixture_exe(version, bundle / "bin" / "cadio.exe")
        shutil.copy2(self.helper, bundle / "bin" / "cadio-installer.exe")
        (bundle / "share" / "cadio" / "release.json").write_text(
            json.dumps({"product": "cadio", "version": version, "target": self.triple}),
            encoding="utf-8",
        )
        archive_name = f"cadio-{version}-{self.triple}.zip"
        archive = release_dir / archive_name
        self.pkg.create_windows_zip(bundle, archive)
        raw = archive.read_bytes()
        sha = hashlib.sha256(raw).hexdigest()
        feed_name = "beta.json" if channel == "beta" else "latest.json"
        feed_path = release_dir / feed_name
        manifest = {
            "schema_version": 1,
            "product": "cadio",
            "version": version,
            "channel": channel,
            "targets": {
                self.triple: {
                    "url": archive.as_uri(),
                    "sha256": sha,
                    "size": len(raw),
                }
            },
        }
        feed_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        (release_dir / "checksums.txt").write_text(f"{sha}  {archive_name}\n", encoding="utf-8")
        return release_dir, bundle, archive, feed_path, sha

    def _run_ps1(self, *args, ok=True):
        proc = subprocess.run(
            [
                self.ps,
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(SCRIPTS_DIR / "install.ps1"),
                *map(str, args),
            ],
            capture_output=True,
            text=True,
            env=self.trap_env,
        )
        self.assertEqual(proc.returncode == 0, ok, proc.stdout + proc.stderr)
        return proc.stdout if ok else (proc.stdout + proc.stderr)

    def _run_installer(self, *args, ok=True):
        proc = subprocess.run(
            [str(self.helper), *map(str, args)],
            capture_output=True,
            text=True,
            env=self.trap_env,
        )
        self.assertEqual(proc.returncode == 0, ok, proc.stdout + proc.stderr)
        return proc.stdout if ok else (proc.stdout + proc.stderr)

    def _run_cli(self, cli_cmd):
        proc = subprocess.run(
            ["cmd.exe", "/c", str(cli_cmd), "--version"],
            capture_output=True,
            text=True,
            env=self.trap_env,
            check=True,
        )
        return proc.stdout.strip()

    def test_full_windows_install_upgrade_channel_switch_and_rollback(self):
        rel_010, bundle_010, _zip_010, feed_010, _sha_010 = self._make_release("0.1.0", "stable")
        rel_011, bundle_011, zip_011, feed_011, sha_011 = self._make_release("0.1.1", "stable")
        _rel_beta, _bundle_beta, _zip_beta, feed_beta, _sha_beta = self._make_release(
            "0.1.2-beta.20261225.1", "beta"
        )

        programs = self.local_app_data / "Programs"
        app = programs / "Cadio"
        receipt = programs / ".cadio-install.json"
        cli = self.local_app_data / "Cadio" / "bin" / "cadio.cmd"

        # 1. Dry-run leaves disposable home untouched.
        self._run_ps1("--dry-run", "--manifest-url", feed_010.as_uri())
        self.assertFalse(app.exists())
        self.assertFalse(cli.exists())
        self.assertFalse(receipt.exists())

        # 2. Unowned CLI file in --bin-dir is refused without overwriting.
        unowned_bin = self.root / "unowned-bin"
        unowned_bin.mkdir()
        unowned_cli = unowned_bin / "cadio.cmd"
        unowned_cli.write_bytes(b"echo someone-else\r\n")
        err = self._run_installer("--local", bundle_010, "--bin-dir", unowned_bin, ok=False)
        self.assertIn("refusing to replace an unowned CLI", err)
        self.assertEqual(unowned_cli.read_bytes(), b"echo someone-else\r\n")

        # 3. Fresh install via scripts/install.ps1 under interpreter traps.
        self._run_ps1("--manifest-url", feed_010.as_uri())
        self.assertTrue((app / "bin" / "cadio.exe").is_file())
        self.assertTrue((app / "bin" / "cadio-installer.exe").is_file())
        self.assertTrue(cli.is_file())
        self.assertTrue(receipt.is_file())
        self.assertEqual(self._run_cli(cli), "cadio 0.1.0")

        # 4. Corrupted SHA-256 archive is refused before activation by both install.ps1 and installer.
        bad_dir = self.root / "corrupt-rel"
        shutil.copytree(rel_011, bad_dir)
        bad_zip = bad_dir / zip_011.name
        bad_zip.write_bytes(bad_zip.read_bytes() + b"tampered")
        bad_feed = bad_dir / "latest.json"
        bad_manifest = json.loads(bad_feed.read_text(encoding="utf-8"))
        bad_manifest["targets"][self.triple]["url"] = bad_zip.as_uri()
        bad_feed.write_text(json.dumps(bad_manifest, indent=2) + "\n", encoding="utf-8")

        ps1_corrupt = self._run_ps1("--manifest-url", bad_feed.as_uri(), ok=False)
        self.assertIn("checksum mismatch", ps1_corrupt)
        inst_corrupt = self._run_installer(
            "--installed-app", app, "--manifest-url", bad_feed.as_uri(), ok=False
        )
        self.assertIn("checksum mismatch", inst_corrupt)
        self.assertEqual(self._run_cli(cli), "cadio 0.1.0")

        # 5. Failure-injection rollback: make receipt read-only so persistence fails AFTER directory swap.
        receipt_before = receipt.read_bytes()
        os.chmod(receipt, stat.S_IREAD)
        try:
            rb_err = self._run_installer(
                "--installed-app", app, "--manifest-url", feed_011.as_uri(), ok=False
            )
            self.assertIn("receipt write failed", rb_err)
        finally:
            os.chmod(receipt, stat.S_IREAD | stat.S_IWRITE)
        self.assertEqual(receipt.read_bytes(), receipt_before)
        self.assertEqual(self._run_cli(cli), "cadio 0.1.0")

        # 6. Clean upgrade 0.1.0 -> 0.1.1 via install.ps1 and --check --json parity.
        self._run_ps1("--manifest-url", feed_011.as_uri())
        self.assertEqual(self._run_cli(cli), "cadio 0.1.1")
        check_same = json.loads(
            self._run_installer(
                "--installed-app", app, "--manifest-url", feed_011.as_uri(), "--check", "--json"
            )
        )
        self.assertFalse(check_same["available"])
        self.assertEqual(check_same["version"], "0.1.1")

        # Development --local bundle must not replace a public installation.
        local_refuse = self._run_installer("--installed-app", app, "--local", bundle_011, ok=False)
        self.assertIn("cannot replace", local_refuse)

        # 7. Channel switch stable -> beta -> upgrade via install.ps1 (receipt channel auto-detect).
        self._run_installer("--installed-app", app, "channel", "beta")
        self.assertEqual(self._run_installer("--installed-app", app, "channel").strip(), "beta")
        beta_check = json.loads(
            self._run_installer(
                "--installed-app",
                app,
                "--manifest-url",
                feed_beta.as_uri(),
                "--check",
                "--json",
            )
        )
        self.assertTrue(beta_check["available"])
        self.assertEqual(beta_check["channel"], "beta")
        self.assertEqual(beta_check["version"], "0.1.2-beta.20261225.1")

        self._run_ps1("--manifest-url", feed_beta.as_uri())
        self.assertEqual(self._run_cli(cli), "cadio 0.1.2-beta.20261225.1")

        # 7b. Channel-neutral beta -> byte-for-byte promoted stable upgrade.
        neutral_dir = self.root / "rel-neutral-0.1.2"
        neutral_bundle = neutral_dir / "stage" / "Cadio"
        (neutral_bundle / "bin").mkdir(parents=True)
        (neutral_bundle / "share" / "cadio").mkdir(parents=True)
        self._build_fixture_exe("0.1.2", neutral_bundle / "bin" / "cadio.exe")
        shutil.copy2(self.helper, neutral_bundle / "bin" / "cadio-installer.exe")
        (neutral_bundle / "share" / "cadio" / "release.json").write_text(
            json.dumps({"product": "cadio", "version": "0.1.2", "target": self.triple, "commit": "e1e932c"}),
            encoding="utf-8",
        )
        neutral_zip = neutral_dir / f"cadio-0.1.2-beta.20261226.2-{self.triple}.zip"
        self.pkg.create_windows_zip(neutral_bundle, neutral_zip)
        neutral_raw = neutral_zip.read_bytes()
        neutral_sha = hashlib.sha256(neutral_raw).hexdigest()
        neutral_beta_feed = neutral_dir / "beta.json"
        neutral_beta_feed.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "product": "cadio",
                    "version": "0.1.2-beta.20261226.2",
                    "channel": "beta",
                    "commit": "e1e932c",
                    "target_sha": "e1e932c8" + "0" * 32,
                    "targets": {
                        self.triple: {
                            "url": neutral_zip.as_uri(),
                            "sha256": neutral_sha,
                            "size": len(neutral_raw),
                        }
                    },
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        self._run_installer("--installed-app", app, "--channel", "beta", "--manifest-url", neutral_beta_feed.as_uri())
        self.assertEqual(self._run_cli(cli), "cadio 0.1.2")

        promoted_stable_feed = neutral_dir / "latest.json"
        promoted_stable_feed.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "product": "cadio",
                    "version": "0.1.2",
                    "channel": "stable",
                    "commit": "e1e932c",
                    "target_sha": "e1e932c8" + "0" * 32,
                    "promoted_from": "0.1.2-beta.20261226.2",
                    "targets": {
                        self.triple: {
                            "url": neutral_zip.as_uri(),
                            "sha256": neutral_sha,
                            "size": len(neutral_raw),
                        }
                    },
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        self._run_installer("--installed-app", app, "--channel", "stable", "--manifest-url", promoted_stable_feed.as_uri())
        promoted_check = json.loads(
            self._run_installer(
                "--installed-app", app, "--channel", "stable", "--manifest-url", promoted_stable_feed.as_uri(), "--check", "--json"
            )
        )
        self.assertFalse(promoted_check["available"])
        self.assertEqual(promoted_check["version"], "0.1.2")

        # 8. User documents remain untouched throughout all transactions.
        self.assertEqual(self.user_doc.read_text(encoding="utf-8"), "# user-owned-cadio-doc\n")
        self.assertEqual(sha_011, hashlib.sha256(zip_011.read_bytes()).hexdigest())


if __name__ == "__main__":
    unittest.main()

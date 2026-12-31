#!/usr/bin/env python3
"""Offline tri-platform packaging, bundle integrity, and Windows Authenticode signing readiness audit."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import traceback
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS_DIR = ROOT / "scripts"
WORKFLOW_BUILD = ROOT / ".github" / "workflows" / "_release-build.yml"
INSTALLER_SRC = ROOT / "tools" / "cadio-installer" / "src"


def _load_script(name: str, filename: str):
    sys.path.insert(0, str(SCRIPTS_DIR))
    try:
        spec = importlib.util.spec_from_file_location(name, SCRIPTS_DIR / filename)
        assert spec is not None and spec.loader is not None
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod
    finally:
        if str(SCRIPTS_DIR) in sys.path:
            sys.path.remove(str(SCRIPTS_DIR))


pkg_win = _load_script("cadio_pkg_windows_audit", "package-windows.py")
pkg_mac = _load_script("cadio_pkg_macos_audit", "package-macos.py")
pkg_lin = _load_script("cadio_pkg_linux_audit", "package-linux.py")


class WindowsAuthenticodeSigningHookTest(unittest.TestCase):
    """Verify explicit opt-in Windows Authenticode signing hook, fail-closed guards, and dry-run diagnostics."""

    def test_unconfigured_environment_reports_clear_diagnostics_without_crashing(self):
        cfg = pkg_win.resolve_signing_config({}, signtool_which=lambda _: None)
        self.assertFalse(cfg["ready"])
        self.assertEqual(cfg["cert_mode"], "none")
        self.assertEqual(cfg["digest_alg"], "sha256")
        self.assertTrue(any("CADIO_WIN_CERT_PFX" in err for err in cfg["errors"]))
        self.assertTrue(any("signtool" in err.lower() for err in cfg["errors"]))

        report = pkg_win.run_authenticode_signing(
            Path("Cadio"), env={}, dry_run=True, signtool_which=lambda _: None
        )
        self.assertEqual(report["mode"], "dry_run")
        self.assertFalse(report["ready"])
        self.assertEqual(report["targets"], ["bin/cadio-installer.exe", "bin/cadio.exe"])
        self.assertEqual(len(report["commands"]), 4)
        self.assertEqual(report["commands"][0][1], "sign")
        self.assertEqual(report["commands"][1][1], "verify")

        with self.assertRaisesRegex(ValueError, "environment is incomplete"):
            pkg_win.run_authenticode_signing(
                Path("Cadio"), env={}, dry_run=False, signtool_which=lambda _: None
            )

    def test_pfx_mode_redacts_password_in_dry_run_and_executes_ordered_sign_and_verify(self):
        secret = "super-secret-pfx-pass-999"
        with tempfile.TemporaryDirectory(prefix="cadio-win-sign-") as tmp:
            root = Path(tmp)
            pfx = root / "codesign.pfx"
            pfx.write_bytes(b"fake-pfx-placeholder")
            bundle = root / "Cadio"
            (bundle / "bin").mkdir(parents=True)
            (bundle / "bin" / "cadio.exe").write_bytes(b"MZ-cadio")
            (bundle / "bin" / "cadio-installer.exe").write_bytes(b"MZ-installer")

            env = {
                "SIGNTOOL": r"C:\SDK\signtool.exe",
                "CADIO_WIN_CERT_PFX": str(pfx),
                "CADIO_WIN_CERT_PASSWORD": secret,
                "CADIO_WIN_TIMESTAMP_URL": "https://timestamp.digicert.com",
            }
            cfg = pkg_win.resolve_signing_config(env)
            self.assertTrue(cfg["ready"], cfg["errors"])
            self.assertEqual(cfg["cert_mode"], "pfx")
            self.assertTrue(cfg["has_pfx_password"])
            self.assertNotIn(secret, json.dumps(cfg))

            dry = pkg_win.run_authenticode_signing(bundle, env=env, dry_run=True)
            self.assertTrue(dry["ready"])
            self.assertEqual(dry["mode"], "dry_run")
            serialized = json.dumps(dry)
            self.assertNotIn(secret, serialized)
            self.assertIn("<REDACTED>", serialized)

            recorded = []

            def fake_runner(cmd, check=False):
                self.assertTrue(check)
                recorded.append(cmd)
                return subprocess.CompletedProcess(cmd, 0)

            res = pkg_win.run_authenticode_signing(
                bundle, env=env, dry_run=False, runner=fake_runner
            )
            self.assertEqual(res["mode"], "signed")
            self.assertEqual(len(recorded), 4)
            # Helper signed & verified BEFORE main executable (matching macOS nesting order).
            self.assertTrue(recorded[0][-1].endswith("cadio-installer.exe"))
            self.assertEqual(recorded[0][1], "sign")
            self.assertIn("/fd", recorded[0])
            self.assertIn("sha256", recorded[0])
            self.assertIn("/tr", recorded[0])
            self.assertEqual(recorded[1][1:4], ["verify", "/pa", "/v"])
            self.assertTrue(recorded[1][-1].endswith("cadio-installer.exe"))
            self.assertTrue(recorded[2][-1].endswith("cadio.exe"))
            self.assertEqual(recorded[2][1], "sign")
            self.assertTrue(recorded[3][-1].endswith("cadio.exe"))
            self.assertEqual(recorded[3][1:4], ["verify", "/pa", "/v"])

            # Proof writer emits deterministic metadata and never leaks PFX password.
            proof = root / "signing-proof-x86_64-pc-windows-msvc.txt"
            pkg_win.write_signing_proof(
                proof,
                version="0.1.2",
                target="x86_64-pc-windows-msvc",
                signed=True,
                authenticode_status="signed",
                cert_mode=res["cert_mode"],
                digest_alg=res["digest_alg"],
                timestamp_url=res["timestamp_url"],
                bundle_version="0.1.2",
                commit="df73b95",
                target_sha="df73b95" + "0" * 33,
                archive_sha256="a" * 64,
            )
            proof_text = proof.read_text(encoding="utf-8")
            self.assertIn("signed=true\n", proof_text)
            self.assertIn("authenticode_status=signed\n", proof_text)
            self.assertIn("digest_alg=sha256\n", proof_text)
            self.assertIn("binaries=bin/cadio-installer.exe,bin/cadio.exe\n", proof_text)
            self.assertNotIn(secret, proof_text)

    def test_signing_subprocess_failure_redacts_pfx_password_and_severs_exception_chain(self):
        secret = "ultra-secret-pfx-token-4242"
        with tempfile.TemporaryDirectory(prefix="cadio-win-sign-fail-") as tmp:
            root = Path(tmp)
            pfx = root / "codesign.pfx"
            pfx.write_bytes(b"fake-pfx-placeholder")
            bundle = root / "Cadio"
            (bundle / "bin").mkdir(parents=True)
            (bundle / "bin" / "cadio.exe").write_bytes(b"MZ-cadio")
            (bundle / "bin" / "cadio-installer.exe").write_bytes(b"MZ-installer")

            env = {
                "SIGNTOOL": r"C:\SDK\signtool.exe",
                "CADIO_WIN_CERT_PFX": str(pfx),
                "CADIO_WIN_CERT_PASSWORD": secret,
            }

            def failing_runner(cmd, check=False):
                self.assertIn(secret, cmd)
                raise subprocess.CalledProcessError(1, cmd)

            with self.assertRaises(RuntimeError) as ctx:
                pkg_win.run_authenticode_signing(
                    bundle, env=env, dry_run=False, runner=failing_runner
                )
            exc = ctx.exception
            self.assertIsNone(exc.__cause__)
            self.assertTrue(exc.__suppress_context__)
            msg = str(exc)
            formatted_tb = "".join(
                traceback.format_exception(type(exc), exc, exc.__traceback__)
            )
            self.assertIn("exit status 1", msg)
            self.assertIn("<REDACTED>", msg)
            self.assertNotIn(secret, msg)
            self.assertNotIn(secret, formatted_tb)

            def missing_tool_runner(cmd, check=False):
                raise FileNotFoundError(2, "No such file or directory", cmd[0])

            with self.assertRaises(RuntimeError) as os_ctx:
                pkg_win.run_authenticode_signing(
                    bundle, env=env, dry_run=False, runner=missing_tool_runner
                )
            os_exc = os_ctx.exception
            self.assertIsNone(os_exc.__cause__)
            self.assertTrue(os_exc.__suppress_context__)
            os_tb = "".join(
                traceback.format_exception(type(os_exc), os_exc, os_exc.__traceback__)
            )
            self.assertNotIn(secret, str(os_exc))
            self.assertNotIn(secret, os_tb)

    def test_sha1_store_mode_and_fail_closed_validation(self):
        good_sha1 = "a1b2c3d4" * 5
        env = {
            "CADIO_WIN_SIGNTOOL": "signtool.exe",
            "CADIO_WIN_CERT_SHA1": good_sha1.upper(),
            "CADIO_WIN_CERT_STORE": "My",
            "CADIO_WIN_CERT_MACHINE_STORE": "true",
            "CADIO_WIN_SIGN_DIGEST": "sha384",
        }
        cfg = pkg_win.resolve_signing_config(env)
        self.assertTrue(cfg["ready"], cfg["errors"])
        self.assertEqual(cfg["cert_mode"], "sha1")
        self.assertEqual(cfg["cert_sha1"], good_sha1)
        cmds = pkg_win.build_signtool_commands(Path("Cadio"), cfg, redact_secrets=True)
        self.assertIn("/sha1", cmds[0])
        self.assertIn(good_sha1, cmds[0])
        self.assertIn("/s", cmds[0])
        self.assertIn("My", cmds[0])
        self.assertIn("/sm", cmds[0])
        self.assertIn("sha384", cmds[0])

        # Weak SHA-1 file digest must be rejected fail-closed.
        weak_cfg = pkg_win.resolve_signing_config({**env, "CADIO_WIN_SIGN_DIGEST": "sha1"})
        self.assertFalse(weak_cfg["ready"])
        self.assertTrue(any("CADIO_WIN_SIGN_DIGEST" in e for e in weak_cfg["errors"]))

        # Conflicting cert modes must be rejected fail-closed.
        conflict = pkg_win.resolve_signing_config(
            {**env, "CADIO_WIN_CERT_PFX": "cert.pfx"}
        )
        self.assertFalse(conflict["ready"])
        self.assertEqual(conflict["cert_mode"], "conflict")

        # Malformed thumbprint and bad timestamp URL must be rejected fail-closed.
        bad_thumb = pkg_win.resolve_signing_config(
            {**env, "CADIO_WIN_CERT_SHA1": "not-hex"}
        )
        self.assertFalse(bad_thumb["ready"])
        bad_ts = pkg_win.resolve_signing_config(
            {**env, "CADIO_WIN_TIMESTAMP_URL": "ftp://invalid.example"}
        )
        self.assertFalse(bad_ts["ready"])

    def test_cli_sign_dry_run_works_cross_platform_without_live_keys(self):
        clean_env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("CADIO_WIN_", "SIGNTOOL"))
        }
        proc = subprocess.run(
            [sys.executable, str(SCRIPTS_DIR / "package-windows.py"), "--sign-dry-run"],
            env=clean_env,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        payload = json.loads(proc.stdout)
        self.assertEqual(payload["mode"], "dry_run")
        self.assertEqual(payload["targets"], ["bin/cadio-installer.exe", "bin/cadio.exe"])
        self.assertIn("errors", payload)

        # Unsigned build_manifest preserves original schema without adding `signed`;
        # signed=True explicitly records `signed: true`.
        sha = hashlib.sha256(b"zip").hexdigest()
        unsigned_manifest = pkg_win.build_manifest(
            "0.1.2", "stable", "x86_64-pc-windows-msvc", "cadio.zip", sha, 3
        )
        self.assertNotIn("signed", unsigned_manifest["targets"]["x86_64-pc-windows-msvc"])
        signed_manifest = pkg_win.build_manifest(
            "0.1.2", "stable", "x86_64-pc-windows-msvc", "cadio.zip", sha, 3, signed=True
        )
        self.assertTrue(signed_manifest["targets"]["x86_64-pc-windows-msvc"]["signed"])


class TriPlatformPackagingIntegrityAuditTest(unittest.TestCase):
    """Cross-platform offline audit of macOS, Linux, Windows packagers, workflows, and native installer."""

    def test_tri_platform_version_commit_and_channel_neutral_metadata_parity(self):
        sha40 = "df73b957" + "a" * 32
        short = "df73b95"
        for mod in (pkg_mac, pkg_lin, pkg_win):
            mod.validate_version("0.1.2", "0.1.2", "stable")
            mod.validate_version("0.1.3-beta.20261231.1", "0.1.2", "beta")
            mod.validate_commit_and_sha(short, sha40)
            with self.assertRaises(ValueError):
                mod.validate_commit_and_sha("deadbee", sha40)
            with self.assertRaises(ValueError):
                mod.validate_version("0.1.2-beta.1", "0.1.2", "stable")

        plist = pkg_mac.build_info_plist(
            "0.1.3-beta.20261231.1",
            build_number="20261231.1",
            commit=short,
            channel_neutral=True,
        )
        self.assertEqual(plist["CFBundleIdentifier"], "systems.thinksmart.cadio")
        self.assertEqual(plist["CFBundleShortVersionString"], "0.1.3")
        self.assertEqual(plist["CFBundleVersion"], "20261231.1")
        self.assertEqual(plist["CadioBuildCommit"], short)
        self.assertNotIn("CadioReleaseVersion", plist)

        lin_meta = pkg_lin.build_release_metadata(
            "0.1.3-beta.20261231.1", "x86_64-unknown-linux-gnu", commit=short, channel_neutral=True
        )
        win_meta = pkg_win.build_release_metadata(
            "0.1.3-beta.20261231.1", "x86_64-pc-windows-msvc", commit=short, channel_neutral=True
        )
        self.assertEqual(lin_meta["version"], "0.1.3")
        self.assertEqual(win_meta["version"], "0.1.3")
        self.assertEqual(lin_meta["commit"], short)
        self.assertEqual(win_meta["commit"], short)

    def test_macos_codesign_order_and_native_installer_security_invariants(self):
        cmds = pkg_mac.codesign_commands(Path("Cadio.app"), ["--options", "runtime", "--sign", "ID"])
        targets = [cmd[-1] for cmd in cmds]
        self.assertEqual(
            targets,
            [
                "Cadio.app/Contents/Resources/bin/alan",
                "Cadio.app/Contents/MacOS/cadio-installer",
                "Cadio.app/Contents/MacOS/cadio",
                "Cadio.app",
                "Cadio.app",
            ],
        )
        self.assertIn("--verify", cmds[-1])
        self.assertIn("--deep", cmds[-1])
        self.assertIn("--strict", cmds[-1])

        # Verify native installer enforces binary header/signature verification and path-traversal refusal on all 3 OSes.
        mac_rs = (INSTALLER_SRC / "macos.rs").read_text(encoding="utf-8")
        lin_rs = (INSTALLER_SRC / "linux.rs").read_text(encoding="utf-8")
        win_rs = (INSTALLER_SRC / "windows.rs").read_text(encoding="utf-8")
        self.assertIn("codesign", mac_rs)
        self.assertIn("spctl", mac_rs)
        self.assertIn("ParentDir", mac_rs)
        self.assertIn(r"\x7fELF\x02\x01", lin_rs)
        self.assertIn("ParentDir", lin_rs)
        self.assertIn("unexpected link or device in archive", lin_rs)
        self.assertIn("PE\\0\\0", win_rs)
        self.assertIn("ParentDir", win_rs)
        self.assertIn("is_symlink_or_reparse", win_rs)

        # Verify release build workflow exercises all 3 targets and verifies merged checksums.
        wf = WORKFLOW_BUILD.read_text(encoding="utf-8")
        for needle in (
            "package-macos:",
            "package-linux:",
            "package-windows:",
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "x86_64-pc-windows-msvc",
            "sha256sum -c checksums.txt",
            "codesign --verify --deep --strict",
            "xcrun stapler validate",
            "spctl --assess --type execute",
            "test_linux_installer.py",
            "test_windows_installer.py",
        ):
            self.assertIn(needle, wf, f"_release-build.yml missing {needle!r}")


if __name__ == "__main__":
    unittest.main()

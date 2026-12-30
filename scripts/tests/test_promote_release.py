"""Offline verification suite for scripts/promote-release.py. No network or credentials."""

from __future__ import annotations

import hashlib
import importlib.util
import io
import json
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

SCRIPTS_DIR = Path(__file__).resolve().parents[1]


def _load_module(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS_DIR / filename)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


promote_mod = _load_module("promote_release", "promote-release.py")
publish_mod = _load_module("publish_release", "publish-release.py")


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _fake_elf_x86_64(tag: bytes = b"cadio-linux") -> bytes:
    buf = bytearray(64)
    buf[0:6] = b"\x7fELF\x02\x01"
    buf[18:20] = (62).to_bytes(2, "little")
    return bytes(buf) + tag


def _fake_pe_x86_64(tag: bytes = b"cadio-win") -> bytes:
    buf = bytearray(128)
    buf[0:2] = b"MZ"
    buf[60:64] = (64).to_bytes(4, "little")
    buf[64:68] = b"PE\0\0"
    buf[68:70] = (0x8664).to_bytes(2, "little")
    return bytes(buf) + tag


def _zip_add_bytes(zf: zipfile.ZipFile, name: str, data: bytes, mode: int = 0o100644) -> None:
    info = zipfile.ZipInfo(name)
    info.external_attr = (mode & 0xFFFF) << 16
    zf.writestr(info, data)


def _git(repo: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", "-C", str(repo), *args],
        text=True,
        capture_output=True,
        check=True,
        env=promote_mod.sanitized_git_env(),
    )
    return proc.stdout.strip()


class PromoteReleaseTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="cadio-promote-test-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.repo_slug = "thinksmart-systems/cadio"

        # Set up a real bare remote + local working repo with origin/main.
        self.origin = self.root / "origin.git"
        self.origin.mkdir()
        _git(self.origin, "init", "--bare", "-b", "main")

        self.repo = self.root / "repo"
        self.repo.mkdir()
        _git(self.repo, "init", "-b", "main")
        _git(self.repo, "config", "user.name", "Cadio Test")
        _git(self.repo, "config", "user.email", "test@cadio.local")
        _git(self.repo, "remote", "add", "origin", str(self.origin))

        self.cargo_version = "0.1.0"
        self.beta_ver = "0.1.0-beta.20261226.241"
        (self.repo / "Cargo.toml").write_text(
            f'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "{self.cargo_version}"\n',
            encoding="utf-8",
        )
        _git(self.repo, "add", "Cargo.toml")
        _git(self.repo, "commit", "-m", "initial 0.1.0")
        self.target_sha = _git(self.repo, "rev-parse", "HEAD")
        self.short_commit = self.target_sha[:7]
        _git(self.repo, "tag", "-a", f"v{self.beta_ver}", "-m", f"Beta {self.beta_ver}")
        _git(self.repo, "push", "origin", "main", f"refs/tags/v{self.beta_ver}")

    def _build_beta_fixture(
        self,
        name: str = "valid",
        *,
        beta_ver: str | None = None,
        target_sha: str | None = None,
        plist_overrides: dict | None = None,
        include_staple: bool = True,
        include_codesig: bool = True,
        linux_release_version: str | None = None,
        windows_release_version: str | None = None,
        macos_signed: bool = True,
        macos_notarized: bool = True,
        notary_status: str = "Accepted",
        notary_id: str = "sub-notary-241",
        proof_overrides: dict[str, str] | None = None,
        api_asset_overrides: dict[str, dict] | None = None,
    ) -> tuple[Path, Path, Path]:
        beta_ver = beta_ver or self.beta_ver
        target_sha = target_sha or self.target_sha
        short_commit = target_sha[:7]
        base_ver = beta_ver.split("-")[0]

        case_dir = self.root / name
        beta_dir = case_dir / "beta-assets"
        beta_dir.mkdir(parents=True)

        # 1. macOS channel-neutral signed/notarized/stapled zip
        plist = {
            "CFBundleIdentifier": "systems.thinksmart.cadio",
            "CFBundleName": "Cadio",
            "CFBundleDisplayName": "Cadio",
            "CFBundleExecutable": "cadio",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": base_ver,
            "CFBundleVersion": "20261226.241",
            "CadioBuildCommit": short_commit,
        }
        if plist_overrides:
            for k, v in plist_overrides.items():
                if v is None:
                    plist.pop(k, None)
                else:
                    plist[k] = v
        mac_name = f"cadio-{beta_ver}-aarch64-apple-darwin.zip"
        mac_path = beta_dir / mac_name
        with zipfile.ZipFile(mac_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            _zip_add_bytes(zf, "Cadio.app/Contents/Info.plist", plistlib.dumps(plist))
            _zip_add_bytes(zf, "Cadio.app/Contents/MacOS/cadio", b"#!/bin/sh\necho cadio 0.1.0\n", 0o100755)
            _zip_add_bytes(zf, "Cadio.app/Contents/MacOS/cadio-installer", b"installer-macho", 0o100755)
            _zip_add_bytes(zf, "Cadio.app/Contents/Resources/bin/alan", b"alan-macho", 0o100755)
            if include_codesig:
                _zip_add_bytes(zf, "Cadio.app/Contents/_CodeSignature/CodeResources", b"<plist/>")
            if include_staple:
                _zip_add_bytes(zf, "Cadio.app/Contents/CodeResources", b"stapled-ticket-bytes")

        # 2. Linux channel-neutral tar.gz
        linux_name = f"cadio-{beta_ver}-x86_64-unknown-linux-gnu.tar.gz"
        linux_path = beta_dir / linux_name
        linux_meta = {
            "product": "cadio",
            "version": linux_release_version or base_ver,
            "target": "x86_64-unknown-linux-gnu",
            "commit": short_commit,
        }
        with tarfile.open(linux_path, "w:gz") as tf:
            for rel, payload, mode in [
                ("Cadio/bin/cadio", _fake_elf_x86_64(), 0o755),
                ("Cadio/bin/cadio-installer", _fake_elf_x86_64(b"installer"), 0o755),
                ("Cadio/share/cadio/release.json", json.dumps(linux_meta).encode("utf-8"), 0o644),
            ]:
                info = tarfile.TarInfo(name=rel)
                info.size = len(payload)
                info.mode = mode
                tf.addfile(info, io.BytesIO(payload))

        # 3. Windows channel-neutral zip
        win_name = f"cadio-{beta_ver}-x86_64-pc-windows-msvc.zip"
        win_path = beta_dir / win_name
        win_meta = {
            "product": "cadio",
            "version": windows_release_version or base_ver,
            "target": "x86_64-pc-windows-msvc",
            "commit": short_commit,
        }
        with zipfile.ZipFile(win_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            _zip_add_bytes(zf, "Cadio/bin/cadio.exe", _fake_pe_x86_64())
            _zip_add_bytes(zf, "Cadio/bin/cadio-installer.exe", _fake_pe_x86_64(b"win-inst"))
            _zip_add_bytes(zf, "Cadio/share/cadio/release.json", json.dumps(win_meta).encode("utf-8"))

        # 4. Installers
        (beta_dir / "install.sh").write_text("#!/bin/sh\necho bootstrap\n", encoding="utf-8")
        (beta_dir / "install.ps1").write_text("# bootstrap\n", encoding="utf-8")

        # 5. Audit proofs
        notary_path = beta_dir / promote_mod.NOTARY_JSON
        notary_path.write_text(
            json.dumps({"id": notary_id, "status": notary_status, "message": "Processing complete"}) + "\n",
            encoding="utf-8",
        )
        proof_kv = {
            "product": "cadio",
            "version": beta_ver,
            "target": "aarch64-apple-darwin",
            "signed": "true",
            "notarized": "true",
            "notary_status": notary_status,
            "team_id": "ABCDE12345",
            "bundle_version": base_ver,
            "cf_bundle_version": "20261226.241",
            "commit": short_commit,
            "target_sha": target_sha,
            "notary_id": notary_id,
            "archive_sha256": _sha256(mac_path),
        }
        if proof_overrides:
            for k, v in proof_overrides.items():
                if v is None:
                    proof_kv.pop(k, None)
                else:
                    proof_kv[k] = v
        (beta_dir / promote_mod.SIGNING_PROOF).write_text(
            "".join(f"{k}={v}\n" for k, v in proof_kv.items()),
            encoding="utf-8",
        )

        # 6. beta.json & checksums.txt
        mac_sha = _sha256(mac_path)
        linux_sha = _sha256(linux_path)
        win_sha = _sha256(win_path)
        sh_sha = _sha256(beta_dir / "install.sh")
        ps1_sha = _sha256(beta_dir / "install.ps1")

        beta_manifest = {
            "schema_version": 1,
            "product": "cadio",
            "channel": "beta",
            "version": beta_ver,
            "channel_neutral": True,
            "commit": short_commit,
            "target_sha": target_sha,
            "targets": {
                "aarch64-apple-darwin": {
                    "url": f"https://github.com/{self.repo_slug}/releases/download/v{beta_ver}/{mac_name}",
                    "sha256": mac_sha,
                    "signed": macos_signed,
                    "notarized": macos_notarized,
                },
                "x86_64-unknown-linux-gnu": {
                    "url": f"https://github.com/{self.repo_slug}/releases/download/v{beta_ver}/{linux_name}",
                    "sha256": linux_sha,
                },
                "x86_64-pc-windows-msvc": {
                    "url": f"https://github.com/{self.repo_slug}/releases/download/v{beta_ver}/{win_name}",
                    "sha256": win_sha,
                    "size": win_path.stat().st_size,
                },
            },
        }
        (beta_dir / "beta.json").write_text(json.dumps(beta_manifest, indent=2) + "\n", encoding="utf-8")
        checksum_rows = [
            (mac_sha, mac_name),
            (sh_sha, "install.sh"),
            (linux_sha, linux_name),
            (win_sha, win_name),
            (ps1_sha, "install.ps1"),
        ]
        (beta_dir / "checksums.txt").write_text(
            "".join(f"{sha}  {fname}\n" for sha, fname in checksum_rows),
            encoding="utf-8",
        )

        # 7. Rolling beta-v2.json copy & GitHub Release API metadata JSON
        rolling_manifest = case_dir / "beta-v2.json"
        shutil.copyfile(beta_dir / "beta.json", rolling_manifest)

        api_assets = []
        for path in sorted(beta_dir.iterdir()):
            entry = {
                "name": path.name,
                "state": "uploaded",
                "size": path.stat().st_size,
                "digest": f"sha256:{_sha256(path)}",
            }
            if api_asset_overrides and path.name in api_asset_overrides:
                entry.update(api_asset_overrides[path.name])
            api_assets.append(entry)
        release_json = case_dir / "beta-release.json"
        release_json.write_text(
            json.dumps(
                {
                    "tagName": f"v{beta_ver}",
                    "isDraft": False,
                    "isPrerelease": True,
                    "targetCommitish": target_sha,
                    "assets": api_assets,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        return beta_dir, release_json, rolling_manifest

    def test_happy_path_byte_for_byte_promotion_across_all_targets_and_publish(self):
        beta_dir, release_json, rolling_manifest = self._build_beta_fixture("happy")
        out_dir = self.root / "happy-out"
        summary_path = self.root / "happy-summary.json"

        summary = promote_mod.promote(
            beta_dir=beta_dir,
            output_dir=out_dir,
            repo_root=self.repo,
            repo=self.repo_slug,
            beta_release_json=release_json,
            rolling_beta_manifest=rolling_manifest,
            require_release_digest=True,
            check_remote_tags=True,
            check_source_tag=True,
            summary_out=summary_path,
        )

        self.assertEqual(summary["version"], "0.1.0")
        self.assertEqual(summary["tag"], "v0.1.0")
        self.assertEqual(summary["promoted_from"], self.beta_ver)
        self.assertEqual(summary["target_sha"], self.target_sha)
        self.assertEqual(summary["commit"], self.short_commit)
        self.assertTrue(summary_path.is_file())

        # Every platform archive is copied byte-for-byte with identical SHA-256.
        for target, ext in promote_mod.TARGETS.items():
            beta_archive = beta_dir / f"cadio-{self.beta_ver}-{target}{ext}"
            stable_archive = out_dir / f"cadio-0.1.0-{target}{ext}"
            self.assertEqual(stable_archive.read_bytes(), beta_archive.read_bytes())
            self.assertEqual(_sha256(stable_archive), _sha256(beta_archive))

        latest = json.loads((out_dir / "latest.json").read_text(encoding="utf-8"))
        self.assertEqual(latest["schema_version"], 1)
        self.assertEqual(latest["product"], "cadio")
        self.assertEqual(latest["channel"], "stable")
        self.assertEqual(latest["version"], "0.1.0")
        self.assertEqual(latest["target_sha"], self.target_sha)
        self.assertEqual(latest["promoted_from"], self.beta_ver)
        self.assertTrue(latest["targets"]["aarch64-apple-darwin"]["signed"])
        self.assertTrue(latest["targets"]["aarch64-apple-darwin"]["notarized"])
        self.assertEqual(
            latest["targets"]["x86_64-pc-windows-msvc"]["size"],
            (out_dir / "cadio-0.1.0-x86_64-pc-windows-msvc.zip").stat().st_size,
        )

        proof_text = (out_dir / promote_mod.SIGNING_PROOF).read_text(encoding="utf-8")
        self.assertIn("version=0.1.0\n", proof_text)
        self.assertIn(f"promoted_from={self.beta_ver}\n", proof_text)
        self.assertIn("notary_id=sub-notary-241\n", proof_text)
        self.assertEqual(
            (out_dir / promote_mod.NOTARY_JSON).read_bytes(),
            (beta_dir / promote_mod.NOTARY_JSON).read_bytes(),
        )

        # Verify publish-release.py accepts and publishes the promoted output cleanly.
        publish_test_spec = importlib.util.spec_from_file_location(
            "test_release_publish_mod", SCRIPTS_DIR / "tests" / "test_release_publish.py"
        )
        publish_test_mod = importlib.util.module_from_spec(publish_test_spec)
        publish_test_spec.loader.exec_module(publish_test_mod)
        fake_gh = publish_test_mod.FakeGithub()
        fake_gh.tags["v0.1.0"] = self.target_sha
        publish_mod.publish(fake_gh, out_dir, "0.1.0", "stable", self.target_sha)
        live = fake_gh.releases["v0.1.0"]
        self.assertFalse(live["isDraft"])
        self.assertFalse(live["isPrerelease"])
        self.assertIn("latest.json", live["assets"])
        self.assertIn(promote_mod.SIGNING_PROOF, live["assets"])
        self.assertIn(promote_mod.NOTARY_JSON, live["assets"])

    def test_tampered_sha256_and_release_api_digest_failures_rejected(self):
        # 1. Corrupt archive byte fails checksums.txt verification.
        beta_dir, release_json, _ = self._build_beta_fixture("tamper-bytes")
        mac = beta_dir / f"cadio-{self.beta_ver}-aarch64-apple-darwin.zip"
        mac.write_bytes(mac.read_bytes() + b"x")
        with self.assertRaisesRegex(promote_mod.PromotionError, "SHA-256 mismatch"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-tamper-bytes",
                repo_root=self.repo,
                beta_release_json=release_json,
                require_release_digest=True,
            )

        # 2. GitHub Release API digest mismatch fails even if local checksums/manifest match.
        mac_name = f"cadio-{self.beta_ver}-aarch64-apple-darwin.zip"
        beta_dir2, release_json2, _ = self._build_beta_fixture(
            "tamper-api-digest",
            api_asset_overrides={mac_name: {"digest": "sha256:" + "0" * 64}},
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "GitHub Release API digest mismatch"):
            promote_mod.promote(
                beta_dir=beta_dir2,
                output_dir=self.root / "out-tamper-api",
                repo_root=self.repo,
                beta_release_json=release_json2,
                require_release_digest=True,
            )

        # 3. Incomplete upload state in GitHub Release API fails closed.
        beta_dir3, release_json3, _ = self._build_beta_fixture(
            "bad-api-state",
            api_asset_overrides={mac_name: {"state": "starter"}},
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "not uploaded"):
            promote_mod.promote(
                beta_dir=beta_dir3,
                output_dir=self.root / "out-bad-state",
                repo_root=self.repo,
                beta_release_json=release_json3,
                require_release_digest=True,
            )

        # 4. Missing API digest fails when require_release_digest=True.
        beta_dir4, release_json4, _ = self._build_beta_fixture(
            "missing-api-digest",
            api_asset_overrides={mac_name: {"digest": None}},
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "missing required GitHub Release API SHA-256 digest"):
            promote_mod.promote(
                beta_dir=beta_dir4,
                output_dir=self.root / "out-missing-digest",
                repo_root=self.repo,
                beta_release_json=release_json4,
                require_release_digest=True,
            )

    def test_missing_notarization_or_staple_rejected(self):
        cases = [
            ("notarized-false", dict(macos_notarized=False), "signed=true and notarized=true"),
            ("notary-invalid", dict(notary_status="Invalid"), "Accepted"),
            (
                "notary-id-mismatch",
                dict(proof_overrides={"notary_id": "different-id"}),
                "notary_id",
            ),
            (
                "missing-staple",
                dict(include_staple=False),
                "Cadio.app/Contents/CodeResources",
            ),
            (
                "missing-codesig",
                dict(include_codesig=False),
                "Cadio.app/Contents/_CodeSignature/CodeResources",
            ),
        ]
        for label, kwargs, expected_msg in cases:
            with self.subTest(case=label):
                beta_dir, release_json, _ = self._build_beta_fixture(label, **kwargs)
                with self.assertRaisesRegex(promote_mod.PromotionError, expected_msg):
                    promote_mod.promote(
                        beta_dir=beta_dir,
                        output_dir=self.root / f"out-{label}",
                        repo_root=self.repo,
                        beta_release_json=release_json,
                        require_release_digest=True,
                    )

    def test_non_neutral_bundles_rejected_across_macos_linux_and_windows(self):
        cases = [
            (
                "transition-macos-plist",
                dict(plist_overrides={"CadioReleaseVersion": self.beta_ver}),
                "Non-neutral CadioReleaseVersion",
            ),
            (
                "beta-short-version-plist",
                dict(plist_overrides={"CFBundleShortVersionString": self.beta_ver}),
                "Non-neutral or mismatched CFBundleShortVersionString",
            ),
            (
                "invalid-cfbundleversion",
                dict(
                    plist_overrides={"CFBundleVersion": "0.1.0-beta.241"},
                    proof_overrides={"cf_bundle_version": "0.1.0-beta.241"},
                ),
                "cf_bundle_version",
            ),
            (
                "non-neutral-linux",
                dict(linux_release_version=self.beta_ver),
                "Non-neutral or mismatched Linux release.json version",
            ),
            (
                "non-neutral-windows",
                dict(windows_release_version=self.beta_ver),
                "Non-neutral or mismatched Windows release.json version",
            ),
        ]
        for label, kwargs, expected_msg in cases:
            with self.subTest(case=label):
                beta_dir, release_json, _ = self._build_beta_fixture(label, **kwargs)
                with self.assertRaisesRegex(promote_mod.PromotionError, expected_msg):
                    promote_mod.promote(
                        beta_dir=beta_dir,
                        output_dir=self.root / f"out-{label}",
                        repo_root=self.repo,
                        beta_release_json=release_json,
                        require_release_digest=True,
                    )

    def test_version_mismatch_and_git_provenance_rejected(self):
        beta_dir, release_json, rolling_manifest = self._build_beta_fixture("ver-check")

        # 1. Explicit --version disagrees with Cargo.toml.
        with self.assertRaisesRegex(promote_mod.PromotionError, "Requested Stable version"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-ver-mismatch",
                repo_root=self.repo,
                version="0.2.0",
                beta_release_json=release_json,
            )

        # 2. Rolling beta-v2.json differs from immutable release beta.json.
        bad_rolling = self.root / "bad-rolling.json"
        bad_rolling.write_text('{"version": "0.1.0-beta.20261226.999"}\n', encoding="utf-8")
        with self.assertRaisesRegex(promote_mod.PromotionError, "Rolling beta/beta-v2.json differs"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-bad-rolling",
                repo_root=self.repo,
                rolling_beta_manifest=bad_rolling,
            )

        # 2b. Manifest explicitly marked channel_neutral=false (transition beta) is refused.
        trans_dir, _, _ = self._build_beta_fixture("transition-flag")
        trans_manifest = json.loads((trans_dir / "beta.json").read_text(encoding="utf-8"))
        trans_manifest["channel_neutral"] = False
        (trans_dir / "beta.json").write_text(json.dumps(trans_manifest, indent=2) + "\n", encoding="utf-8")
        with self.assertRaisesRegex(promote_mod.PromotionError, "channel_neutral=false"):
            promote_mod.promote(
                beta_dir=trans_dir,
                output_dir=self.root / "out-transition-flag",
                repo_root=self.repo,
            )

        # 3. Commit not on origin/main is refused.
        _git(self.repo, "checkout", "-b", "side-branch")
        (self.repo / "SIDE").write_text("side\n", encoding="utf-8")
        _git(self.repo, "add", "SIDE")
        _git(self.repo, "commit", "-m", "side commit")
        side_sha = _git(self.repo, "rev-parse", "HEAD")
        _git(self.repo, "checkout", "main")
        side_dir, side_rel, _ = self._build_beta_fixture("side-commit", target_sha=side_sha)
        with self.assertRaisesRegex(promote_mod.PromotionError, "not an ancestor of origin/main"):
            promote_mod.promote(
                beta_dir=side_dir,
                output_dir=self.root / "out-side",
                repo_root=self.repo,
                beta_release_json=side_rel,
            )

        # 4. Existing rolling_manifest still passes when unmodified.
        self.assertTrue(rolling_manifest.is_file())

    def test_existing_tag_resume_vs_mismatch_and_published_release_refusal(self):
        beta_dir, release_json, _ = self._build_beta_fixture("tag-resume")

        # Create a second distinct commit on main to test mismatched tag rejection.
        (self.repo / "SECOND").write_text("second\n", encoding="utf-8")
        _git(self.repo, "add", "SECOND")
        _git(self.repo, "commit", "-m", "second commit on main")
        other_sha = _git(self.repo, "rev-parse", "HEAD")
        _git(self.repo, "push", "origin", "main")

        # 1. Local tag pointing to a DIFFERENT commit must be refused fail-closed.
        _git(self.repo, "tag", "-a", "v0.1.0", other_sha, "-m", "Wrong commit tag")
        with self.assertRaisesRegex(promote_mod.PromotionError, "already exists locally pointing to"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-local-mismatch",
                repo_root=self.repo,
                beta_release_json=release_json,
            )

        # 2. Remote annotated tag pointing to a DIFFERENT commit must be refused even when absent locally.
        _git(self.repo, "push", "origin", "refs/tags/v0.1.0")
        _git(self.repo, "tag", "-d", "v0.1.0")
        with self.assertRaisesRegex(promote_mod.PromotionError, "already exists on origin pointing to"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-remote-mismatch",
                repo_root=self.repo,
                beta_release_json=release_json,
                check_remote_tags=True,
            )
        _git(self.repo, "push", "origin", ":refs/tags/v0.1.0")

        # 3. Annotated tag already pointing to exact target_sha (no release yet) resumes cleanly!
        _git(self.repo, "tag", "-a", "v0.1.0", self.target_sha, "-m", "Cadio v0.1.0")
        _git(self.repo, "push", "origin", "refs/tags/v0.1.0")
        before_tag_obj = _git(self.repo, "rev-parse", "refs/tags/v0.1.0")
        out_no_rel = self.root / "out-resume-no-release"
        summary_no_rel = promote_mod.promote(
            beta_dir=beta_dir,
            output_dir=out_no_rel,
            repo_root=self.repo,
            beta_release_json=release_json,
            require_release_digest=True,
            check_remote_tags=True,
            check_source_tag=True,
        )
        self.assertTrue(summary_no_rel["tag_exists_locally"])
        self.assertTrue(summary_no_rel["tag_exists_remotely"])
        self.assertFalse(summary_no_rel["resuming_draft"])
        # Existing annotated tag object was never overwritten or force-moved.
        self.assertEqual(_git(self.repo, "rev-parse", "refs/tags/v0.1.0"), before_tag_obj)

        # 4. Matching tag + interrupted partially-uploaded draft resumes and publishes cleanly via publish-release.py.
        interrupted_draft_json = self.root / "interrupted-draft.json"
        interrupted_draft_json.write_text(
            json.dumps(
                {
                    "tagName": "v0.1.0",
                    "isDraft": True,
                    "isPrerelease": False,
                    "targetCommitish": self.target_sha,
                    "assets": [
                        {"name": "cadio-0.1.0-aarch64-apple-darwin.zip"},
                        {"name": "install.sh"},
                    ],
                }
            ),
            encoding="utf-8",
        )
        out_resume_draft = self.root / "out-resume-draft"
        summary_draft = promote_mod.promote(
            beta_dir=beta_dir,
            output_dir=out_resume_draft,
            repo_root=self.repo,
            beta_release_json=release_json,
            stable_release_json=interrupted_draft_json,
            require_release_digest=True,
            check_remote_tags=True,
            check_source_tag=True,
        )
        self.assertTrue(summary_draft["resuming_draft"])

        # Verify publish-release.py resumes an interrupted draft (clobbering stale/partial assets) and publishes.
        publish_test_spec = importlib.util.spec_from_file_location(
            "test_release_publish_resume_mod", SCRIPTS_DIR / "tests" / "test_release_publish.py"
        )
        publish_test_mod = importlib.util.module_from_spec(publish_test_spec)
        publish_test_spec.loader.exec_module(publish_test_mod)
        fake_gh = publish_test_mod.FakeGithub()
        fake_gh.tags["v0.1.0"] = self.target_sha
        fake_gh.releases["v0.1.0"] = dict(
            tagName="v0.1.0",
            targetCommitish=self.target_sha,
            isDraft=True,
            isPrerelease=False,
            assets={
                "cadio-0.1.0-aarch64-apple-darwin.zip": b"interrupted-partial-bytes",
                "install.sh": b"stale-install-sh",
            },
            body="Interrupted draft",
        )
        publish_mod.publish(fake_gh, out_resume_draft, "0.1.0", "stable", self.target_sha)
        live = fake_gh.releases["v0.1.0"]
        self.assertFalse(live["isDraft"])
        self.assertEqual(
            live["assets"]["cadio-0.1.0-aarch64-apple-darwin.zip"],
            (out_resume_draft / "cadio-0.1.0-aarch64-apple-darwin.zip").read_bytes(),
        )
        self.assertEqual(
            live["assets"]["install.sh"],
            (out_resume_draft / "install.sh").read_bytes(),
        )

        # 5. Published (non-draft) Stable release must be refused fail-closed even when tag matches target_sha.
        published_json = self.root / "published-stable.json"
        published_json.write_text(
            json.dumps(
                {
                    "tagName": "v0.1.0",
                    "isDraft": False,
                    "isPrerelease": False,
                    "targetCommitish": self.target_sha,
                    "assets": [{"name": "latest.json"}],
                }
            ),
            encoding="utf-8",
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "already published"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-already-published",
                repo_root=self.repo,
                beta_release_json=release_json,
                stable_release_json=published_json,
                check_remote_tags=True,
            )

        # 6. Draft with unrecognized stray asset or wrong targetCommitish must be refused fail-closed.
        bad_asset_draft = self.root / "bad-asset-draft.json"
        bad_asset_draft.write_text(
            json.dumps(
                {
                    "tagName": "v0.1.0",
                    "isDraft": True,
                    "isPrerelease": False,
                    "targetCommitish": self.target_sha,
                    "assets": [{"name": "unexpected-stray.bin"}],
                }
            ),
            encoding="utf-8",
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "unrecognized assets"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-bad-asset-draft",
                repo_root=self.repo,
                beta_release_json=release_json,
                stable_release_json=bad_asset_draft,
                check_remote_tags=True,
            )

        wrong_sha_draft = self.root / "wrong-sha-draft.json"
        wrong_sha_draft.write_text(
            json.dumps(
                {
                    "tagName": "v0.1.0",
                    "isDraft": True,
                    "isPrerelease": False,
                    "targetCommitish": other_sha,
                    "assets": [{"name": "install.sh"}],
                }
            ),
            encoding="utf-8",
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "Existing non-empty draft release"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-wrong-sha-draft",
                repo_root=self.repo,
                beta_release_json=release_json,
                stable_release_json=wrong_sha_draft,
                check_remote_tags=True,
            )

        # 7. Lightweight matching remote tag (without local tag) also resolves cleanly to target_sha.
        _git(self.repo, "push", "origin", ":refs/tags/v0.1.0")
        _git(self.repo, "tag", "-d", "v0.1.0")
        _git(self.repo, "tag", "v0.1.0", self.target_sha)
        _git(self.repo, "push", "origin", "refs/tags/v0.1.0")
        _git(self.repo, "tag", "-d", "v0.1.0")
        summary_lw = promote_mod.promote(
            beta_dir=beta_dir,
            output_dir=self.root / "out-resume-lightweight",
            repo_root=self.repo,
            beta_release_json=release_json,
            check_remote_tags=True,
        )
        self.assertFalse(summary_lw["tag_exists_locally"])
        self.assertTrue(summary_lw["tag_exists_remotely"])

    def test_unsafe_archive_entries_rejected(self):
        # Symlink inside macOS zip must be rejected.
        beta_dir, _, _ = self._build_beta_fixture("symlink-mac")
        mac = beta_dir / f"cadio-{self.beta_ver}-aarch64-apple-darwin.zip"
        with zipfile.ZipFile(mac, "a") as zf:
            _zip_add_bytes(zf, "Cadio.app/Contents/evil-link", b"/etc/passwd", stat.S_IFLNK | 0o777)
        # Re-sign checksums and manifest so we specifically hit archive inspection.
        new_sha = _sha256(mac)
        manifest = json.loads((beta_dir / "beta.json").read_text(encoding="utf-8"))
        manifest["targets"]["aarch64-apple-darwin"]["sha256"] = new_sha
        (beta_dir / "beta.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        checks = (beta_dir / "checksums.txt").read_text(encoding="utf-8").splitlines()
        (beta_dir / "checksums.txt").write_text(
            "\n".join(
                f"{new_sha}  {mac.name}" if line.endswith(f"  {mac.name}") else line
                for line in checks
            )
            + "\n",
            encoding="utf-8",
        )
        proof_lines = (beta_dir / promote_mod.SIGNING_PROOF).read_text(encoding="utf-8").splitlines()
        (beta_dir / promote_mod.SIGNING_PROOF).write_text(
            "\n".join(
                f"archive_sha256={new_sha}" if line.startswith("archive_sha256=") else line
                for line in proof_lines
            )
            + "\n",
            encoding="utf-8",
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "Non-regular entry in macOS zip"):
            promote_mod.promote(
                beta_dir=beta_dir,
                output_dir=self.root / "out-symlink",
                repo_root=self.repo,
            )

    def test_cli_entrypoint_succeeds_and_fails_closed(self):
        beta_dir, release_json, rolling_manifest = self._build_beta_fixture("cli-e2e")
        out_dir = self.root / "cli-out"
        summary_out = self.root / "cli-summary.json"
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPTS_DIR / "promote-release.py"),
                "--beta-dir",
                str(beta_dir),
                "--beta-release-json",
                str(release_json),
                "--rolling-beta-manifest",
                str(rolling_manifest),
                "--require-release-digest",
                "--output-dir",
                str(out_dir),
                "--repo-root",
                str(self.repo),
                "--main-ref",
                "origin/main",
                "--check-remote-tags",
                "--check-source-tag",
                "--summary-out",
                str(summary_out),
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("Promoted Cadio", proc.stdout)
        self.assertTrue((out_dir / "latest.json").is_file())
        self.assertEqual(json.loads(summary_out.read_text(encoding="utf-8"))["tag"], "v0.1.0")

        # Re-running against non-empty output directory fails closed.
        again = subprocess.run(
            [
                sys.executable,
                str(SCRIPTS_DIR / "promote-release.py"),
                "--beta-dir",
                str(beta_dir),
                "--output-dir",
                str(out_dir),
                "--repo-root",
                str(self.repo),
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(again.returncode, 0)
        self.assertIn("Output directory must be empty", again.stderr)

    def test_contiguous_auto_patch_promotion_and_gap_rejection(self):
        # Cargo.toml is 0.1.0. Without tag v0.1.0, promoting 0.1.1-beta... must fail closed!
        beta_v1_dir, beta_v1_rel, _ = self._build_beta_fixture(
            "auto-patch-v1", beta_ver="0.1.1-beta.20261230.10"
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "skips missing tag v0.1.0"):
            promote_mod.promote(
                beta_dir=beta_v1_dir,
                output_dir=self.root / "out-gap-0",
                repo_root=self.repo,
                beta_release_json=beta_v1_rel,
            )

        # Once v0.1.0 exists, promoting 0.1.1-beta... succeeds cleanly (auto-patch SemVer).
        _git(self.repo, "tag", "-a", "v0.1.0", self.target_sha, "-m", "Stable v0.1.0")
        summary = promote_mod.promote(
            beta_dir=beta_v1_dir,
            output_dir=self.root / "out-auto-patch-1",
            repo_root=self.repo,
            version="0.1.1",
            beta_release_json=beta_v1_rel,
        )
        self.assertEqual(summary["version"], "0.1.1")
        self.assertEqual(summary["tag"], "v0.1.1")

        # Skipping v0.1.1 (attempting 0.1.2-beta... when only v0.1.0 exists) still fails closed.
        beta_v2_dir, beta_v2_rel, _ = self._build_beta_fixture(
            "auto-patch-v2", beta_ver="0.1.2-beta.20261230.11"
        )
        with self.assertRaisesRegex(promote_mod.PromotionError, "skips missing tag v0.1.1"):
            promote_mod.promote(
                beta_dir=beta_v2_dir,
                output_dir=self.root / "out-gap-1",
                repo_root=self.repo,
                beta_release_json=beta_v2_rel,
            )


if __name__ == "__main__":
    unittest.main()

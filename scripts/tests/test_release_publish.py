"""A disposable GitHub Release service. No network or credentials."""
import copy
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("publish_release", Path(__file__).resolve().parents[1]/"publish-release.py")
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)


class FakeGithub:
    repo = "thinksmart-systems/cadio"

    def __init__(self):
        self.releases = {}
        self.tags = {}
        self.uploads = []
        self.fail_upload = None

    def tag_commit(self, tag):
        return self.tags.get(tag)

    def info(self, tag):
        if tag not in self.releases:
            return None
        live = self.releases[tag]
        return {**live, "assets": [{"name": name} for name in live["assets"]]}

    def draft(self, tag, sha, channel, rolling=False):
        assert tag not in self.releases
        self.releases[tag] = dict(tagName=tag, targetCommitish=sha, isDraft=True,
                                  isPrerelease=channel == "beta", assets={}, body="Release notes")

    def download(self, tag, name, folder):
        (folder/name).write_bytes(self.releases[tag]["assets"][name])

    def upload(self, tag, path, replace=False):
        live = self.releases[tag]
        self.uploads.append((tag, path.name, live["isDraft"], replace))
        assert not (replace and tag != "beta" and not live["isDraft"]), "immutable assets cannot be overwritten"
        if replace:
            del live["assets"][path.name]  # gh --clobber deletes before uploading.
        assert path.name not in live["assets"]
        if self.fail_upload == (tag, path.name):
            self.fail_upload = None
            raise RuntimeError("upload interrupted")
        live["assets"][path.name] = path.read_bytes()

    def make_public(self, tag, channel):
        live = self.releases[tag]
        assert live["isDraft"]
        if tag == "beta":
            assert set(live["assets"]) == {"beta.json", "beta-v2.json", "install.sh", "install.ps1"}
        else:
            expected = {
                frozenset(release.names(tag[1:], channel)),
                frozenset(release.names(tag[1:], channel, include_proofs=True)),
            }
            assert frozenset(live["assets"]) in expected
        self.tags.setdefault(tag, live["targetCommitish"])
        live["isDraft"] = False

    def retarget(self, tag, sha):
        assert self.releases[tag]["isDraft"]
        self.releases[tag]["targetCommitish"] = sha

    def notes(self, tag, text):
        self.releases[tag]["body"] = text


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.server = FakeGithub()
        self.sha = "a"*40

    def candidate(
        self,
        version,
        stamp="original",
        with_proofs=False,
        checksum_proofs=False,
        channel_neutral=None,
    ):
        channel = "beta" if "-beta." in version else "stable"
        folder = self.root/(version+stamp)
        folder.mkdir()
        manifest = dict(schema_version=1, product="cadio", channel=channel, version=version, targets={})
        if channel == "beta" and channel_neutral is not None:
            manifest["channel_neutral"] = channel_neutral
        (folder/"install.sh").write_text("install "+version)
        (folder/"install.ps1").write_text("# install "+version)
        checks = {
            "install.sh": release.digest(folder/"install.sh"),
            "install.ps1": release.digest(folder/"install.ps1"),
        }
        for target,ext in release.TARGETS.items():
            name = f"cadio-{version}-{target}{ext}"
            (folder/name).write_bytes((target+version+(stamp if target=="aarch64-apple-darwin" else "")).encode())
            checks[name] = release.digest(folder/name)
            manifest["targets"][target] = {"url":f"https://github.com/{self.server.repo}/releases/download/v{version}/{name}", "sha256":checks[name]}
            if target == "aarch64-apple-darwin":
                manifest["targets"][target]["signed"] = True
                manifest["targets"][target]["notarized"] = True
        if with_proofs:
            (folder/release.SIGNING_PROOF).write_text(
                f"product=cadio\nversion={version}\ntarget=aarch64-apple-darwin\n"
                "signed=true\nnotarized=true\nnotary_status=Accepted\nteam_id=ABCDE12345\n"
            )
            (folder/release.NOTARY_JSON).write_text(json.dumps({"id": "sub-1", "status": "Accepted"}) + "\n")
            if checksum_proofs:
                for proof in release.AUDIT_PROOFS:
                    checks[proof] = release.digest(folder/proof)
        (folder/release.feed(channel)).write_text(json.dumps(manifest))
        (folder/"checksums.txt").write_text("".join(f"{digest}  {name}\n" for name,digest in checks.items()))
        return folder

    def publish(self, package, sha=None):
        channel = "beta" if (package/"beta.json").exists() else "stable"
        version = json.loads((package/release.feed(channel)).read_bytes())["version"]
        release.publish(self.server, package, version, channel, sha or self.sha)

    def test_first_stable_and_resigned_rerun_use_only_the_immutable_public_set(self):
        version = "1.0.0"
        self.server.tags["v"+version] = self.sha
        self.publish(self.candidate(version))
        original = copy.deepcopy(self.server.releases)
        self.server.uploads.clear()
        self.publish(self.candidate(version,"resigned"))
        self.assertEqual(self.server.releases, original)
        self.assertFalse(self.server.uploads)
        self.assertTrue(all(not r["isDraft"] for r in original.values()))

    def test_draft_interruption_never_exposes_partial_download_and_recovers_with_resigned_bytes(self):
        v = "1.0.0-beta.1"
        self.server.fail_upload = ("v"+v,"install.sh")
        with self.assertRaisesRegex(RuntimeError,"interrupted"):
            self.publish(self.candidate(v))
        self.assertTrue(self.server.info("v"+v)["isDraft"])
        self.assertIsNone(self.server.info("beta"))
        new = self.candidate(v,"resigned")
        self.publish(new)
        public = self.server.releases["v"+v]["assets"]
        self.assertEqual(public["beta.json"],(new/"beta.json").read_bytes())
        self.assertEqual(self.server.releases["beta"]["assets"]["beta.json"],public["beta.json"])

    def test_torn_beta_pointer_recovers_from_published_assets_even_when_retry_resigns(self):
        v1,v2 = "1.0.0-beta.3","1.0.0-beta.4"
        older = self.candidate(v1)
        self.publish(older)
        self.server.fail_upload = ("beta","beta.json")
        original = self.candidate(v2)
        with self.assertRaisesRegex(RuntimeError,"interrupted"):
            self.publish(original)
        current = self.server.releases["beta"]
        self.assertNotIn("beta.json",current["assets"])
        self.assertFalse(self.server.info("v"+v2)["isDraft"])
        self.server.uploads.clear()
        self.publish(older)
        self.assertFalse(self.server.uploads,"an older run cannot roll a torn pointer back")
        self.publish(self.candidate(v2,"resigned"))
        self.assertEqual(current["assets"]["beta.json"],(original/"beta.json").read_bytes())
        self.assertEqual(current["assets"]["beta-v2.json"],(original/"beta.json").read_bytes())
        self.assertEqual({c[0] for c in self.server.uploads},{"beta"})

    def test_corrupt_published_pair_or_mismatched_tag_are_never_overwritten(self):
        v = "1.0.0-beta.1"
        candidate = self.candidate(v)
        self.server.tags["v"+v] = "b"*40
        with self.assertRaisesRegex(ValueError,"tag"):
            self.publish(candidate)
        self.assertFalse(self.server.releases)
        self.server.tags.clear()
        self.publish(candidate)
        published = self.server.releases["v"+v]["assets"]
        published[next(n for n in published if n.endswith("-aarch64-apple-darwin.zip"))] = b"wrong"
        old = copy.deepcopy(self.server.releases)
        self.server.uploads.clear()
        with self.assertRaisesRegex(ValueError,"checksum conflict"):
            self.publish(self.candidate(v,"resigned"))
        self.assertEqual(self.server.releases,old)
        self.assertFalse(self.server.uploads)

    def test_historical_partial_public_release_repairs_only_missing_compatible_assets(self):
        v = "1.0.0"
        self.server.tags["v"+v] = self.sha
        package = self.candidate(v)
        self.publish(package)
        live = self.server.releases["v"+v]["assets"]
        archive = next(n for n in live if n.endswith("-aarch64-apple-darwin.zip"))
        del live[archive]
        self.server.uploads.clear()
        with self.assertRaisesRegex(ValueError,"checksum conflict"):
            self.publish(self.candidate(v,"resigned"))
        self.assertFalse(self.server.uploads)
        self.publish(package)
        self.assertEqual(self.server.uploads,[("v"+v,archive,False,False)])

    def test_invalid_url_or_missing_notarization_fail_before_creating_any_draft(self):
        package = self.candidate("1.0.0-beta.1")
        path = package/"beta.json"
        original = json.loads(path.read_bytes())
        for key,wrong in [("url","https://example.com/bundle.zip"),("notarized",False)]:
            data = copy.deepcopy(original)
            data["targets"]["aarch64-apple-darwin"][key] = wrong
            path.write_text(json.dumps(data))
            with self.assertRaises(ValueError):
                self.publish(package)
            self.assertFalse(self.server.releases)

    def test_semver_dated_beta_ordering_and_watermark_promotion(self):
        ordered = [
            release.version_key("0.1.0-beta.1", "beta"),
            release.version_key("0.1.0-beta.20261214.42", "beta"),
            release.version_key("0.1.0-beta.20261214.43", "beta"),
            release.version_key("0.1.0", "stable"),
            release.version_key("0.1.1-beta.20261214.44", "beta"),
        ]
        self.assertEqual(ordered, sorted(ordered))
        self.assertEqual(len(set(ordered)), len(ordered))
        v1 = "0.1.0-beta.20261214.42"
        v2 = "0.1.0-beta.20261214.43"
        first = self.candidate(v1, with_proofs=True, checksum_proofs=True)
        second = self.candidate(v2, with_proofs=True, checksum_proofs=False)
        self.publish(first)
        self.assertIn(release.SIGNING_PROOF, self.server.releases["v"+v1]["assets"])
        self.assertIn(release.NOTARY_JSON, self.server.releases["v"+v1]["assets"])
        self.assertEqual(
            set(self.server.releases["beta"]["assets"]),
            {"beta.json", "beta-v2.json", "install.sh", "install.ps1"},
        )
        self.publish(second)
        self.assertEqual(
            json.loads(self.server.releases["beta"]["assets"]["beta.json"])["version"],
            v2,
        )
        self.assertEqual(
            json.loads(self.server.releases["beta"]["assets"]["beta-v2.json"])["version"],
            v2,
        )
        self.server.uploads.clear()
        self.publish(first)
        self.assertFalse(self.server.uploads, "older dated beta must not overwrite newer rolling pointer")

    def test_invalid_or_incomplete_audit_proofs_fail_before_creating_draft(self):
        v = "0.1.0-beta.20261214.50"
        partial = self.candidate(v, stamp="partial", with_proofs=True)
        (partial / release.NOTARY_JSON).unlink()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.publish(partial)
        self.assertFalse(self.server.releases)

        bad_sign = self.candidate(v, stamp="badsign", with_proofs=True)
        (bad_sign / release.SIGNING_PROOF).write_text(
            f"product=cadio\nversion={v}\ntarget=aarch64-apple-darwin\n"
            "signed=false\nnotarized=false\nnotary_status=skipped\n"
        )
        with self.assertRaisesRegex(ValueError, "signing proof"):
            self.publish(bad_sign)
        self.assertFalse(self.server.releases)

        bad_notary = self.candidate(v, stamp="badnotary", with_proofs=True)
        (bad_notary / release.NOTARY_JSON).write_text(json.dumps({"status": "Invalid"}))
        with self.assertRaisesRegex(ValueError, "Accepted"):
            self.publish(bad_notary)
        self.assertFalse(self.server.releases)

    def test_windows_package_checksums_survive_the_release_merge(self):
        scripts = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(scripts))
        self.addCleanup(lambda: sys.path.remove(str(scripts)))
        spec = importlib.util.spec_from_file_location("pkg_windows", scripts / "package-windows.py")
        windows = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(windows)

        version = "0.1.0-beta.42"
        folder = self.candidate(version)
        archive = next(folder.glob("*-pc-windows-msvc.zip"))
        checks = folder / "checksums.txt"
        other = [
            line for line in checks.read_text().splitlines()
            if not line.endswith((archive.name, "install.ps1"))
        ]
        digest = windows.stage_installer_and_checksums(archive)
        self.assertEqual(digest, release.digest(archive))
        self.assertEqual((folder / "install.ps1").read_bytes(), (scripts / "install.ps1").read_bytes())
        checks.write_bytes(("\n".join(other) + "\n").encode() + checks.read_bytes())
        release.verify(folder, version, "beta", self.server.repo)
        checks.write_bytes(checks.read_bytes().replace(b"  install.ps1", b" *install.ps1"))
        with self.assertRaisesRegex(ValueError, "invalid release checksum list"):
            release.verify(folder, version, "beta", self.server.repo)

    def test_packaging_scripts_validate_beta_bases_and_proof_writer(self):
        scripts_dir = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(scripts_dir))
        self.addCleanup(lambda: sys.path.remove(str(scripts_dir)))
        for mod_name, filename in [
            ("pkg_macos", "package-macos.py"),
            ("pkg_linux", "package-linux.py"),
            ("pkg_windows", "package-windows.py"),
        ]:
            spec = importlib.util.spec_from_file_location(mod_name, scripts_dir / filename)
            mod = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(mod)
            mod.validate_version("0.1.0", "0.1.0", "stable")
            mod.validate_version("0.1.0-beta.42", "0.1.0", "beta")
            mod.validate_version("0.1.0-beta.20261214.42", "0.1.0", "beta")
            mod.validate_version("0.1.1-beta.20261214.44", "0.1.0", "beta")
            with self.assertRaises(ValueError):
                mod.validate_version("0.1.2-beta.20261214.44", "0.1.0", "beta")
            with self.assertRaises(ValueError):
                mod.validate_version("0.1.0-beta.20261214.42", "0.1.0", "stable")
            with self.assertRaises(ValueError):
                mod.validate_version("0.1.0", "0.1.0", "beta")
            if mod_name == "pkg_macos":
                proof_path = self.root / "proof.txt"
                mod.write_signing_proof(
                    proof_path,
                    version="0.1.0-beta.20261214.42",
                    target="aarch64-apple-darwin",
                    signed=True,
                    notarized=True,
                    notary_status="Accepted",
                    team_id="TEAM123456",
                    bundle_version="0.1.0",
                    cf_bundle_version="20261214.42",
                    commit="e1e932c",
                    target_sha="e1e932c" + "0" * 33,
                    notary_id="sub-42",
                    archive_sha256="a" * 64,
                )
                content = proof_path.read_text()
                self.assertIn("product=cadio\n", content)
                self.assertIn("signed=true\n", content)
                self.assertIn("notarized=true\n", content)
                self.assertIn("notary_status=Accepted\n", content)
                self.assertIn("team_id=TEAM123456\n", content)
                self.assertIn("bundle_version=0.1.0\n", content)
                self.assertIn("cf_bundle_version=20261214.42\n", content)
                self.assertIn("notary_id=sub-42\n", content)

                # Channel-neutral Info.plist omits CadioReleaseVersion and carries no -beta marker.
                neutral_plist = mod.build_info_plist(
                    "0.1.0-beta.20261214.42",
                    build_number="20261214.42",
                    commit="e1e932c",
                    channel_neutral=True,
                )
                self.assertEqual(neutral_plist["CFBundleShortVersionString"], "0.1.0")
                self.assertEqual(neutral_plist["CFBundleVersion"], "20261214.42")
                self.assertEqual(neutral_plist["CadioBuildCommit"], "e1e932c")
                self.assertNotIn("CadioReleaseVersion", neutral_plist)

                # Transition beta Info.plist preserves CadioReleaseVersion for pre-cutover updaters.
                transition_plist = mod.build_info_plist(
                    "0.1.0-beta.20261214.42",
                    build_number="20261214.42",
                    commit="e1e932c",
                    channel_neutral=False,
                )
                self.assertEqual(transition_plist["CFBundleShortVersionString"], "0.1.0")
                self.assertEqual(transition_plist["CadioReleaseVersion"], "0.1.0-beta.20261214.42")

                with self.assertRaises(ValueError):
                    mod.build_info_plist("0.1.0", build_number="0.1.0-beta.1")

                # Codesign order must sign Contents/Resources/bin/alan BEFORE Cadio.app.
                fake_app = self.root / "Cadio.app"
                cmds = mod.codesign_commands(
                    fake_app,
                    ["--options", "runtime", "--timestamp", "--sign", "Developer ID Application: Test"],
                )
                signed_targets = [cmd[-1] for cmd in cmds[:-1]]
                self.assertEqual(
                    signed_targets,
                    [
                        str(fake_app / "Contents/Resources/bin/alan"),
                        str(fake_app / "Contents/MacOS/cadio-installer"),
                        str(fake_app / "Contents/MacOS/cadio"),
                        str(fake_app),
                    ],
                )
                self.assertEqual(cmds[-1][:4], ["/usr/bin/codesign", "--verify", "--deep", "--strict"])
            else:
                neutral_meta = mod.build_release_metadata(
                    "0.1.0-beta.20261214.42",
                    "x86_64-unknown-linux-gnu" if mod_name == "pkg_linux" else "x86_64-pc-windows-msvc",
                    commit="e1e932c",
                    channel_neutral=True,
                )
                self.assertEqual(neutral_meta["version"], "0.1.0")
                self.assertEqual(neutral_meta["commit"], "e1e932c")
                transition_meta = mod.build_release_metadata(
                    "0.1.0-beta.20261214.42",
                    "x86_64-unknown-linux-gnu" if mod_name == "pkg_linux" else "x86_64-pc-windows-msvc",
                    commit="e1e932c",
                    channel_neutral=False,
                )
                self.assertEqual(transition_meta["version"], "0.1.0-beta.20261214.42")

    def test_stage_bundled_alan_supports_local_bin_and_verified_release_archive(self):
        scripts_dir = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(scripts_dir))
        self.addCleanup(lambda: sys.path.remove(str(scripts_dir)))
        import native_resources

        # 1. Fail closed when neither ALAN_BUNDLE_BIN nor ALAN_BUNDLE_VERSION is configured.
        with self.assertRaisesRegex(ValueError, "ALAN_BUNDLE_BIN"):
            native_resources.stage_bundled_alan(self.root / "res-empty", "aarch64-apple-darwin", env={})

        # 2. Local ALAN_BUNDLE_BIN override copies executable to Resources/bin/alan with 0755.
        local_bin = self.root / "alan-local"
        local_bin.write_bytes(b"#!/bin/sh\necho alan-test\n")
        local_bin.chmod(0o644)
        res_local = self.root / "res-local"
        staged = native_resources.stage_bundled_alan(
            res_local,
            "aarch64-apple-darwin",
            env={"ALAN_BUNDLE_BIN": str(local_bin)},
        )
        self.assertEqual(staged, res_local / "bin" / "alan")
        self.assertEqual(staged.read_bytes(), local_bin.read_bytes())
        if os.name != "nt":
            self.assertEqual(staged.stat().st_mode & 0o777, 0o755)

        # 3. Verified archive download (file:// mirror) + SHA-256 sidecar + optional pinned SHA-256.
        version = "0.1.12"
        target = "aarch64-apple-darwin"
        mirror = self.root / "releases"
        tag_dir = mirror / f"v{version}"
        tag_dir.mkdir(parents=True)
        archive_name = f"alan-host-{version}-{target}.tar.gz"
        archive_path = tag_dir / archive_name
        payload = b"#!/bin/sh\necho alan-host-0.1.12\n"
        with tarfile.open(archive_path, "w:gz") as tf:
            info = tarfile.TarInfo(name="./alan")
            info.size = len(payload)
            info.mode = 0o755
            tf.addfile(info, io.BytesIO(payload))
            manifest = b'{"product":"alan-host","version":"0.1.12","target":"aarch64-apple-darwin","binaries":["alan"]}\n'
            minfo = tarfile.TarInfo(name="./manifest.json")
            minfo.size = len(manifest)
            tf.addfile(minfo, io.BytesIO(manifest))
        good_sha = hashlib.sha256(archive_path.read_bytes()).hexdigest()
        sidecar_path = tag_dir / f"{archive_name}.sha256"
        sidecar_path.write_text(f"{good_sha}  {archive_name}\n", encoding="utf-8")

        res_dl = self.root / "res-download"
        staged_dl = native_resources.stage_bundled_alan(
            res_dl,
            target,
            env={"ALAN_BUNDLE_VERSION": version, "ALAN_BUNDLE_SHA256": good_sha},
            base_url=mirror.as_uri(),
        )
        self.assertEqual(staged_dl.read_bytes(), payload)
        if os.name != "nt":
            self.assertEqual(staged_dl.stat().st_mode & 0o777, 0o755)

        # 4. Fail closed on pinned SHA-256 disagreement and archive tampering.
        with self.assertRaisesRegex(ValueError, "disagrees with release sidecar"):
            native_resources.stage_bundled_alan(
                self.root / "res-pin-mismatch",
                target,
                env={"ALAN_BUNDLE_VERSION": version, "ALAN_BUNDLE_SHA256": "0" * 64},
                base_url=mirror.as_uri(),
            )
        archive_path.write_bytes(b"corrupted-tar-gz")
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            native_resources.stage_bundled_alan(
                self.root / "res-corrupt",
                target,
                env={"ALAN_BUNDLE_VERSION": version},
                base_url=mirror.as_uri(),
            )
        self.assertFalse((self.root / "res-corrupt/bin/alan").exists())

        # 5. Reject leading 'v' in ALAN_BUNDLE_VERSION and symlink members in archive.
        with self.assertRaisesRegex(ValueError, "without leading 'v'"):
            native_resources.stage_bundled_alan(
                self.root / "res-bad-ver",
                target,
                env={"ALAN_BUNDLE_VERSION": f"v{version}"},
                base_url=mirror.as_uri(),
            )
        with tarfile.open(archive_path, "w:gz") as tf:
            sym = tarfile.TarInfo(name="./alan")
            sym.type = tarfile.SYMTYPE
            sym.linkname = "/bin/sh"
            tf.addfile(sym)
        sym_sha = hashlib.sha256(archive_path.read_bytes()).hexdigest()
        sidecar_path.write_text(f"{sym_sha}  {archive_name}\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "not a regular file"):
            native_resources.stage_bundled_alan(
                self.root / "res-symlink",
                target,
                env={"ALAN_BUNDLE_VERSION": version},
                base_url=mirror.as_uri(),
            )

    def test_stable_release_drafter_draft_on_main_is_adopted_and_retargeted(self):
        v = "0.1.0"
        self.server.tags["v" + v] = self.sha
        self.server.releases["v" + v] = dict(
            tagName="v" + v,
            targetCommitish="main",
            isDraft=True,
            isPrerelease=False,
            assets={},
            body="## What's Changed\n- Drafted by Release Drafter",
        )
        self.publish(self.candidate(v, with_proofs=True))
        live = self.server.releases["v" + v]
        self.assertFalse(live["isDraft"])
        self.assertEqual(live["targetCommitish"], self.sha)
        self.assertEqual(live["body"], "## What's Changed\n- Drafted by Release Drafter")
        self.assertIn(release.SIGNING_PROOF, live["assets"])

        # A draft targeting a different commit SHA is still rejected.
        v2 = "0.2.0"
        self.server.tags["v" + v2] = self.sha
        self.server.releases["v" + v2] = dict(
            tagName="v" + v2,
            targetCommitish="b" * 40,
            isDraft=True,
            isPrerelease=False,
            assets={},
            body="Other draft",
        )
        with self.assertRaisesRegex(ValueError, "different revision"):
            self.publish(self.candidate(v2))
        self.assertTrue(self.server.releases["v" + v2]["isDraft"])

    def test_two_feed_beta_bridge_preserves_legacy_beta_json_and_fails_closed_without_transition(self):
        v_old = "0.1.0-beta.20261225.239"
        v_transition = "0.1.0-beta.20261226.240"
        v_neutral_1 = "0.1.0-beta.20261226.241"
        v_neutral_2 = "0.1.0-beta.20261226.242"

        # 1. Channel-neutral beta MUST fail closed when no rolling beta exists yet.
        with self.assertRaisesRegex(ValueError, "transition beta.json bridge"):
            self.publish(self.candidate(v_neutral_1, stamp="nobridge", channel_neutral=True))
        self.assertFalse(self.server.releases)

        # 2. Pre-PR legacy beta (omits channel_neutral) does NOT satisfy the bridge precondition.
        self.publish(self.candidate(v_old, stamp="prebridge", channel_neutral=None))
        with self.assertRaisesRegex(ValueError, "channel_neutral=false"):
            self.publish(self.candidate(v_neutral_1, stamp="prebridge-fail", channel_neutral=True))
        self.assertNotIn("v" + v_neutral_1, self.server.releases)

        # 3. Transition beta (channel_neutral=False) updates BOTH beta.json and beta-v2.json.
        transition = self.candidate(v_transition, with_proofs=True, channel_neutral=False)
        self.publish(transition)
        rolling = self.server.releases["beta"]["assets"]
        self.assertEqual(rolling["beta.json"], (transition / "beta.json").read_bytes())
        self.assertEqual(rolling["beta-v2.json"], (transition / "beta.json").read_bytes())
        preserved_bridge_bytes = rolling["beta.json"]

        # 4. Channel-neutral beta (channel_neutral=True) updates ONLY beta-v2.json (+ installers)
        #    while preserving rolling beta.json byte-for-byte for offline legacy clients.
        neutral1 = self.candidate(v_neutral_1, with_proofs=True, channel_neutral=True)
        self.server.uploads.clear()
        self.publish(neutral1)
        rolling = self.server.releases["beta"]["assets"]
        self.assertEqual(rolling["beta.json"], preserved_bridge_bytes)
        self.assertEqual(rolling["beta-v2.json"], (neutral1 / "beta.json").read_bytes())
        beta_uploads = [name for tag, name, _, _ in self.server.uploads if tag == "beta"]
        self.assertIn("beta-v2.json", beta_uploads)
        self.assertNotIn("beta.json", beta_uploads)

        # 5. Torn beta-v2.json upload does not touch beta.json and recovers cleanly on retry.
        neutral2 = self.candidate(v_neutral_2, with_proofs=True, channel_neutral=True)
        self.server.fail_upload = ("beta", "beta-v2.json")
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            self.publish(neutral2)
        self.assertEqual(self.server.releases["beta"]["assets"]["beta.json"], preserved_bridge_bytes)
        self.assertNotIn("beta-v2.json", self.server.releases["beta"]["assets"])
        # Older neutral1 cannot roll back watermark.
        self.server.uploads.clear()
        self.publish(neutral1)
        self.assertFalse(self.server.uploads)
        # Retry of neutral2 finishes uploading beta-v2.json without touching beta.json.
        self.publish(neutral2)
        self.assertEqual(self.server.releases["beta"]["assets"]["beta.json"], preserved_bridge_bytes)
        self.assertEqual(self.server.releases["beta"]["assets"]["beta-v2.json"], (neutral2 / "beta.json").read_bytes())

        # 6. If the immutable transition release referenced by beta.json disappears, channel-neutral publish fails closed.
        del self.server.releases["v" + v_transition]
        with self.assertRaisesRegex(ValueError, "missing or draft"):
            self.publish(self.candidate("0.1.0-beta.20261226.243", with_proofs=True, channel_neutral=True))

    def test_rolling_beta_tolerates_uploaded_eval_receipt_assets_across_publishes(self):
        v_transition = "0.1.0-beta.20261227.1"
        v_neutral_1 = "0.1.0-beta.20261227.2"
        v_neutral_2 = "0.1.0-beta.20261227.3"
        receipt_asset = f"eval-receipt-{'b' * 40}.json"
        receipt_bytes = b'{"kind":"cadio-eval-receipt","passed":true}\n'

        self.publish(self.candidate(v_transition, with_proofs=True, channel_neutral=False))
        # Simulate local daily eval uploading eval-receipt-<sha>.json to the rolling beta release.
        self.server.releases["beta"]["assets"][receipt_asset] = receipt_bytes

        # Publishing subsequent channel-neutral beta releases must succeed and preserve the receipt asset.
        neutral1 = self.candidate(v_neutral_1, with_proofs=True, channel_neutral=True)
        self.publish(neutral1)
        rolling = self.server.releases["beta"]["assets"]
        self.assertEqual(rolling[receipt_asset], receipt_bytes)
        self.assertEqual(rolling["beta-v2.json"], (neutral1 / "beta.json").read_bytes())

        neutral2 = self.candidate(v_neutral_2, with_proofs=True, channel_neutral=True)
        self.publish(neutral2)
        rolling = self.server.releases["beta"]["assets"]
        self.assertEqual(rolling[receipt_asset], receipt_bytes)
        self.assertEqual(rolling["beta-v2.json"], (neutral2 / "beta.json").read_bytes())


if __name__ == "__main__":
    unittest.main()

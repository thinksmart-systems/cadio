"""Offline tests for the NSH WebAssembly bundler and browser harness."""

from __future__ import annotations

import gzip
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock


ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / "scripts" / "build-web-nsh.py"
INDEX_HTML = ROOT / "website" / "public" / "app" / "index.html"
WORKFLOW = ROOT / ".github" / "workflows" / "release-web-app.yml"


def _uleb128(value: int) -> bytes:
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def _wasm_section(section_id: int, payload: bytes) -> bytes:
    return bytes([section_id]) + _uleb128(len(payload)) + payload


def build_minimal_nsh_wasm(
    func_exports: tuple[str, ...] = ("nsh_app_init", "nsh_start_rust", "nsh_alloc", "nsh_dealloc"),
    *,
    include_memory: bool = True,
) -> bytes:
    """Build a valid minimal WebAssembly v1 module exporting the requested NSH symbols."""
    # Type section (id=1): 1 func type `() -> ()`
    type_sec = _wasm_section(1, _uleb128(1) + b"\x60\x00\x00")
    # Function section (id=3): N functions, all type index 0
    func_count = len(func_exports)
    func_sec = _wasm_section(3, _uleb128(func_count) + bytes([0] * func_count)) if func_count else b""
    # Memory section (id=5): 1 memory with min=1 page
    mem_sec = _wasm_section(5, _uleb128(1) + b"\x00\x01") if include_memory else b""
    # Export section (id=7)
    exports_body = bytearray()
    export_count = func_count + (1 if include_memory else 0)
    exports_body.extend(_uleb128(export_count))
    if include_memory:
        name_bytes = b"memory"
        exports_body.extend(_uleb128(len(name_bytes)) + name_bytes + b"\x02\x00")
    for idx, name in enumerate(func_exports):
        name_bytes = name.encode("utf-8")
        exports_body.extend(_uleb128(len(name_bytes)) + name_bytes + b"\x00" + _uleb128(idx))
    export_sec = _wasm_section(7, bytes(exports_body)) if export_count else b""
    # Code section (id=10): each function body is 0 locals + `end` (0x0b)
    code_body = bytearray(_uleb128(func_count))
    for _ in range(func_count):
        code_body.extend(b"\x02\x00\x0b")
    code_sec = _wasm_section(10, bytes(code_body)) if func_count else b""
    return b"\x00asm\x01\x00\x00\x00" + type_sec + func_sec + mem_sec + export_sec + code_sec


class FakeGithubReleaseClient:
    """In-memory GitHub Releases REST API + multi-tag simulator for offline publish & rollback tests."""

    def __init__(
        self,
        *,
        live_releases: list[dict[str, object]] | None = None,
        tags: dict[str, str] | None = None,
        compare_result: str | None = "behind",
        fail_upload_on_call: int | None = None,
        corrupt_staged_size: str | None = None,
        fail_publish_tag: str | None = None,
        fail_publish_attempts: int = 0,
    ) -> None:
        self.releases: dict[int, dict[str, object]] = {}
        self.next_id = 100
        for rel in live_releases or []:
            rid = int(rel["id"])  # type: ignore[arg-type]
            self.releases[rid] = json.loads(json.dumps(rel))
            self.next_id = max(self.next_id, rid + 1)
        self.tags: dict[str, str] = dict(tags or {})
        self.compare_result = compare_result
        self.fail_upload_on_call = fail_upload_on_call
        self.upload_calls = 0
        self.corrupt_staged_size = corrupt_staged_size
        self.fail_publish_tag = fail_publish_tag
        self.fail_publish_attempts = fail_publish_attempts
        self.publish_attempts = 0
        self.calls: list[tuple[str, object]] = []
        self.uploaded_to_tags: list[tuple[str, list[str]]] = []
        self.last_notes: str = ""

    def get_release_by_tag(self, tag: str) -> dict[str, object] | None:
        self.calls.append(("get_release_by_tag", tag))
        for rel in self.releases.values():
            if rel.get("tag_name") == tag and rel.get("draft") is False:
                return json.loads(json.dumps(rel))
        return None

    def get_release_by_id(self, release_id: int) -> dict[str, object]:
        self.calls.append(("get_release_by_id", release_id))
        return json.loads(json.dumps(self.releases[release_id]))

    def tag_commit(self, tag: str) -> str | None:
        self.calls.append(("tag_commit", tag))
        return self.tags.get(tag)

    def compare_status(self, base_sha: str, head_sha: str) -> str | None:
        self.calls.append(("compare_status", (base_sha, head_sha)))
        return self.compare_result

    def sync_tag(self, tag: str, target_sha: str, *, exists: bool) -> None:
        self.calls.append(("sync_tag", (tag, target_sha, exists)))
        self.tags[tag] = target_sha

    def create_draft_release(
        self,
        *,
        tag_name: str,
        target_commitish: str,
        name: str,
        body: str,
    ) -> dict[str, object]:
        rid = self.next_id
        self.next_id += 1
        self.calls.append(("create_draft_release", (rid, tag_name, target_commitish)))
        self.last_notes = body
        rel: dict[str, object] = {
            "id": rid,
            "tag_name": tag_name,
            "target_commitish": target_commitish,
            "name": name,
            "body": body,
            "draft": True,
            "prerelease": True,
            "assets": [],
        }
        self.releases[rid] = rel
        return json.loads(json.dumps(rel))

    def upload_assets(self, tag: str, paths: list[Path]) -> None:
        self.upload_calls += 1
        self.calls.append(("upload_assets", (tag, [p.name for p in paths])))
        self.uploaded_to_tags.append((tag, [p.name for p in paths]))
        if self.fail_upload_on_call is not None and self.upload_calls == self.fail_upload_on_call:
            raise RuntimeError("simulated asset upload failure")
        target = next((r for r in self.releases.values() if r.get("tag_name") == tag), None)
        assert target is not None, f"draft tag {tag!r} not found"
        assert target["draft"] is True, "must never upload directly onto a live published release"
        assets = []
        for path in paths:
            size = path.stat().st_size
            if self.corrupt_staged_size == path.name:
                size = max(0, size - 1)
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            assets.append(
                {
                    "name": path.name,
                    "size": size,
                    "state": "uploaded",
                    "digest": f"sha256:{digest}",
                }
            )
        target["assets"] = assets

    def update_release(
        self,
        release_id: int,
        *,
        tag_name: str,
        draft: bool,
        prerelease: bool = True,
        target_commitish: str | None = None,
        name: str | None = None,
        body: str | None = None,
    ) -> dict[str, object]:
        self.calls.append(("update_release", (release_id, tag_name, draft, prerelease)))
        rel = self.releases[release_id]
        if draft is False and rel.get("draft") is True:
            # Inject publish failures only on the configured target tag and newly staged releases (id >= 100).
            if self.fail_publish_tag == tag_name and release_id >= 100:
                self.publish_attempts += 1
                if self.publish_attempts <= self.fail_publish_attempts:
                    raise RuntimeError(f"simulated publish failure #{self.publish_attempts}")
            # Enforce GitHub's uniqueness constraint on published tag_name.
            for other_id, other in self.releases.items():
                if other_id != release_id and other.get("draft") is False and other.get("tag_name") == tag_name:
                    raise RuntimeError(f"HTTP 422: published release for {tag_name} already exists")
        rel["tag_name"] = tag_name
        rel["draft"] = draft
        rel["prerelease"] = prerelease
        if target_commitish is not None:
            rel["target_commitish"] = target_commitish
        if name is not None:
            rel["name"] = name
        if body is not None:
            rel["body"] = body
            self.last_notes = body
        if draft is False and tag_name not in self.tags and target_commitish is not None:
            self.tags[tag_name] = target_commitish
        return json.loads(json.dumps(rel))

    def delete_release(self, release_id: int) -> None:
        self.calls.append(("delete_release", release_id))
        self.releases.pop(release_id, None)


def load_builder():
    spec = importlib.util.spec_from_file_location("build_web_nsh", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class WebNshBuildTests(unittest.TestCase):
    def test_adapt_wasm_bindgen_glue_adds_nsh_exports_idempotently(self) -> None:
        mod = load_builder()
        sample = (
            'import * as import1 from "nsh"\n'
            'import * as import2 from "nsh";\n'
            "function __wbg_get_imports() {\n"
            "  return {\n"
            '    "./cadio_app_bg.js": import0,\n'
            '    "nsh": import1,\n'
            '    "nsh": import2,\n'
            "  };\n"
            "}\n"
            "function __wbg_finalize_init(instance, module) { return instance; }\n"
        )
        adapted = mod.adapt_wasm_bindgen_glue(sample)
        self.assertNotIn('from "nsh"', adapted)
        self.assertNotIn('"nsh": import1', adapted)
        self.assertNotIn('"nsh": import2', adapted)
        self.assertIn('"./cadio_app_bg.js": import0,', adapted)
        self.assertIn("export function __nsh_imports()", adapted)
        self.assertIn("export function __nsh_finalize(instance, module)", adapted)
        # Re-adapting must not duplicate the NSH adapter trailer.
        self.assertEqual(mod.adapt_wasm_bindgen_glue(adapted), adapted)

    def test_adapt_wasm_bindgen_glue_refuses_incompatible_js(self) -> None:
        mod = load_builder()
        with self.assertRaises(RuntimeError):
            mod.adapt_wasm_bindgen_glue("export default function() {}")

    def test_browser_harness_wires_nsh_player_and_host_protocol(self) -> None:
        html = INDEX_HTML.read_text(encoding="utf-8")
        self.assertIn("./web-manifest.json", html)
        self.assertIn("bundle_tag", html)
        self.assertIn("./v/${bundleTag}/${filename}", html)
        self.assertIn('resolveAssetUrl("nsh.js", bundleTag)', html)
        self.assertIn('resolveAssetUrl("cadio_app.wasm", bundleTag)', html)
        self.assertIn('resolveAssetUrl("nsh-bindgen.js", bundleTag)', html)
        self.assertIn("await import(nshJsUrl)", html)
        self.assertIn("player.runRust()", html)
        self.assertIn("cadio.download", html)
        self.assertIn("cadio.request_open", html)
        self.assertIn("cadio.open_text", html)
        self.assertIn("cadio.open_example", html)
        self.assertIn("/#download", html)

    def test_builder_uses_cargo_crate_type_flag_for_cdylib(self) -> None:
        mod = load_builder()
        for profile in ("dev", "release", "wasm-release"):
            cmd = mod.cargo_build_cmd(profile)
            idx = cmd.index("--crate-type")
            self.assertEqual(cmd[idx + 1], "cdylib")
            self.assertNotIn("--", cmd)

    def test_cargo_profile_commands_and_artifact_dirs(self) -> None:
        mod = load_builder()
        dev_cmd = mod.cargo_build_cmd("dev")
        self.assertNotIn("--release", dev_cmd)
        self.assertNotIn("--profile", dev_cmd)
        self.assertEqual(mod.cargo_profile_dir("dev"), "debug")

        rel_cmd = mod.cargo_build_cmd("release")
        self.assertIn("--release", rel_cmd)
        self.assertNotIn("--profile", rel_cmd)
        self.assertEqual(mod.cargo_profile_dir("release"), "release")

        wrel_cmd = mod.cargo_build_cmd("wasm-release")
        self.assertNotIn("--release", wrel_cmd)
        p_idx = wrel_cmd.index("--profile")
        self.assertEqual(wrel_cmd[p_idx + 1], "wasm-release")
        self.assertEqual(mod.cargo_profile_dir("wasm-release"), "wasm-release")

        with self.assertRaises(ValueError):
            mod.cargo_build_cmd("unknown")
        with self.assertRaises(ValueError):
            mod.cargo_profile_dir("unknown")

    def test_wasm_opt_command_uses_oz_and_modern_wasm_features(self) -> None:
        mod = load_builder()
        cmd = mod.wasm_opt_cmd(Path("/usr/bin/wasm-opt"), Path("in.wasm"), Path("out.wasm"))
        self.assertEqual(cmd[0], "/usr/bin/wasm-opt")
        self.assertIn("-Oz", cmd)
        self.assertIn("--enable-bulk-memory", cmd)
        self.assertIn("--enable-nontrapping-float-to-int", cmd)
        self.assertIn("--enable-sign-ext", cmd)
        self.assertIn("--enable-mutable-globals", cmd)
        self.assertIn("--enable-multivalue", cmd)
        self.assertIn("--enable-reference-types", cmd)
        self.assertEqual(cmd[-3:], ["-o", "out.wasm", "in.wasm"])

    def test_measure_wasm_sizes_and_manifest_generation(self) -> None:
        mod = load_builder()
        payload = b"\x00asm\x01\x00\x00\x00" + (b"cadio-wasm-payload-" * 512)
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            wasm_path = out_dir / "cadio_app.wasm"
            wasm_path.write_bytes(payload)
            (out_dir / "nsh.js").write_text("export function createPlayer() {}\n", encoding="utf-8")
            (out_dir / "nsh-bindgen.js").write_text(
                "export function __nsh_imports() {}\n", encoding="utf-8"
            )

            brotli_bin = mod.find_brotli()
            metrics = mod.measure_wasm_sizes(
                wasm_path,
                brotli_bin=brotli_bin,
                brotli_quality=6,
                emit_compressed=True,
            )
            self.assertEqual(metrics["raw_bytes"], len(payload))
            self.assertTrue(metrics["fits_cloudflare_static_limit"])
            self.assertGreater(metrics["gzip_bytes"], 0)
            self.assertLess(metrics["gzip_bytes"], len(payload))
            gz_path = out_dir / "cadio_app.wasm.gz"
            self.assertTrue(gz_path.is_file())
            self.assertEqual(gzip.decompress(gz_path.read_bytes()), payload)
            if brotli_bin is not None:
                self.assertIsInstance(metrics["brotli_bytes"], int)
                self.assertLess(metrics["brotli_bytes"], len(payload))
                self.assertTrue((out_dir / "cadio_app.wasm.br").is_file())
            else:
                self.assertIsNone(metrics["brotli_bytes"])

            manifest_path = mod.write_web_manifest(
                out_dir,
                profile="wasm-release",
                wasm_bindgen_used=True,
                wasm_opt_used=False,
                wasm_metrics=metrics,
            )
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(manifest["schema_version"], 1)
            self.assertEqual(manifest["profile"], "wasm-release")
            self.assertTrue(manifest["wasm_bindgen"])
            self.assertFalse(manifest["wasm_opt"])
            self.assertEqual(manifest["wasm"]["raw_bytes"], len(payload))
            self.assertIn("nsh.js", manifest["assets"])
            self.assertIn("nsh-bindgen.js", manifest["assets"])

            report = mod.format_size_report(metrics, profile="wasm-release", wasm_opt_used=False)
            self.assertIn("profile=wasm-release", report)
            self.assertIn("gzip -9:", report)
            self.assertIn("PASS (<= 25 MiB)", report)

    def _stage_valid_bundle(self, mod, out_dir: Path, *, wasm_bytes: bytes | None = None, wasm_opt_used: bool = True) -> None:
        payload = wasm_bytes if wasm_bytes is not None else build_minimal_nsh_wasm()
        wasm_path = out_dir / "cadio_app.wasm"
        wasm_path.write_bytes(payload)
        (out_dir / "nsh.js").write_text(
            "export async function createPlayer(container, options = {}) { return { container, options }; }\n",
            encoding="utf-8",
        )
        (out_dir / "nsh-bindgen.js").write_text(
            "export function __nsh_imports() { return {}; }\n"
            "export function __nsh_finalize(instance, module) { return instance; }\n",
            encoding="utf-8",
        )
        metrics = mod.measure_wasm_sizes(wasm_path, brotli_bin=None)
        mod.write_web_manifest(
            out_dir,
            profile="wasm-release",
            wasm_bindgen_used=True,
            wasm_opt_used=wasm_opt_used,
            wasm_metrics=metrics,
        )
        mod.write_sha256sums(out_dir)

    def test_resolve_wasm_bindgen_version_from_cargo_lock(self) -> None:
        mod = load_builder()
        version = mod.resolve_wasm_bindgen_version()
        self.assertRegex(version, r"^\d+\.\d+\.\d+")

        with tempfile.TemporaryDirectory() as tmp:
            empty_lock = Path(tmp) / "empty.lock"
            empty_lock.write_text('version = 4\n\n[[package]]\nname = "serde"\nversion = "1.0.0"\n', encoding="utf-8")
            with self.assertRaises(RuntimeError):
                mod.resolve_wasm_bindgen_version(empty_lock)

            dup_lock = Path(tmp) / "dup.lock"
            dup_lock.write_text(
                'version = 4\n\n'
                '[[package]]\nname = "wasm-bindgen"\nversion = "0.2.100"\n\n'
                '[[package]]\nname = "wasm-bindgen"\nversion = "0.2.129"\n',
                encoding="utf-8",
            )
            with self.assertRaises(RuntimeError):
                mod.resolve_wasm_bindgen_version(dup_lock)

    def test_verify_bundle_and_checksums_pass_with_node_wasm_check(self) -> None:
        mod = load_builder()
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir, wasm_opt_used=True)

            manifest = mod.verify_bundle(
                out_dir,
                require_wasm_opt=True,
                check_node=True,
                check_checksums=True,
            )
            self.assertEqual(manifest["schema_version"], 1)
            self.assertTrue(manifest["wasm_opt"])

            notes = mod.render_release_notes(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha="a" * 40,
                run_url="https://github.com/thinksmart-systems/cadio/actions/runs/12345",
            )
            self.assertIn("aaaaaaa", notes)
            self.assertIn("https://usecad.io/app/", notes)
            self.assertIn("cadio_app.wasm", notes)
            self.assertIn("sha256sum -c SHA256SUMS.txt", notes)
            self.assertNotIn("/home/", notes)

    def test_verify_bundle_rejects_missing_assets_size_bare_imports_and_bad_exports(self) -> None:
        mod = load_builder()

        # Missing required asset
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir)
            (out_dir / "nsh.js").unlink()
            with self.assertRaisesRegex(ValueError, "missing required web bundle asset: nsh.js"):
                mod.verify_bundle(out_dir, check_node=False)

        # wasm_opt required but false
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir, wasm_opt_used=False)
            with self.assertRaisesRegex(ValueError, "wasm_opt=true"):
                mod.verify_bundle(out_dir, require_wasm_opt=True, check_node=False)

        # Exceeds Cloudflare 25 MiB cap
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir)
            with mock.patch.object(mod, "CLOUDFLARE_STATIC_LIMIT_BYTES", 32):
                with self.assertRaisesRegex(ValueError, "exceeds Cloudflare 25 MiB limit"):
                    mod.verify_bundle(out_dir, check_node=False)

        # Bare "nsh" ES import left in nsh-bindgen.js
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir)
            glue = out_dir / "nsh-bindgen.js"
            glue.write_text(
                'import * as import1 from "nsh";\n'
                "export function __nsh_imports() { return {}; }\n"
                "export function __nsh_finalize(instance, module) { return instance; }\n",
                encoding="utf-8",
            )
            metrics = mod.measure_wasm_sizes(out_dir / "cadio_app.wasm", brotli_bin=None)
            mod.write_web_manifest(
                out_dir,
                profile="wasm-release",
                wasm_bindgen_used=True,
                wasm_opt_used=True,
                wasm_metrics=metrics,
            )
            with self.assertRaisesRegex(ValueError, 'bare "nsh" ES module import'):
                mod.verify_bundle(out_dir, check_node=False)

        # Missing required NSH Wasm export caught by Node.js WebAssembly.Module check
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            incomplete_wasm = build_minimal_nsh_wasm(
                func_exports=("nsh_app_init", "nsh_start_rust", "nsh_alloc")
            )
            self._stage_valid_bundle(mod, out_dir, wasm_bytes=incomplete_wasm)
            with self.assertRaisesRegex(ValueError, "nsh_dealloc:function"):
                mod.verify_bundle(out_dir, check_node=True)

        # Tampered SHA256SUMS.txt
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir)
            (out_dir / "SHA256SUMS.txt").write_text(
                ("0" * 64) + "  cadio_app.wasm\n", encoding="utf-8"
            )
            with self.assertRaisesRegex(ValueError, "asset set"):
                mod.verify_bundle(out_dir, check_node=False, check_checksums=True)

    def test_publish_web_release_draft_staged_cutover_rollback_and_regression_guard(self) -> None:
        mod = load_builder()
        sha_old = "1" * 40
        sha_new = "2" * 40
        old_imm_tag = "web-app-111111111111-aaaaaaaa"

        def make_live_release(rid: int, tag_name: str, sha: str) -> dict[str, object]:
            return {
                "id": rid,
                "tag_name": tag_name,
                "target_commitish": sha,
                "name": mod.ROLLING_RELEASE_TITLE,
                "body": "old notes",
                "draft": False,
                "prerelease": True,
                "assets": [
                    {"name": n, "size": 10, "state": "uploaded"} for n in mod.PUBLISH_UPLOAD_ORDER
                ],
            }

        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir, wasm_opt_used=True)
            expected_imm_tag = mod.compute_immutable_bundle_tag(out_dir, target_sha=sha_new)
            self.assertRegex(expected_imm_tag, r"^web-app-222222222222-[0-9a-f]{8}$")

            # Verify malformed bundle_tag is rejected by verify_bundle.
            bad_dir = Path(tmp) / "bad_tag"
            mod.prepare_versioned_bundle(out_dir, bad_dir, bundle_tag="not-valid-tag", target_sha=sha_new)
            with self.assertRaisesRegex(ValueError, "invalid web-manifest.json bundle_tag"):
                mod.verify_bundle(bad_dir, check_node=False)

            # 1. First-time publish creates immutable versioned release first, then rolling `web-app`.
            gh_first = FakeGithubReleaseClient()
            published_tag = mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                run_url="https://github.com/thinksmart-systems/cadio/actions/runs/1",
                client=gh_first,
                retry_delay_seconds=0.0,
            )
            self.assertEqual(published_tag, expected_imm_tag)
            live_imm = gh_first.get_release_by_tag(expected_imm_tag)
            live_rolling = gh_first.get_release_by_tag("web-app")
            self.assertIsNotNone(live_imm)
            self.assertIsNotNone(live_rolling)
            assert live_imm is not None and live_rolling is not None
            self.assertFalse(live_imm["draft"])
            self.assertTrue(live_imm["prerelease"])
            self.assertFalse(live_rolling["draft"])
            self.assertTrue(live_rolling["prerelease"])
            self.assertEqual(gh_first.tags[expected_imm_tag], sha_new)
            self.assertEqual(gh_first.tags["web-app"], sha_new)
            self.assertIn(expected_imm_tag, gh_first.last_notes)
            # Both uploads targeted private staging drafts (never live tags).
            self.assertEqual(len(gh_first.uploaded_to_tags), 2)
            self.assertTrue(gh_first.uploaded_to_tags[0][0].startswith(f"{expected_imm_tag}-stage-"))
            self.assertTrue(gh_first.uploaded_to_tags[1][0].startswith("web-app-stage-"))

            # 2. Live update publishes new immutable release, preserves old immutable release untouched,
            #    atomically swaps rolling `web-app`, and retires only the prior rolling release record.
            gh_update = FakeGithubReleaseClient(
                live_releases=[
                    make_live_release(1, "web-app", sha_old),
                    make_live_release(2, old_imm_tag, sha_old),
                ],
                tags={"web-app": sha_old, old_imm_tag: sha_old},
                compare_result="behind",
            )
            mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                client=gh_update,
                retry_delay_seconds=0.0,
            )
            self.assertIsNotNone(gh_update.get_release_by_tag(old_imm_tag))  # old immutable preserved!
            self.assertIsNotNone(gh_update.get_release_by_tag(expected_imm_tag))  # new immutable live!
            live_after = gh_update.get_release_by_tag("web-app")
            assert live_after is not None
            self.assertNotEqual(live_after["id"], 1)
            self.assertEqual(gh_update.tags["web-app"], sha_new)
            self.assertNotIn(1, gh_update.releases)  # prior rolling release retired after verification
            self.assertIn(2, gh_update.releases)  # prior immutable release kept alive for cached browsers

            # 3. Idempotent rerun of the same commit reuses the existing verified immutable release.
            upload_count_before = gh_update.upload_calls
            mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                client=gh_update,
                retry_delay_seconds=0.0,
            )
            # Only 1 upload batch (for rolling pointer cutover), NOT re-uploading immutable release.
            self.assertEqual(gh_update.upload_calls - upload_count_before, 1)

            # 4. Upload failure in Phase 1 cleans up staging draft and leaves live `web-app` untouched.
            gh_upload_fail = FakeGithubReleaseClient(
                live_releases=[make_live_release(1, "web-app", sha_old)],
                tags={"web-app": sha_old},
                compare_result="behind",
                fail_upload_on_call=1,
            )
            with self.assertRaisesRegex(RuntimeError, "simulated asset upload failure"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_new,
                    client=gh_upload_fail,
                    retry_delay_seconds=0.0,
                )
            live_untouched = gh_upload_fail.get_release_by_tag("web-app")
            assert live_untouched is not None
            self.assertEqual(live_untouched["id"], 1)
            self.assertEqual(gh_upload_fail.tags["web-app"], sha_old)
            self.assertEqual(list(gh_upload_fail.releases.keys()), [1])

            # 5. Staged asset size mismatch aborts before touching live `web-app` and cleans up draft.
            gh_size_fail = FakeGithubReleaseClient(
                live_releases=[make_live_release(1, "web-app", sha_old)],
                tags={"web-app": sha_old},
                compare_result="behind",
                corrupt_staged_size="cadio_app.wasm",
            )
            with self.assertRaisesRegex(RuntimeError, "size mismatch"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_new,
                    client=gh_size_fail,
                    retry_delay_seconds=0.0,
                )
            self.assertEqual(list(gh_size_fail.releases.keys()), [1])
            self.assertEqual(gh_size_fail.tags["web-app"], sha_old)

            # 6. Rolling cutover failure automatically rolls back tag + restores previous live `web-app`.
            gh_cutover_fail = FakeGithubReleaseClient(
                live_releases=[make_live_release(1, "web-app", sha_old)],
                tags={"web-app": sha_old},
                compare_result="behind",
                fail_publish_tag="web-app",
                fail_publish_attempts=10,
            )
            with self.assertRaisesRegex(RuntimeError, "simulated publish failure"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_new,
                    client=gh_cutover_fail,
                    retry_delay_seconds=0.0,
                )
            restored = gh_cutover_fail.get_release_by_tag("web-app")
            assert restored is not None
            self.assertEqual(restored["id"], 1)
            self.assertFalse(restored["draft"])
            self.assertTrue(restored["prerelease"])
            self.assertEqual(gh_cutover_fail.tags["web-app"], sha_old)
            # Immutable release published in Phase 1 remains intact while rolling pointer rolled back cleanly.
            self.assertIsNotNone(gh_cutover_fail.get_release_by_tag(expected_imm_tag))

            # 7. Transient rolling cutover error retries and succeeds without losing live release.
            gh_retry_ok = FakeGithubReleaseClient(
                live_releases=[make_live_release(1, "web-app", sha_old)],
                tags={"web-app": sha_old},
                compare_result="behind",
                fail_publish_tag="web-app",
                fail_publish_attempts=2,
            )
            mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                client=gh_retry_ok,
                retry_delay_seconds=0.0,
            )
            self.assertEqual(gh_retry_ok.publish_attempts, 3)
            self.assertEqual(gh_retry_ok.tags["web-app"], sha_new)
            self.assertNotIn(1, gh_retry_ok.releases)

            # 8. Regression guard blocks publishing an older ancestor commit over a newer release.
            gh_regress = FakeGithubReleaseClient(
                live_releases=[make_live_release(1, "web-app", sha_new)],
                tags={"web-app": sha_new},
                compare_result="ahead",
            )
            with self.assertRaisesRegex(RuntimeError, "refusing to regress"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_old,
                    client=gh_regress,
                    retry_delay_seconds=0.0,
                )
            self.assertEqual(gh_regress.uploaded_to_tags, [])

            # 9. Missing checksums abort before touching GitHub.
            (out_dir / "SHA256SUMS.txt").unlink()
            gh_untouched = FakeGithubReleaseClient()
            with self.assertRaisesRegex(ValueError, "missing SHA256SUMS.txt"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_new,
                    client=gh_untouched,
                    retry_delay_seconds=0.0,
                )
            self.assertEqual(gh_untouched.calls, [])

    def test_release_web_app_workflow_yaml_and_contract(self) -> None:
        raw = WORKFLOW.read_text(encoding="utf-8")
        self.assertNotIn("/home/", raw)
        for required_snippet in (
            "Cargo.toml",
            "Cargo.lock",
            "crates/**",
            "scripts/build-web-nsh.py",
            ".github/workflows/release-web-app.yml",
            "release-web-app-${{ github.ref }}",
            "release-web-app-publish-${{ github.ref }}",
            "CARGO_TARGET_DIR: ${{ github.workspace }}/target",
            "--print-wasm-bindgen-version",
            "--profile wasm-release",
            "--require-tools",
            "--verify-only",
            "--require-wasm-opt",
            "--write-checksums",
            "--publish-release",
            "sha256sum -c",
            "needs.build.outputs.should_publish == 'true'",
        ):
            self.assertIn(required_snippet, raw)

        try:
            import yaml
        except ModuleNotFoundError:
            return

        doc = yaml.safe_load(raw)
        # PyYAML parses bare `on:` as boolean True in YAML 1.1.
        triggers = doc.get("on", doc.get(True))
        self.assertIsInstance(triggers, dict)
        self.assertEqual(triggers["push"]["branches"], ["main"])
        push_paths = triggers["push"]["paths"]
        for required_path in (
            "Cargo.toml",
            "Cargo.lock",
            "crates/**",
            "scripts/build-web-nsh.py",
            ".github/workflows/release-web-app.yml",
        ):
            self.assertIn(required_path, push_paths)

        dry_run_input = triggers["workflow_dispatch"]["inputs"]["dry_run"]
        self.assertEqual(dry_run_input["type"], "boolean")
        self.assertIs(dry_run_input["default"], True)

        self.assertEqual(doc["permissions"], {"contents": "read"})
        self.assertEqual(doc["env"]["CARGO_TARGET_DIR"], "${{ github.workspace }}/target")

        build_job = doc["jobs"]["build"]
        self.assertEqual(build_job["runs-on"], "ubuntu-latest")
        self.assertEqual(build_job["permissions"], {"contents": "read"})
        self.assertEqual(build_job["concurrency"]["group"], "release-web-app-${{ github.ref }}")
        self.assertIs(build_job["concurrency"]["cancel-in-progress"], True)

        publish_job = doc["jobs"]["publish"]
        self.assertEqual(publish_job["runs-on"], "ubuntu-latest")
        self.assertEqual(publish_job["needs"], ["build"])
        self.assertEqual(publish_job["if"], "needs.build.outputs.should_publish == 'true'")
        self.assertEqual(publish_job["permissions"], {"contents": "write"})
        self.assertEqual(
            publish_job["concurrency"]["group"],
            "release-web-app-publish-${{ github.ref }}",
        )
        # Publishing must never be cancelled mid-cutover.
        self.assertIs(publish_job["concurrency"]["cancel-in-progress"], False)


if __name__ == "__main__":
    unittest.main()

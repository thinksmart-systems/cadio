"""Offline tests for the NSH WebAssembly bundler and browser harness."""

from __future__ import annotations

import gzip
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
    """In-memory simulation of GitHub Releases and git tag refs for offline publish tests."""

    def __init__(
        self,
        *,
        release: dict[str, object] | None = None,
        tag_sha: str | None = None,
        compare_result: str | None = "behind",
    ) -> None:
        self.release = release
        self.tag_sha = tag_sha
        self.compare_result = compare_result
        self.calls: list[tuple[str, object]] = []
        self.uploaded_order: list[str] = []
        self.last_notes: str = ""

    def view_release(self, tag: str) -> dict[str, object] | None:
        self.calls.append(("view_release", tag))
        return self.release

    def tag_commit(self, tag: str) -> str | None:
        self.calls.append(("tag_commit", tag))
        return self.tag_sha

    def compare_status(self, base_sha: str, head_sha: str) -> str | None:
        self.calls.append(("compare_status", (base_sha, head_sha)))
        return self.compare_result

    def sync_tag(self, tag: str, target_sha: str, *, exists: bool) -> None:
        self.calls.append(("sync_tag", (tag, target_sha, exists)))
        self.tag_sha = target_sha

    def create_draft(self, tag: str, target_sha: str, title: str, notes_path: Path) -> None:
        self.calls.append(("create_draft", (tag, target_sha, title)))
        self.last_notes = notes_path.read_text(encoding="utf-8")
        self.release = {
            "tagName": tag,
            "isDraft": True,
            "isPrerelease": True,
            "targetCommitish": target_sha,
            "assets": [],
        }

    def upload_asset(self, tag: str, path: Path) -> None:
        self.calls.append(("upload_asset", (tag, path.name)))
        self.uploaded_order.append(path.name)
        assert self.release is not None
        assets = [a for a in self.release["assets"] if a["name"] != path.name]  # type: ignore[index]
        assets.append({"name": path.name})
        self.release["assets"] = assets

    def edit_release(
        self,
        tag: str,
        *,
        target_sha: str,
        title: str,
        notes_path: Path,
        publish: bool,
    ) -> None:
        self.calls.append(("edit_release", (tag, target_sha, title, publish)))
        self.last_notes = notes_path.read_text(encoding="utf-8")
        assert self.release is not None
        self.release["targetCommitish"] = target_sha
        self.release["isPrerelease"] = True
        if publish:
            self.release["isDraft"] = False
            self.tag_sha = target_sha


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
        self.assertIn('import("./nsh.js")', html)
        self.assertIn("./cadio_app.wasm", html)
        self.assertIn("./nsh-bindgen.js", html)
        self.assertIn("./web-manifest.json", html)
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

    def test_publish_web_release_first_time_draft_update_recovery_and_regression_guard(self) -> None:
        mod = load_builder()
        sha_old = "1" * 40
        sha_new = "2" * 40

        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp)
            self._stage_valid_bundle(mod, out_dir, wasm_opt_used=True)

            # 1. First-time publish creates a draft, uploads all 5 assets in order, then publishes.
            gh_first = FakeGithubReleaseClient(release=None, tag_sha=None)
            mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                run_url="https://github.com/thinksmart-systems/cadio/actions/runs/1",
                client=gh_first,
            )
            self.assertEqual(gh_first.uploaded_order, list(mod.PUBLISH_UPLOAD_ORDER))
            self.assertFalse(gh_first.release["isDraft"])  # type: ignore[index]
            self.assertTrue(gh_first.release["isPrerelease"])  # type: ignore[index]
            self.assertEqual(gh_first.tag_sha, sha_new)
            call_names = [name for name, _ in gh_first.calls]
            self.assertLess(call_names.index("create_draft"), call_names.index("upload_asset"))
            self.assertLess(
                len(call_names) - 1 - call_names[::-1].index("upload_asset"),
                call_names.index("edit_release"),
            )

            # 2. Updating existing published rolling release uploads assets, moves tag, and edits notes.
            existing = {
                "tagName": "web-app",
                "isDraft": False,
                "isPrerelease": True,
                "targetCommitish": sha_old,
                "assets": [{"name": n} for n in mod.PUBLISH_UPLOAD_ORDER],
            }
            gh_update = FakeGithubReleaseClient(
                release=existing,
                tag_sha=sha_old,
                compare_result="behind",
            )
            mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                client=gh_update,
            )
            self.assertEqual(gh_update.uploaded_order, list(mod.PUBLISH_UPLOAD_ORDER))
            self.assertEqual(gh_update.tag_sha, sha_new)
            self.assertIn(("sync_tag", ("web-app", sha_new, True)), gh_update.calls)
            self.assertIn(
                ("edit_release", ("web-app", sha_new, mod.ROLLING_RELEASE_TITLE, False)),
                gh_update.calls,
            )

            # 3. Interrupted draft recovery retargets draft, uploads assets, and publishes.
            draft = {
                "tagName": "web-app",
                "isDraft": True,
                "isPrerelease": True,
                "targetCommitish": sha_old,
                "assets": [{"name": "cadio_app.wasm"}],
            }
            gh_draft = FakeGithubReleaseClient(release=draft, tag_sha=None)
            mod.publish_web_release(
                out_dir,
                repo="thinksmart-systems/cadio",
                target_sha=sha_new,
                client=gh_draft,
            )
            self.assertFalse(gh_draft.release["isDraft"])  # type: ignore[index]
            self.assertEqual(gh_draft.tag_sha, sha_new)

            # 4. Regression guard blocks publishing an older ancestor commit over a newer release.
            gh_regress = FakeGithubReleaseClient(
                release=dict(existing),
                tag_sha=sha_new,
                compare_result="ahead",
            )
            with self.assertRaisesRegex(RuntimeError, "refusing to regress"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_old,
                    client=gh_regress,
                )
            self.assertEqual(gh_regress.uploaded_order, [])

            # 5. Tampered checksums abort before touching GitHub.
            (out_dir / "SHA256SUMS.txt").unlink()
            gh_untouched = FakeGithubReleaseClient(release=None, tag_sha=None)
            with self.assertRaisesRegex(ValueError, "missing SHA256SUMS.txt"):
                mod.publish_web_release(
                    out_dir,
                    repo="thinksmart-systems/cadio",
                    target_sha=sha_new,
                    client=gh_untouched,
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
            "CARGO_TARGET_DIR: ${{ github.workspace }}/target",
            "--print-wasm-bindgen-version",
            "--profile wasm-release",
            "--require-tools",
            "--verify-only",
            "--require-wasm-opt",
            "--write-checksums",
            "--publish-release",
            "sha256sum -c",
            "steps.meta.outputs.should_publish == 'true'",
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

        self.assertEqual(doc["permissions"], {"contents": "write"})
        self.assertEqual(doc["concurrency"]["group"], "release-web-app-${{ github.ref }}")
        self.assertIs(doc["concurrency"]["cancel-in-progress"], True)
        self.assertEqual(doc["env"]["CARGO_TARGET_DIR"], "${{ github.workspace }}/target")

        job = doc["jobs"]["build"]
        self.assertEqual(job["runs-on"], "ubuntu-latest")
        publish_steps = [s for s in job["steps"] if "--publish-release" in str(s.get("run", ""))]
        self.assertEqual(len(publish_steps), 1)
        self.assertEqual(publish_steps[0]["if"], "steps.meta.outputs.should_publish == 'true'")


if __name__ == "__main__":
    unittest.main()

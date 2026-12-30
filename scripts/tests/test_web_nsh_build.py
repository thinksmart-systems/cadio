"""Offline tests for the NSH WebAssembly bundler and browser harness."""

from __future__ import annotations

import gzip
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / "scripts" / "build-web-nsh.py"
INDEX_HTML = ROOT / "website" / "public" / "app" / "index.html"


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


if __name__ == "__main__":
    unittest.main()

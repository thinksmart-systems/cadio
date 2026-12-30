"""Offline tests for the NSH WebAssembly bundler and browser harness."""

from __future__ import annotations

import importlib.util
from pathlib import Path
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
        self.assertIn("player.runRust()", html)
        self.assertIn("cadio.download", html)
        self.assertIn("cadio.request_open", html)
        self.assertIn("cadio.open_text", html)
        self.assertIn("cadio.open_example", html)

    def test_builder_uses_cargo_crate_type_flag_for_cdylib(self) -> None:
        src = SCRIPT.read_text(encoding="utf-8")
        self.assertIn('"--crate-type",\n        "cdylib"', src)
        self.assertNotIn('"--", "--crate-type", "cdylib"', src)


if __name__ == "__main__":
    unittest.main()

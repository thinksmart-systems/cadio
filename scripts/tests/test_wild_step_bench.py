"""Unit tests for scripts/wild_step_bench.py corpus & manifest selection."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import unittest


REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "scripts" / "wild_step_bench.py"


def load_module():
    spec = importlib.util.spec_from_file_location("wild_step_bench", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class WildStepBenchCorpusTests(unittest.TestCase):
    def setUp(self) -> None:
        self.mod = load_module()

    def test_default_resolves_to_wild_step_50_manifest(self) -> None:
        path = self.mod.resolve_manifest(None, None)
        self.assertEqual(path, REPO_ROOT / "fixtures" / "exchange" / "wild-step" / "manifest.json")
        self.assertTrue(path.is_file())

    def test_named_open_hardware_corpus_resolves_manifest(self) -> None:
        path = self.mod.resolve_manifest("open-hardware-step", None)
        expected = (
            REPO_ROOT
            / "fixtures"
            / "exchange"
            / "open-hardware-step"
            / "manifest.json"
        )
        self.assertEqual(path, expected)
        self.assertTrue(path.is_file())

    def test_corpus_directory_and_manifest_path_both_resolve(self) -> None:
        corpus_dir = REPO_ROOT / "fixtures" / "exchange" / "open-hardware-step"
        expected = corpus_dir / "manifest.json"
        self.assertEqual(self.mod.resolve_manifest(str(corpus_dir), None), expected)
        self.assertEqual(self.mod.resolve_manifest(None, str(expected)), expected)

    def test_unknown_corpus_raises_clear_error(self) -> None:
        with self.assertRaises(FileNotFoundError):
            self.mod.resolve_manifest("nonexistent-step-corpus", None)

    def test_markdown_title_reflects_suite_name(self) -> None:
        base_summary = {
            "suite": "wild-step-50",
            "total_cases": 50,
            "raw_import_ok": 0,
            "raw_validate_ok": 0,
            "stage1_ok": 0,
            "stage2_ok": 0,
            "stage2_bore_ok": 0,
            "stage2_fillet_ok": 0,
            "stage2_shell_ok": 0,
            "stage3_ok": 0,
            "stage4_export_ok": 0,
            "stage4_ok": 0,
            "all4_ok": 0,
            "occt_enabled": False,
            "top_failure_clusters": [],
            "edit_refusal_breakdown": [],
            "categories": {},
            "cases": [],
        }
        md_wild = self.mod.render_markdown(base_summary)
        self.assertIn("# Wild STEP 50-Case 4-Stage Benchmark Scorecard", md_wild)

        openhw_summary = dict(base_summary, suite="open-hardware-step-24", total_cases=24)
        md_openhw = self.mod.render_markdown(openhw_summary)
        self.assertIn("open-hardware-step-24", md_openhw)
        self.assertIn("(24 Cases)", md_openhw)


if __name__ == "__main__":
    unittest.main()

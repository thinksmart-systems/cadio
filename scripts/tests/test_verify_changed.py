#!/usr/bin/env python3
"""Unit tests for scripts/verify-changed.py affected-crate classification."""

import importlib.util
import os
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRIPT_PATH = os.path.join(ROOT, "scripts", "verify-changed.py")

spec = importlib.util.spec_from_file_location("verify_changed", SCRIPT_PATH)
vc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vc)

MEMBERS = [
    "cadio-app",
    "cadio-design",
    "cadio-exchange",
    "cadio-kernel",
    "cadio-model",
    "cadio-viewer",
]
CRATE_DIRS = {name: f"crates/{name}" for name in MEMBERS}
RDEPS = {
    "cadio-model": {"cadio-kernel", "cadio-exchange", "cadio-design", "cadio-app"},
    "cadio-kernel": {"cadio-exchange", "cadio-design", "cadio-app"},
    "cadio-exchange": {"cadio-design", "cadio-app"},
    "cadio-viewer": {"cadio-app"},
    "cadio-design": {"cadio-app"},
    "cadio-app": set(),
}


class VerifyChangedTests(unittest.TestCase):
    def test_bundled_example_triggers_consuming_crates(self):
        full, affected, _ = vc.compute_affected(
            ["examples/gallery/motor_plate.cadio"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-design"])

    def test_showcase_example_triggers_consuming_crates(self):
        full, affected, _ = vc.compute_affected(
            ["examples/showcase/radial_5_aircraft_engine.rs"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-design"])

    def test_embedded_doc_and_skill_inputs_trigger_consumers(self):
        full, affected, _ = vc.compute_affected(
            ["docs/evidence/historical-shell-tests.md"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app"])

        full, affected, _ = vc.compute_affected(
            ["docs/exchange/step-subset.md"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-design", "cadio-exchange"])

        full, affected, _ = vc.compute_affected(
            ["skills/cadio/SKILL.md"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app"])

    def test_fuzz_corpus_triggers_replaying_crate_and_rdeps(self):
        full, affected, _ = vc.compute_affected(
            ["fuzz/corpus/step_parser/08_unfinished_row.stp"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-design", "cadio-exchange"])

        full, affected, _ = vc.compute_affected(
            ["fuzz/corpus/dsl_eval/seed.rs"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-design"])

    def test_crate_reverse_dependency_closure(self):
        full, affected, _ = vc.compute_affected(
            ["crates/cadio-viewer/src/lib.rs"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-viewer"])

        full, affected, _ = vc.compute_affected(
            ["crates/cadio-exchange/src/lib.rs"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, ["cadio-app", "cadio-design", "cadio-exchange"])

    def test_global_paths_and_unresolved_base_fail_closed(self):
        for path in (
            "Cargo.toml",
            "Cargo.lock",
            "clippy.toml",
            "justfile",
            ".cargo/config.toml",
            ".config/nextest.toml",
            "scripts/verify-changed.py",
            "fixtures/exchange/assembly-two-plates.step",
        ):
            full, affected, _ = vc.compute_affected([path], MEMBERS, CRATE_DIRS, RDEPS, True)
            self.assertTrue(full, path)
            self.assertEqual(affected, MEMBERS, path)

        full, affected, reason = vc.compute_affected([], MEMBERS, CRATE_DIRS, RDEPS, False)
        self.assertTrue(full)
        self.assertEqual(affected, MEMBERS)
        self.assertIn("unresolved", reason)

    def test_unreferenced_docs_skip_cargo_checks(self):
        full, affected, _ = vc.compute_affected(
            ["docs/product/blend-lab.md", "README.md"], MEMBERS, CRATE_DIRS, RDEPS, True
        )
        self.assertFalse(full)
        self.assertEqual(affected, [])


if __name__ == "__main__":
    unittest.main()

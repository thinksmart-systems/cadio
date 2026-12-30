#!/usr/bin/env python3
"""Offline unit tests for scripts/run_golden_e2e.py (Cadio Golden Journeys C1-C6)."""

from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "scripts" / "run_golden_e2e.py"


def load_module():
    spec = importlib.util.spec_from_file_location("cadio_run_golden_e2e", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


e2e = load_module()


class GoldenE2eUnitTest(unittest.TestCase):
    def test_parse_journey_filter_accepts_csv_repeated_dedupes_and_rejects_invalid(self):
        self.assertEqual(e2e.parse_journey_filter(None), ["C1", "C2", "C3", "C4", "C5", "C6"])
        self.assertEqual(e2e.parse_journey_filter(["c1,c3", "C3,C6"]), ["C1", "C3", "C6"])
        with self.assertRaisesRegex(ValueError, "unknown journey"):
            e2e.parse_journey_filter(["C9"])
        with self.assertRaisesRegex(ValueError, "selected zero journeys"):
            e2e.parse_journey_filter([" , "])

    def test_build_execution_plan_scoping_builds_and_no_tests_fail(self):
        darwin_plan = e2e.build_execution_plan(
            list(e2e.JOURNEY_IDS),
            plat="darwin",
            use_nextest=True,
            gpu_available="auto",
        )
        self.assertEqual([b["id"] for b in darwin_plan["builds"]], ["blend-lab-bin", "cadio-bin"])
        c5_darwin = next(j for j in darwin_plan["journeys"] if j["journey"] == "C5")
        self.assertTrue(all(c["runnable"] for c in c5_darwin["checks"]))
        c5_gpu_darwin = next(c for c in c5_darwin["checks"] if c["id"] == "c5-desktop-ui-and-gpu")
        self.assertEqual(c5_gpu_darwin["env"].get("CADIO_REQUIRE_GPU"), "1")
        c1_darwin = next(j for j in darwin_plan["journeys"] if j["journey"] == "C1")
        self.assertIn("--no-tests=fail", c1_darwin["checks"][0]["args"])
        self.assertIn("--color", c1_darwin["checks"][0]["args"])

        # Headless Linux without DISPLAY or xvfb explicitly marks C5 GPU suite as os_scoped_skip,
        # while keeping cadio-viewer headless checks runnable (zero-work invariant).
        linux_headless = e2e.build_execution_plan(
            ["C5"],
            plat="linux",
            use_nextest=False,
            gpu_available="auto",
            env={"PATH": ""},
            has_xvfb=False,
        )
        self.assertEqual(linux_headless["builds"], [])
        c5_linux = linux_headless["journeys"][0]
        self.assertIn("gpu-display skipped", c5_linux["os_scope"])
        by_id = {c["id"]: c for c in c5_linux["checks"]}
        self.assertTrue(by_id["c5-viewer-headless"]["runnable"])
        self.assertFalse(by_id["c5-desktop-ui-and-gpu"]["runnable"])
        self.assertIn("xvfb-run unavailable", by_id["c5-desktop-ui-and-gpu"]["skip_reason"])
        # Cargo test fallback disables color on both cargo and libtest harness.
        self.assertIn("--color", by_id["c5-viewer-headless"]["args"])
        self.assertEqual(by_id["c5-viewer-headless"]["args"][-2:], ["--color", "never"])

        # Headless Linux WITH xvfb wraps C5 desktop/GPU suite in xvfb-run -a.
        linux_xvfb = e2e.build_execution_plan(
            ["C5"],
            plat="linux",
            use_nextest=True,
            gpu_available="auto",
            env={"PATH": "/usr/bin"},
            has_xvfb=True,
        )
        c5_gpu = next(c for c in linux_xvfb["journeys"][0]["checks"] if c["id"] == "c5-desktop-ui-and-gpu")
        self.assertTrue(c5_gpu["runnable"])
        self.assertEqual(c5_gpu["command"], "xvfb-run")
        self.assertEqual(c5_gpu["args"][:2], ["-a", "cargo"])
        self.assertEqual(c5_gpu["env"].get("CADIO_REQUIRE_GPU"), "1")

        # Native Windows records an explicit OS-scoped skip for POSIX-only agent-demo.py,
        # omits the unused cadio-bin build, and keeps cross-OS C3 checks runnable.
        win_c3 = e2e.build_execution_plan(["C3"], plat="win32", use_nextest=True)
        self.assertEqual(win_c3["builds"], [])
        c3_win_journey = win_c3["journeys"][0]
        self.assertIn("posix agent-demo skipped on win32", c3_win_journey["os_scope"])
        c3_by_id = {c["id"]: c for c in c3_win_journey["checks"]}
        self.assertTrue(c3_by_id["c3-agent-suite"]["runnable"])
        self.assertTrue(c3_by_id["c3-agent-bench-manifest"]["runnable"])
        self.assertEqual(c3_by_id["c3-agent-demo"]["os_scope"], "posix")
        self.assertFalse(c3_by_id["c3-agent-demo"]["runnable"])
        self.assertIn("POSIX", c3_by_id["c3-agent-demo"]["skip_reason"])

    def test_ansi_safe_executed_count_parsers_and_kernel_eval_hard_failures(self):
        colored_nextest = "\x1b[1;32mSummary\x1b[0m [   0.412s] \x1b[1m14\x1b[0m tests run: 14 passed, 0 skipped\n"
        self.assertEqual(e2e.parse_executed_test_count(colored_nextest, use_nextest=True), 14)

        colored_cargo = (
            "test result: \x1b[32mok\x1b[0m. 7 passed; 0 failed; 0 ignored;\n"
            "test result: \x1b[32mok\x1b[0m. 3 passed; 0 failed; 0 ignored;\n"
        )
        self.assertEqual(e2e.parse_executed_test_count(colored_cargo, use_nextest=False), 10)
        self.assertEqual(e2e.parse_executed_test_count("no tests ran", use_nextest=True), 0)

        unittest_out = "........\n----------------------------------------------------------------------\nRan 8 tests in 0.412s\n\nOK\n"
        self.assertEqual(e2e.parse_unittest_count(unittest_out), 8)
        self.assertEqual(e2e.parse_unittest_count("Ran 8 tests in 0.4s\n\nFAILED (failures=1)\n"), 0)

        count, err = e2e.parse_check_executed_count(
            "agent-demo",
            "PASS 8 calls; volume 1717.2567; capture 320x240",
            "",
            use_nextest=True,
        )
        self.assertEqual((count, err), (8, None))

        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps({"results": [{"case": "c1", "strategy": "one_shot", "outcome": "met"}]}),
            "",
            use_nextest=True,
        )
        self.assertEqual((count, err), (1, None))

        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps({"results": [{"case": "c1", "strategy": "one_shot", "outcome": "crash"}]}),
            "",
            use_nextest=True,
        )
        self.assertEqual(count, 1)
        self.assertIsNotNone(err)
        self.assertIn("crash", err)

        # Geometric mismatch (e.g. volume=False) and negative-control false acceptance fail closed,
        # while expected negative-control refusals are preserved.
        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps(
                {
                    "results": [
                        {
                            "case": "c1_nom",
                            "strategy": "joint_overlap",
                            "negative": False,
                            "outcome": "mismatch",
                            "checks": {"valid": True, "volume": False},
                        }
                    ]
                }
            ),
            "",
            use_nextest=True,
        )
        self.assertEqual(count, 1)
        self.assertIsNotNone(err)
        self.assertIn("corruption(volume)", err)

        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps(
                {
                    "results": [
                        {
                            "case": "c1_neg",
                            "strategy": "joint_overlap",
                            "negative": True,
                            "outcome": "refused",
                            "checks": {},
                        }
                    ]
                }
            ),
            "",
            use_nextest=True,
        )
        self.assertEqual((count, err), (1, None))

        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps(
                {
                    "results": [
                        {
                            "case": "c1_neg",
                            "strategy": "joint_overlap",
                            "negative": True,
                            "outcome": "met",
                            "checks": {"valid": True},
                        }
                    ]
                }
            ),
            "",
            use_nextest=True,
        )
        self.assertEqual(count, 1)
        self.assertIsNotNone(err)
        self.assertIn("false_acceptance", err)

        # Unmeasured required integrity checks (e.g. volume=None or replay=None) and unexpected
        # nominal refusals/failures fail closed, while negative selection_failed refusals pass.
        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps(
                {
                    "results": [
                        {
                            "case": "c1_nom",
                            "strategy": "joint_overlap",
                            "negative": False,
                            "outcome": "unmeasured",
                            "checks": {"valid": True, "mesh_closed": True, "volume": None, "replay": None},
                        }
                    ]
                }
            ),
            "",
            use_nextest=True,
        )
        self.assertEqual(count, 1)
        self.assertIsNotNone(err)
        self.assertIn("unmeasured(volume,replay)", err)

        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps(
                {
                    "results": [
                        {
                            "case": "c1_nom",
                            "strategy": "joint_overlap",
                            "negative": False,
                            "outcome": "failed",
                            "checks": {},
                        }
                    ]
                }
            ),
            "",
            use_nextest=True,
        )
        self.assertEqual(count, 1)
        self.assertIsNotNone(err)
        self.assertIn("c1_nom/joint_overlap:failed", err)

        count, err = e2e.parse_check_executed_count(
            "kernel-eval",
            json.dumps(
                {
                    "results": [
                        {
                            "case": "unseen_clevis_lug_ambiguous_selector",
                            "strategy": "joint_overlap",
                            "negative": True,
                            "outcome": "selection_failed",
                            "checks": {"import_ok": True, "selector_resolved": False},
                        }
                    ]
                }
            ),
            "",
            use_nextest=True,
        )
        self.assertEqual((count, err), (1, None))

    def test_zero_work_guard_rejects_zero_executed_or_all_skipped(self):
        all_skipped = e2e.evaluate_zero_work_guard(
            {
                "journey": "C5",
                "status": "passed",
                "executed_count": 0,
                "checks": [{"id": "c5-gpu", "status": "os_scoped_skip", "executed_count": 0}],
            }
        )
        self.assertEqual(all_skipped["status"], "failed")
        self.assertIn("zero runnable checks", all_skipped["error"])

        zero_check = e2e.evaluate_zero_work_guard(
            {
                "journey": "C2",
                "status": "passed",
                "executed_count": 0,
                "checks": [{"id": "c2-step", "status": "passed", "executed_count": 0}],
            }
        )
        self.assertEqual(zero_check["status"], "failed")
        self.assertIn("executed 0 tests/checks", zero_check["error"])

    def test_run_golden_e2e_builds_once_emits_receipt_and_fails_closed_on_zero_work(self):
        with tempfile.TemporaryDirectory(prefix="cadio-e2e-test-") as tmp:
            tmp_dir = Path(tmp)
            fake_blend = tmp_dir / "blend_lab"
            fake_blend.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            fake_cadio = tmp_dir / "cadio"
            fake_cadio.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")

            calls: list[tuple[str, list[str]]] = []

            def fake_invoke(command, args, *, cwd, env, timeout_sec=60.0):
                calls.append((command, list(args)))
                if command == "git":
                    return {"status": 0, "stdout": "a" * 40 + "\n", "stderr": "", "timed_out": False}
                if command == "cargo" and args and args[0] == "build":
                    if "blend_lab" in args:
                        art = {
                            "reason": "compiler-artifact",
                            "target": {"name": "blend_lab"},
                            "profile": {"test": False},
                            "executable": str(fake_blend),
                        }
                    else:
                        art = {
                            "reason": "compiler-artifact",
                            "target": {"name": "cadio"},
                            "profile": {"test": False},
                            "executable": str(fake_cadio),
                        }
                    return {"status": 0, "stdout": json.dumps(art) + "\n", "stderr": "", "timed_out": False}
                if command == "cargo" and args and args[0] == "nextest":
                    return {
                        "status": 0,
                        "stdout": "",
                        "stderr": "Summary [ 0.123s] 5 tests run: 5 passed, 0 skipped\n",
                        "timed_out": False,
                    }
                if "scripts/kernel_eval.py" in args:
                    return {
                        "status": 0,
                        "stdout": json.dumps({"results": [{"case": "a", "strategy": "one_shot", "outcome": "met"}]}),
                        "stderr": "",
                        "timed_out": False,
                    }
                if "scripts/agent-demo.py" in args:
                    return {
                        "status": 0,
                        "stdout": "PASS 8 calls; volume 1717.2567\n",
                        "stderr": "",
                        "timed_out": False,
                    }
                if "scripts/agent-bench/scorer.py" in args:
                    return {
                        "status": 0,
                        "stdout": "Manifest valid: 30 tasks, sha256=abc\n",
                        "stderr": "",
                        "timed_out": False,
                    }
                return {
                    "status": 0,
                    "stdout": "",
                    "stderr": "Ran 4 tests in 0.10s\n\nOK\n",
                    "timed_out": False,
                }

            receipt_path = tmp_dir / "receipt.json"
            receipt = e2e.run_golden_e2e(
                journeys=["C1", "C3", "C5", "C6"],
                receipt_path=receipt_path,
                plat="linux",
                gpu_available="false",
                use_nextest=True,
                invoke=fake_invoke,
                base_env={"PATH": os.environ.get("PATH", "")},
            )
            self.assertTrue(receipt["passed"])
            self.assertEqual(receipt["kind"], "cadio-e2e-receipt")
            self.assertTrue(receipt_path.is_file())
            written = json.loads(receipt_path.read_text(encoding="utf-8"))
            self.assertEqual(written["revision"], "a" * 40)
            # Only built blend_lab and cadio ONCE each.
            build_calls = [a for c, a in calls if c == "cargo" and a[:1] == ["build"]]
            self.assertEqual(len(build_calls), 2)
            # C5 recorded os_scoped_skip for GPU suite while still passing viewer tests.
            c5 = next(j for j in written["journeys"] if j["journey"] == "C5")
            self.assertEqual(c5["status"], "passed")
            self.assertEqual(c5["executed_count"], 5)
            c5_checks = {c["id"]: c for c in c5["checks"]}
            self.assertEqual(c5_checks["c5-desktop-ui-and-gpu"]["status"], "os_scoped_skip")

            # Now simulate zero tests executed -> must fail closed!
            def zero_work_invoke(command, args, *, cwd, env, timeout_sec=60.0):
                if command == "cargo" and args and args[0] == "nextest":
                    return {
                        "status": 0,
                        "stdout": "",
                        "stderr": "Summary [ 0.001s] 0 tests run: 0 passed, 0 skipped\n",
                        "timed_out": False,
                    }
                return fake_invoke(command, args, cwd=cwd, env=env, timeout_sec=timeout_sec)

            zero_receipt = e2e.run_golden_e2e(
                journeys=["C2"],
                receipt_path=tmp_dir / "zero-receipt.json",
                plat="darwin",
                use_nextest=True,
                invoke=zero_work_invoke,
                base_env={"PATH": os.environ.get("PATH", "")},
            )
            self.assertFalse(zero_receipt["passed"])
            self.assertIn("zero-work guard", zero_receipt["journeys"][0]["error"])

    def test_cli_dry_run_exits_zero_and_prints_valid_plan(self):
        proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--journey", "C1,C5,C6", "--platform", "darwin", "--dry-run"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        data = json.loads(proc.stdout)
        self.assertTrue(data["dry_run"])
        self.assertEqual([j["journey"] for j in data["plan"]["journeys"]], ["C1", "C5", "C6"])


if __name__ == "__main__":
    unittest.main()

"""Offline CI-safe tests for the 30-task frozen Cadio Agent Benchmark & Scorer."""

from __future__ import annotations

import copy
import json
import subprocess
import sys
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
BENCH_DIR = REPO_ROOT / "scripts" / "agent-bench"
sys.path.insert(0, str(BENCH_DIR))

import scorer  # noqa: E402


def _passing_record(task: dict, channel: str = "typed", attempt: int = 1, elapsed_ms: float = 120.0) -> dict:
    is_neg = task["expect_refusal"]
    oracle = task["oracle"]
    return {
        "task_id": task["id"],
        "channel": channel,
        "attempt": attempt,
        "status": "passed",
        "passed": True,
        "timed_out": False,
        "refused": is_neg,
        "correct_refusal": is_neg,
        "false_pass": False,
        "missing_check": False,
        "reopen_survived": True if oracle.get("require_reopen_survival") else None,
        "independent_readback_ok": True if oracle.get("require_step_readback") else None,
        "human_interventions": 0,
        "elapsed_ms": elapsed_ms,
        "checks": {},
    }


class AgentBenchManifestTests(unittest.TestCase):
    def test_frozen_manifest_integrity(self) -> None:
        manifest = scorer.load_manifest()
        errors = scorer.validate_manifest(manifest, REPO_ROOT)
        self.assertEqual(errors, [], f"manifest validation failed: {errors}")

        tasks = manifest["tasks"]
        self.assertEqual(len(tasks), 30)

        for group in ("new_part", "existing_edit", "step_local_edit"):
            group_tasks = [t for t in tasks if t["group"] == group]
            self.assertEqual(len(group_tasks), 10, f"expected 10 tasks in {group}")
            unseen = [t for t in group_tasks if t["split"] == "unseen"]
            negatives = [t for t in group_tasks if t["expect_refusal"]]
            self.assertGreaterEqual(len(unseen), 2, f"{group} must reserve unseen variants")
            self.assertGreaterEqual(len(negatives), 2, f"{group} must include negative controls")

    def test_manifest_validator_rejects_broken_fixture_and_wrong_counts(self) -> None:
        manifest = copy.deepcopy(scorer.load_manifest())
        manifest["tasks"][10]["fixture_path"] = "examples/does_not_exist.cadio"
        errors = scorer.validate_manifest(manifest, REPO_ROOT)
        self.assertTrue(any("does not exist" in e for e in errors))

        trimmed = copy.deepcopy(scorer.load_manifest())
        trimmed["tasks"].pop()
        errors_trimmed = scorer.validate_manifest(trimmed, REPO_ROOT)
        self.assertTrue(any("expected exactly 30" in e for e in errors_trimmed))


class AgentBenchScorerTests(unittest.TestCase):
    def setUp(self) -> None:
        self.manifest = scorer.load_manifest()

    def test_clean_30_task_run_scores_100_percent_and_zero_false_passes(self) -> None:
        records = [
            _passing_record(t, channel="typed", attempt=1, elapsed_ms=100.0 + i * 10.0)
            for i, t in enumerate(self.manifest["tasks"])
        ]
        report = scorer.score_trials(self.manifest, records, mode="offline_replay")
        ov = report["overall"]
        self.assertEqual(ov["scheduled"], 30)
        self.assertEqual(ov["scheduled_nominal"], 24)
        self.assertEqual(ov["scheduled_negative"], 6)
        self.assertEqual(ov["pass_at_1_count"], 30)
        self.assertEqual(ov["pass_at_1_rate"], 1.0)
        self.assertEqual(ov["pass_at_3_rate"], 1.0)
        self.assertEqual(ov["correct_refusals"], 6)
        self.assertEqual(ov["false_passes"], 0)
        self.assertEqual(ov["timeouts"], 0)
        self.assertEqual(ov["missing_checks"], 0)
        self.assertEqual(ov["rebuild_reopen_survival_rate"], 1.0)
        self.assertEqual(ov["independent_readback_rate"], 1.0)
        self.assertIsNotNone(ov["elapsed_ms_median"])
        self.assertIsNotNone(ov["elapsed_ms_p95"])

        # Channel separation: typed has 30/30; gui & mixed retain 30 in denominator as missing.
        self.assertEqual(report["by_channel"]["typed"]["pass_at_1_count"], 30)
        self.assertEqual(report["by_channel"]["gui"]["scheduled"], 30)
        self.assertEqual(report["by_channel"]["gui"]["missing_checks"], 30)
        self.assertEqual(report["by_channel"]["mixed"]["scheduled"], 30)
        self.assertEqual(report["by_channel"]["mixed"]["missing_checks"], 30)

        md = scorer.render_markdown(report)
        self.assertIn("## Summary by Channel (`gui`, `typed`, `mixed`)", md)
        self.assertIn("`new_part`", md)

    def test_planted_defects_and_unrefused_negative_controls_never_false_pass(self) -> None:
        records = []
        for task in self.manifest["tasks"]:
            tid = task["id"]
            if tid == "np_01_bored_plate":
                # Planted defect: reopen failed despite live pass -> must NOT pass!
                rec = _passing_record(task)
                rec["reopen_survived"] = False
                records.append(rec)
            elif tid == "ee_01_pcb_enclosure_height_38":
                # Planted defect: independent STEP readback failed -> must NOT pass!
                rec = _passing_record(task)
                rec["independent_readback_ok"] = False
                records.append(rec)
            elif tid == "se_01_bspline_cap_through_bore":
                # Planted timeout on attempt 1, passes on attempt 2 -> Pass@1=0, Pass@3=1, timeout retained!
                t1 = _passing_record(task, attempt=1)
                t1.update({"status": "timeout", "passed": False, "timed_out": True, "missing_check": True})
                t2 = _passing_record(task, attempt=2)
                t2["human_interventions"] = 2
                records.extend([t1, t2])
            elif tid == "np_07_neg_overbore_plate":
                # Planted defect: infeasible negative control was NOT refused -> false_pass!
                rec = _passing_record(task)
                rec.update({"refused": False, "correct_refusal": False, "false_pass": True, "passed": False, "status": "false_pass"})
                records.append(rec)
            elif tid == "se_09_bored_cap_pocket_cut":
                # Planted omission: unexecuted task -> must stay in denominator as missing_check!
                continue
            else:
                records.append(_passing_record(task))

        report = scorer.score_trials(self.manifest, records, mode="live_trial")
        ov = report["overall"]
        self.assertEqual(ov["scheduled"], 30, "denominator must remain 30 even with missing/timeout tasks")
        self.assertEqual(ov["false_passes"], 1, "unrefused negative control must increment false_passes")
        self.assertEqual(ov["correct_refusals"], 5)
        self.assertEqual(ov["timeouts"], 1)
        self.assertGreaterEqual(ov["missing_checks"], 2)  # 1 timeout + 1 unexecuted task
        self.assertEqual(ov["human_interventions_total"], 2)
        # 5 tasks failed on attempt 1 (np_01, ee_01, se_01, np_07, se_09) -> 25/30 Pass@1; se_01 recovers on attempt 2 -> 26/30 Pass@3
        self.assertEqual(ov["pass_at_1_count"], 25)
        self.assertEqual(ov["pass_at_3_count"], 26)

    def test_channel_separation_scores_gui_typed_mixed_independently(self) -> None:
        records = [
            _passing_record(self.manifest["tasks"][0], channel="gui", elapsed_ms=500.0),
            _passing_record(self.manifest["tasks"][1], channel="typed", elapsed_ms=100.0),
            _passing_record(self.manifest["tasks"][2], channel="mixed", elapsed_ms=300.0),
        ]
        report = scorer.score_trials(self.manifest, records, mode="live_trial")
        self.assertEqual(report["by_channel"]["gui"]["pass_at_1_count"], 1)
        self.assertEqual(report["by_channel"]["gui"]["elapsed_ms_median"], 500.0)
        self.assertEqual(report["by_channel"]["typed"]["pass_at_1_count"], 1)
        self.assertEqual(report["by_channel"]["typed"]["elapsed_ms_median"], 100.0)
        self.assertEqual(report["by_channel"]["mixed"]["pass_at_1_count"], 1)
        self.assertEqual(report["by_channel"]["mixed"]["elapsed_ms_median"], 300.0)

    def test_eval_live_refuses_without_explicit_opt_in(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(BENCH_DIR / "eval_live.py"), "--max-budget-usd", "1.0"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 2)
        self.assertIn("--i-accept-live-api-spend", proc.stderr)


if __name__ == "__main__":
    unittest.main()

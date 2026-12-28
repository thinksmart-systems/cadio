"""Independent controls for the offline Blend Lab v1 & v2 scorecards."""

import json
import math
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import kernel_eval as lab


def bar(**changes):
    return dict(
        {
            "case": "narrow_face",
            "strategy": "rollover",
            "requested_mm": 1.5,
            "built": True,
            "valid": True,
            "mesh_closed": True,
            "curved_faces": 1,
            "radius_mm": [1.5, 1.5],
            "radius_sampled": False,
        },
        **changes,
    )


def v2_case_spec(**changes):
    return dict(
        {
            "case": "gearbox_case_1",
            "family": "gearbox_housing",
            "split": "dev",
            "contract": "strict_fillet",
            "requested_mm": 2.5,
            "negative": False,
            "expected_curved_faces": 2,
            "channel_gap_mm": 6.0,
            "continuity_target": "g1",
            "protected_mounting": True,
            "protected_bore": True,
            "min_wall_mm": 3.0,
        },
        **changes,
    )


def v2_row(**changes):
    digest = "a" * 64
    base = {
        "schema": "blend-lab-v2",
        "case": "gearbox_case_1",
        "family": "gearbox_housing",
        "split": "dev",
        "contract": "strict_fillet",
        "negative": False,
        "strategy": "joint_overlap",
        "requested_mm": 2.5,
        "built": True,
        "import_ok": True,
        "selector_status": "resolved",
        "valid": True,
        "mesh_closed": True,
        "curved_faces": 2,
        "radius_mm": [2.5, 2.5],
        "radius_sampled": False,
        "land_mm": 1.0,
        "attempt_count": 1,
        "budget_exhausted": False,
        "attempts": [{"attempt_index": 1, "recipe_id": "joint:1", "status": "met", "duration_us": 100}],
        "continuity": {
            "seam_count": 4,
            "sample_count": 36,
            "g0_max_gap_mm": 0.0,
            "g1_max_angle_deg": 0.01,
            "g2_max_rel_curvature_jump": 0.5,
            "achieved": "g1",
        },
        "topology_events": {
            "faces_before": 26,
            "faces_after": 28,
            "edges_before": 72,
            "edges_after": 78,
            "vertices_before": 48,
            "vertices_after": 52,
            "created_entities": 14,
            "deleted_entities": 2,
            "split_events": 0,
            "merged_events": 0,
            "flat_consumed": False,
            "shared_seam_created": False,
            "protected_mounting_dev_mm": 0.0,
            "protected_mounting_area_err_mm2": 0.0,
            "protected_bore_dev_mm": 0.0,
            "protected_bore_span_ok": True,
            "min_wall_mm": 4.0,
        },
        "replay": {
            "replayed_without_search": True,
            "recipe_id": "joint:1",
            "geometry_equal": True,
            "identities_equal": True,
            "canonical_digest": digest,
            "replay_digest": digest,
            "volume_delta_mm3": 0.0,
        },
        "shape_review": {
            "human_review_required": True,
            "curved_face_count": 2,
            "section_curvature_min": 0.4,
            "section_curvature_max": 0.4,
            "highlight_angle_max_deg": 0.01,
            "section_station_samples": {},
        },
    }
    base.update(changes)
    return base


class KernelEval(unittest.TestCase):
    def test_closed_mesh_and_solver_flags_cannot_override_the_section(self):
        row = bar(
            requested_mm=2.5,
            radius_mm=[1.0, 1.0],
            radius_sampled=True,
            radius_matches=True,
        )
        status, checks = lab.assess(row)
        self.assertEqual(status, "mismatch")
        self.assertFalse(checks["radius"])
        self.assertTrue(checks["mesh_closed"])

    def test_only_measured_analytic_agreement_counts_for_radius(self):
        self.assertEqual(lab.assess(bar())[0], "met")
        for row in [
            bar(radius_sampled=True),
            bar(radius_mm=None),
            bar(radius_mm=[2, 1]),
            bar(mesh_closed=None),
            bar(curved_faces=None),
            bar(valid=1),
        ]:
            self.assertEqual(lab.assess(row)[0], "unmeasured")
        self.assertEqual(lab.assess(bar(mesh_closed=False))[0], "mismatch")

    def test_volume_and_contact_are_independent_of_radius(self):
        row = bar(
            case="rib_roots",
            strategy="together",
            curved_faces=2,
            land_mm=3.0,
            volume_mm3=1600 + 45 * (1 - math.pi / 4),
        )
        self.assertEqual(lab.assess(row)[0], "met")
        for key, value in [("land_mm", -3.0), ("land_mm", 2.8), ("volume_mm3", 1600)]:
            self.assertEqual(lab.assess({**row, key: value})[0], "mismatch")
        self.assertEqual(lab.assess({**row, "volume_mm3": None})[0], "unmeasured")

    def test_crossed_contacts_and_refusals_stay_in_separate_groups(self):
        crossed = bar(
            case="rib_roots",
            strategy="together",
            requested_mm=4,
            radius_mm=[4, 4],
            curved_faces=2,
            land_mm=-2,
            ordered_contacts=True,
        )
        refused = dict(
            case="rib_roots",
            strategy="left_first",
            requested_mm=4,
            built=False,
            failure="refused",
            reason="no room",
        )
        failed = dict(refused, strategy="right_first", failure="invalid_topology")
        report = lab.score([refused, failed, crossed])
        self.assertEqual(len(report["results"]), 31)
        groups = report["groups"]
        for order, outcome in [
            ("together", "mismatch"),
            ("left_first", "refused"),
            ("right_first", "failed"),
        ]:
            self.assertEqual(
                groups[f"rib_roots/{order}/negative"],
                {"scheduled": 3, outcome: 1, "missing": 2},
            )

    def test_a_truncated_run_emits_missing_cases_and_exits_nonzero(self):
        proc = subprocess.run(
            [sys.executable, lab.__file__],
            input=json.dumps(bar()),
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(proc.returncode, 0)
        report = json.loads(proc.stdout)
        self.assertEqual(
            sum(group["missing"] for group in report["groups"].values()), 30
        )

    def test_schedule_rejects_duplicates_and_unknown_cases(self):
        for rows in ([bar(), bar()], [bar(requested_mm=1.51)], [bar(requested_mm=True)]):
            with self.assertRaises(ValueError):
                lab.score(rows)

    def test_v2_protected_flange_movement_fails_even_with_smooth_seams(self):
        # Spec Scenario: A protected flange moves -> fails protected_mounting even if G1/G2 holds.
        spec = v2_case_spec(
            contract="design_blend",
            allowed_radius_mm=[2.0, 3.5],
            permit_face_consumption=True,
        )
        row = v2_row(contract="design_blend")
        self.assertEqual(lab.assess_v2(row, spec, {})[0], "met")

        moved_topo = dict(row["topology_events"], protected_mounting_dev_mm=0.05)
        status, checks = lab.assess_v2(v2_row(contract="design_blend", topology_events=moved_topo), spec, {})
        self.assertEqual(status, "mismatch")
        self.assertFalse(checks["protected_mounting"])
        self.assertTrue(checks["continuity"])

    def test_v2_permitted_adjustment_vs_strict_fillet_and_replay_equality(self):
        design_spec = v2_case_spec(
            contract="design_blend",
            requested_mm=3.5,
            allowed_radius_mm=[2.5, 3.5],
            permit_face_consumption=True,
        )
        adjusted_topo = dict(v2_row()["topology_events"], flat_consumed=True, shared_seam_created=True)
        adjusted_row = v2_row(
            contract="design_blend",
            requested_mm=3.5,
            radius_mm=[3.0, 3.0],
            land_mm=0.0,
            topology_events=adjusted_topo,
        )
        self.assertEqual(lab.assess_v2(adjusted_row, design_spec, {})[0], "met")

        # Under strict_fillet the exact same radius adjustment must fail!
        strict_spec = v2_case_spec(contract="strict_fillet", requested_mm=3.5)
        status, checks = lab.assess_v2(adjusted_row, strict_spec, {})
        self.assertEqual(status, "mismatch")
        self.assertFalse(checks["radius"])

        # Replay divergence must fail even when every other geometric check passes!
        bad_replay = dict(adjusted_row["replay"], identities_equal=False)
        status, checks = lab.assess_v2(
            dict(adjusted_row, replay=bad_replay), design_spec, {}
        )
        self.assertEqual(status, "mismatch")
        self.assertFalse(checks["replay"])

    def test_v2_ambiguous_imported_selector_and_second_order_search_counting(self):
        # Spec Scenario 3 (second order builds -> 1 met case, 2 recorded attempts)
        # Spec Scenario 4 (imported topology cannot identify edge -> selection_failed, not met)
        manifest = {
            "suite": "blend-lab-v2-test",
            "strategies": ["bounded_search"],
            "tolerances": {},
            "budget": {"max_attempts": 6, "timeout_ms_per_attempt": 5000, "seed": 0},
            "cases": [
                v2_case_spec(case="second_order_case", family="gearbox_housing", split="dev"),
                v2_case_spec(
                    case="ambig_import_case",
                    family="unseen_clevis_lug",
                    split="unseen",
                    negative=True,
                ),
            ],
        }
        win_on_second = v2_row(
            case="second_order_case",
            strategy="bounded_search",
            attempt_count=2,
            attempts=[
                {"attempt_index": 1, "recipe_id": "search:together", "status": "refused", "duration_us": 50},
                {"attempt_index": 2, "recipe_id": "search:seq_forward", "status": "met", "duration_us": 80},
            ],
        )
        ambig = {
            "schema": "blend-lab-v2",
            "case": "ambig_import_case",
            "strategy": "bounded_search",
            "requested_mm": 2.5,
            "built": False,
            "import_ok": True,
            "selector_status": "ambiguous",
            "failure": "selection_ambiguous",
            "attempt_count": 0,
            "attempts": [],
        }
        report = lab.score_v2([win_on_second, ambig], manifest=manifest)
        self.assertEqual(
            report["strategy_comparison"]["dev/strict_fillet/nominal/bounded_search"]["met"],
            1,
        )
        self.assertEqual(
            report["strategy_comparison"]["dev/strict_fillet/nominal/bounded_search"][
                "total_attempts"
            ],
            2,
        )
        self.assertEqual(
            report["strategy_comparison"]["unseen/strict_fillet/negative/bounded_search"][
                "selection_failed"
            ],
            1,
        )
        self.assertEqual(
            report["strategy_comparison"]["unseen/strict_fillet/negative/bounded_search"].get(
                "false_acceptances", 0
            ),
            0,
        )
        self.assertEqual(len(report["shape_reviews"]), 1)

    def test_isolated_subprocess_captures_real_timeout_and_crash_per_attempt(self):
        timeout_obs = lab.run_isolated_attempt(
            [sys.executable, "-c", "import time; time.sleep(2)"],
            case_id="synthetic_hang",
            strategy="one_shot",
            requested_mm=1.0,
            timeout_ms=100,
        )
        self.assertEqual(timeout_obs["failure"], "timeout")
        self.assertEqual(timeout_obs["attempts"][0]["status"], "timeout")
        self.assertEqual(lab.assess_v2(timeout_obs, v2_case_spec(), {})[0], "timeout")

        crash_obs = lab.run_isolated_attempt(
            [sys.executable, "-c", "import sys; sys.stderr.write('boom'); sys.exit(134)"],
            case_id="synthetic_crash",
            strategy="one_shot",
            requested_mm=1.0,
            timeout_ms=2000,
        )
        self.assertEqual(crash_obs["failure"], "crash")
        self.assertEqual(crash_obs["attempts"][0]["exit_code"], 134)
        self.assertEqual(lab.assess_v2(crash_obs, v2_case_spec(), {})[0], "crash")

    def test_isolated_suite_enforces_budget_and_preserves_subsequent_cases(self):
        # Regression test: a hanging or crashing attempt in `run_isolated_suite` must be
        # bounded by the manifest deadline and must NOT prevent subsequent cases from completing.
        worker_code = """
import json, sys, time
args = sys.argv[1:]
case_id = args[args.index("--case") + 1]
strategy = args[args.index("--strategy") + 1]
if case_id == "case_hang":
    time.sleep(5.0)
if case_id == "case_crash":
    sys.stderr.write("simulated panic\\n")
    sys.exit(101)
if case_id == "case_bad_json":
    print("not valid json")
    sys.exit(0)
digest = "b" * 64
print(json.dumps({
    "schema": "blend-lab-v2",
    "case": case_id,
    "family": "gearbox_housing",
    "split": "dev",
    "contract": "strict_fillet",
    "negative": False,
    "strategy": strategy,
    "requested_mm": 2.5,
    "built": True,
    "import_ok": True,
    "selector_status": "resolved",
    "valid": True,
    "mesh_closed": True,
    "curved_faces": 2,
    "radius_mm": [2.5, 2.5],
    "radius_sampled": False,
    "land_mm": 1.0,
    "attempt_count": 1,
    "budget_exhausted": False,
    "attempts": [{"attempt_index": 1, "recipe_id": "ok", "status": "met", "duration_us": 42}],
    "continuity": {
        "seam_count": 4, "sample_count": 36, "g0_max_gap_mm": 0.0,
        "g1_max_angle_deg": 0.01, "g2_max_rel_curvature_jump": 0.5, "achieved": "g1",
    },
    "topology_events": {
        "faces_before": 26, "faces_after": 28, "edges_before": 72, "edges_after": 78,
        "vertices_before": 48, "vertices_after": 52, "created_entities": 14,
        "deleted_entities": 2, "split_events": 0, "merged_events": 0,
        "flat_consumed": False, "shared_seam_created": False,
        "protected_mounting_dev_mm": 0.0, "protected_mounting_area_err_mm2": 0.0,
        "protected_bore_dev_mm": 0.0, "protected_bore_span_ok": True, "min_wall_mm": 4.0,
    },
    "replay": {
        "replayed_without_search": True, "recipe_id": "ok", "geometry_equal": True,
        "identities_equal": True, "canonical_digest": digest, "replay_digest": digest,
        "volume_delta_mm3": 0.0,
    },
    "shape_review": {"human_review_required": True, "curved_face_count": 2},
}))
"""
        manifest = {
            "suite": "blend-lab-v2-isolated-regression",
            "strategies": ["one_shot"],
            "tolerances": {},
            "budget": {
                "max_attempts": 4,
                "timeout_ms_per_attempt": 150,
                "max_wall_ms": 200,
                "seed": 0,
            },
            "cases": [
                v2_case_spec(case="case_hang"),
                v2_case_spec(case="case_crash"),
                v2_case_spec(case="case_bad_json"),
                v2_case_spec(case="case_after_faults"),
            ],
        }
        rows = lab.run_isolated_suite([sys.executable, "-c", worker_code], manifest, jobs=1)
        report = lab.score_v2(rows, manifest=manifest)
        outcomes = {r["case"]: r["outcome"] for r in report["results"]}
        self.assertEqual(outcomes["case_hang"], "timeout")
        self.assertEqual(outcomes["case_crash"], "crash")
        self.assertEqual(outcomes["case_bad_json"], "crash")
        self.assertEqual(outcomes["case_after_faults"], "met")
        self.assertEqual(
            report["strategy_comparison"]["dev/strict_fillet/nominal/one_shot"]["budget_exhausted"],
            1,
        )


if __name__ == "__main__":
    unittest.main()

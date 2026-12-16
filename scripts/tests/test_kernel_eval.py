"""Independent controls for the offline Blend Lab scorecard."""
import json
import math
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import kernel_eval as lab


def bar(**changes):
    return dict({"case": "narrow_face", "strategy": "rollover", "requested_mm": 1.5,
                 "built": True, "valid": True, "mesh_closed": True, "curved_faces": 1,
                 "radius_mm": [1.5, 1.5], "radius_sampled": False}, **changes)


class KernelEval(unittest.TestCase):
    def test_closed_mesh_and_solver_flags_cannot_override_the_section(self):
        row = bar(requested_mm=2.5, radius_mm=[1., 1.], radius_sampled=True, radius_matches=True)
        status, checks = lab.assess(row)
        self.assertEqual(status, "mismatch")
        self.assertFalse(checks["radius"])
        self.assertTrue(checks["mesh_closed"])

    def test_only_measured_analytic_agreement_counts_for_radius(self):
        self.assertEqual(lab.assess(bar())[0], "met")
        for row in [bar(radius_sampled=True), bar(radius_mm=None), bar(radius_mm=[2, 1]),
                    bar(mesh_closed=None), bar(curved_faces=None), bar(valid=1)]:
            self.assertEqual(lab.assess(row)[0], "unmeasured")
        self.assertEqual(lab.assess(bar(mesh_closed=False))[0], "mismatch")

    def test_volume_and_contact_are_independent_of_radius(self):
        row = bar(case="rib_roots", strategy="together", curved_faces=2, land_mm=3.,
                  volume_mm3=1600 + 45 * (1 - math.pi/4))
        self.assertEqual(lab.assess(row)[0], "met")
        for key, value in [("land_mm", -3.), ("land_mm", 2.8), ("volume_mm3", 1600)]:
            self.assertEqual(lab.assess({**row, key: value})[0], "mismatch")
        self.assertEqual(lab.assess({**row, "volume_mm3": None})[0], "unmeasured")

    def test_crossed_contacts_and_refusals_stay_in_separate_groups(self):
        crossed = bar(case="rib_roots", strategy="together", requested_mm=4,
                      radius_mm=[4, 4], curved_faces=2, land_mm=-2, ordered_contacts=True)
        refused = dict(case="rib_roots", strategy="left_first", requested_mm=4,
                       built=False, failure="refused", reason="no room")
        failed = dict(refused, strategy="right_first", failure="invalid_topology")
        report = lab.score([refused, failed, crossed])
        self.assertEqual(len(report["results"]), 31)
        groups = report["groups"]
        for order, outcome in [("together", "mismatch"), ("left_first", "refused"),
                               ("right_first", "failed")]:
            self.assertEqual(groups[f"rib_roots/{order}/negative"],
                             {"scheduled": 3, outcome: 1, "missing": 2})

    def test_a_truncated_run_emits_missing_cases_and_exits_nonzero(self):
        proc = subprocess.run([sys.executable, lab.__file__], input=json.dumps(bar()),
                              capture_output=True, text=True)
        self.assertNotEqual(proc.returncode, 0)
        report = json.loads(proc.stdout)
        self.assertEqual(sum(group["missing"] for group in report["groups"].values()), 30)

    def test_schedule_rejects_duplicates_and_unknown_cases(self):
        for rows in ([bar(), bar()], [bar(requested_mm=1.51)], [bar(requested_mm=True)]):
            with self.assertRaises(ValueError):
                lab.score(rows)


if __name__ == "__main__":
    unittest.main()

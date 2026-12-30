"""Offline unit tests for the Month 2 robot joint manufacturing pack & CMM correlation harness.

All physical measurements used in these tests are explicitly labeled **SYNTHETIC TEST FIXTURES**
constructed solely to exercise nominal pass, tolerance boundary, out-of-tolerance fail, pending/blank
CSV, and malformed CSV validation paths. No real shop-floor CMM or digital-scale measurements are
asserted or fabricated.
"""

from __future__ import annotations

import csv
import io
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import correlate_cmm_mass as cmm
import robot_joint_mfg_pack as mfg


def _synthetic_cadio_inputs(
    *,
    configuration: str = "Standard",
    shaft_d: float = 12.0,
    bolt_circle_d: float = 44.0,
) -> dict:
    """Build deterministic analytical Cadio observe.* payloads matching robot_joint.cadio."""
    r_s = shaft_d * 0.5
    r_b = bolt_circle_d * 0.5
    r_h = 2.6

    v_motor = math.pi * r_b**2 * 36.0
    v_shaft = math.pi * r_s**2 * 42.0
    v_bracket = (
        (bolt_circle_d + 36.0) * (bolt_circle_d + 24.0)
        - math.pi * (r_s + 2.0) ** 2
        - 4.0 * math.pi * r_h**2
    ) * 8.0
    v_reducer = (
        math.pi * ((r_b + 10.0) ** 2 - (r_s + 1.0) ** 2 - 4.0 * r_h**2) * 22.0
    )
    v_flange = (
        math.pi * ((r_b + 5.0) ** 2 - (r_s + 0.1) ** 2 - 4.0 * r_h**2) * 10.0
    )
    v_cover = math.pi * (r_b + 10.0) ** 2 * 22.0 - math.pi * (r_b + 6.0) ** 2 * 18.0
    v_screws = 4.0 * (math.pi * 2.5**2 * 34.0 + math.pi * 4.0**2 * 5.0)

    bom_rows = [
        {"definition": "f1", "name": "Motor body", "quantity": 1, "volume": v_motor},
        {"definition": "f2", "name": "Output shaft", "quantity": 1, "volume": v_shaft},
        {"definition": "f8", "name": "Mounting bracket", "quantity": 1, "volume": v_bracket},
        {"definition": "f17", "name": "Reducer housing", "quantity": 1, "volume": v_reducer},
        {"definition": "f26", "name": "Output flange", "quantity": 1, "volume": v_flange},
        {"definition": "f29", "name": "Inspection cover", "quantity": 1, "volume": v_cover},
        {"definition": "f32", "name": "M5x34 socket cap screw", "quantity": 4, "volume": v_screws},
    ]

    def bolt_cyls(z_mid: float, h: float) -> list[dict]:
        return [
            {"kind": "bore", "diameter": 5.2, "center": [r_b, 0.0, z_mid], "height": h},
            {"kind": "bore", "diameter": 5.2, "center": [-r_b, 0.0, z_mid], "height": h},
            {"kind": "bore", "diameter": 5.2, "center": [0.0, r_b, z_mid], "height": h},
            {"kind": "bore", "diameter": 5.2, "center": [0.0, -r_b, z_mid], "height": h},
        ]

    half_w = (bolt_circle_d + 36.0) * 0.5
    half_h = (bolt_circle_d + 24.0) * 0.5
    facts_bodies = [
        {
            "id": "f33",
            "name": "Motor body",
            "bounds": [[-r_b, -r_b, -44.0], [r_b, r_b, -8.0]],
            "cylinders": [{"kind": "boss", "diameter": bolt_circle_d, "center": [0.0, 0.0, -26.0], "height": 36.0}],
        },
        {
            "id": "f34",
            "name": "Output shaft",
            "bounds": [[-r_s, -r_s, -8.0], [r_s, r_s, 34.0]],
            "cylinders": [{"kind": "boss", "diameter": shaft_d, "center": [0.0, 0.0, 13.0], "height": 42.0}],
        },
        {
            "id": "f35",
            "name": "Mounting bracket",
            "bounds": [[-half_w, -half_h, -8.0], [half_w, half_h, 0.0]],
            "cylinders": [
                {"kind": "bore", "diameter": shaft_d + 4.0, "center": [0.0, 0.0, -4.0], "height": 8.0},
                *bolt_cyls(-4.0, 8.0),
            ],
        },
        {
            "id": "f36",
            "name": "Reducer housing",
            "bounds": [[-(r_b + 10.0), -(r_b + 10.0), 0.0], [r_b + 10.0, r_b + 10.0, 22.0]],
            "cylinders": [
                {"kind": "boss", "diameter": bolt_circle_d + 20.0, "center": [0.0, 0.0, 11.0], "height": 22.0},
                {"kind": "bore", "diameter": shaft_d + 2.0, "center": [0.0, 0.0, 11.0], "height": 22.0},
                *bolt_cyls(11.0, 22.0),
            ],
        },
        {
            "id": "f37",
            "name": "Output flange",
            "bounds": [[-(r_b + 5.0), -(r_b + 5.0), 22.0], [r_b + 5.0, r_b + 5.0, 32.0]],
            "cylinders": [
                {"kind": "boss", "diameter": bolt_circle_d + 10.0, "center": [0.0, 0.0, 27.0], "height": 10.0},
                {"kind": "bore", "diameter": shaft_d + 0.2, "center": [0.0, 0.0, 27.0], "height": 10.0},
                *bolt_cyls(27.0, 10.0),
            ],
        },
        {
            "id": "f38",
            "name": "Inspection cover",
            "bounds": [[-(r_b + 10.0), -(r_b + 10.0), 22.0], [r_b + 10.0, r_b + 10.0, 44.0]],
            "cylinders": [
                {"kind": "boss", "diameter": bolt_circle_d + 20.0, "center": [0.0, 0.0, 33.0], "height": 22.0},
                {"kind": "bore", "diameter": bolt_circle_d + 12.0, "center": [0.0, 0.0, 31.0], "height": 18.0},
            ],
        },
    ]

    contacts = [
        {"a": "f34", "b": "f37", "state": "NEAR_GAP", "gap": 0.1},
        {"a": "f34", "b": "f36", "state": "DISJOINT", "gap": 1.0},
        {"a": "f34", "b": "f35", "state": "DISJOINT", "gap": 2.0},
        {"a": "f37", "b": "f38", "state": "DISJOINT", "gap": 1.0},
    ]
    for pid in ("f35", "f36"):
        for sid in ("f39", "f40", "f41", "f42"):
            contacts.append({"a": pid, "b": sid, "state": "NEAR_GAP", "gap": 0.1})

    presets = {p.part_id: p.expected_preset for p in mfg.PARTS}
    return {
        "source_path": mfg.DEFAULT_SOURCE,
        "configuration": configuration,
        "parameters_mm": {"shaft_d": shaft_d, "bolt_circle_d": bolt_circle_d, "flange_offset": 0.0},
        "bom_rows": bom_rows,
        "facts_bodies": facts_bodies,
        "contacts": contacts,
        "cadio_presets": presets,
    }


def _write_synthetic_csv(
    plan: dict,
    csv_path: Path,
    *,
    mode: str,
    overrides: dict[str, str] | None = None,
    unit_overrides: dict[str, str] | None = None,
) -> None:
    """Emit a clearly labeled SYNTHETIC measurement CSV fixture for unit testing."""
    overrides = overrides or {}
    unit_overrides = unit_overrides or {}
    with csv_path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=list(mfg.CMM_CSV_COLUMNS))
        writer.writeheader()
        for check in plan["checks"]:
            cid = check["check_id"]
            if cid in overrides:
                measured_str = overrides[cid]
            elif mode == "blank":
                measured_str = ""
            elif mode == "midpoint_pass":
                # Midpoint of [min_limit, max_limit] respects unilateral ISO 286 H7/g6 bands.
                mid = 0.5 * (check["min_limit"] + check["max_limit"])
                measured_str = f"{mid:.6f}"
            elif mode == "lower_boundary":
                measured_str = f"{check['min_limit']:.6f}"
            elif mode == "upper_boundary":
                measured_str = f"{check['max_limit']:.6f}"
            else:
                raise ValueError(f"unknown synthetic mode {mode!r}")

            writer.writerow(
                {
                    "check_id": cid,
                    "part_id": check["part_id"],
                    "feature": check["feature"],
                    "category": check["category"],
                    "unit": check["unit"],
                    "nominal": f"{check['nominal']:.4f}",
                    "lower_dev": f"{check['lower_dev']:+.4f}",
                    "upper_dev": f"{check['upper_dev']:+.4f}",
                    "min_limit": f"{check['min_limit']:.4f}",
                    "max_limit": f"{check['max_limit']:.4f}",
                    "tolerance_spec": check["tolerance_spec"],
                    "instrument": check["instrument"],
                    "measured": measured_str,
                    "measured_unit": unit_overrides.get(cid, check["unit"]),
                    "inspector": "SYNTHETIC-TEST-FIXTURE",
                    "timestamp_utc": "2026-01-01T00:00:00Z",
                    "notes": f"SYNTHETIC FIXTURE ({mode})",
                }
            )


class RobotJointMfgPackTests(unittest.TestCase):
    def test_source_cadio_material_presets_match_catalog(self) -> None:
        presets = mfg.parse_cadio_materials(mfg.DEFAULT_SOURCE)
        for part in mfg.PARTS:
            self.assertEqual(
                presets.get(part.part_id),
                part.expected_preset,
                f"material preset drift on {part.part_id}",
            )

    def test_iso_tolerance_tables_cover_standard_and_heavyduty(self) -> None:
        # Both Ø12 and Ø16 fall in the (10, 18] mm ISO 286-2 diameter step.
        for d in (12.0, 12.2, 16.0, 16.2):
            self.assertEqual(mfg.iso286_h7_limits_mm(d), (0.0, 0.018))
            self.assertEqual(mfg.iso286_g6_limits_mm(d), (-0.017, -0.006))
        self.assertEqual(mfg.iso2768_m_tolerance_mm(5.2), 0.10)
        self.assertEqual(mfg.iso2768_m_tolerance_mm(22.0), 0.20)
        self.assertEqual(mfg.iso2768_m_tolerance_mm(80.0), 0.30)

    def test_inspection_plan_and_mass_budget_scale_standard_vs_heavyduty(self) -> None:
        std = mfg.build_inspection_plan(**_synthetic_cadio_inputs(configuration="Standard", shaft_d=12.0, bolt_circle_d=44.0))
        hd = mfg.build_inspection_plan(**_synthetic_cadio_inputs(configuration="HeavyDuty", shaft_d=16.0, bolt_circle_d=52.0))

        cmm.validate_inspection_plan(std)
        cmm.validate_inspection_plan(hd)

        self.assertEqual(len(std["checks"]), 59)
        self.assertEqual(len(hd["checks"]), 59)
        self.assertEqual(len(std["position_groups"]), 12)
        self.assertEqual(len(hd["position_groups"]), 12)
        self.assertGreater(
            hd["mass_budget"]["total_assembly_mass_g"],
            std["mass_budget"]["total_assembly_mass_g"],
        )
        self.assertGreater(
            hd["mass_budget"]["machined_al_kit_mass_g"],
            std["mass_budget"]["machined_al_kit_mass_g"],
        )

        # Verify exact density math: 6061-T6 = 2.70, 4140/304 = 7.85, Cast Acrylic = 1.19 g/cm3.
        std_parts = {p["part_id"]: p for p in std["mass_budget"]["parts"]}
        self.assertAlmostEqual(
            std_parts["f34"]["total_mass_g"],
            std_parts["f34"]["total_volume_mm3"] / 1000.0 * 7.85,
            places=3,
        )
        self.assertAlmostEqual(
            std_parts["f35"]["total_mass_g"],
            std_parts["f35"]["total_volume_mm3"] / 1000.0 * 2.70,
            places=3,
        )
        self.assertAlmostEqual(
            std_parts["f38"]["total_mass_g"],
            std_parts["f38"]["total_volume_mm3"] / 1000.0 * 1.19,
            places=3,
        )

        # Check unilateral ISO 286 H7/g6 limits on shaft OD, flange bore, and derived slip clearance.
        std_checks = {c["check_id"]: c for c in std["checks"]}
        self.assertEqual(std_checks["CTQ-01"]["nominal"], 12.0)
        self.assertAlmostEqual(std_checks["CTQ-01"]["min_limit"], 11.983, places=6)
        self.assertAlmostEqual(std_checks["CTQ-01"]["max_limit"], 11.994, places=6)
        self.assertEqual(std_checks["CTQ-02"]["nominal"], 12.2)
        self.assertAlmostEqual(std_checks["CTQ-02"]["min_limit"], 12.200, places=6)
        self.assertAlmostEqual(std_checks["CTQ-02"]["max_limit"], 12.218, places=6)
        self.assertAlmostEqual(std_checks["CTQ-18"]["min_limit"], 0.1030, places=6)
        self.assertAlmostEqual(std_checks["CTQ-18"]["max_limit"], 0.1175, places=6)
        # Per-hole datum-referenced coordinates replace averaged BCD checks.
        self.assertEqual(std_checks["POS-F35-H1-X"]["nominal"], 22.0)
        self.assertEqual(std_checks["POS-F35-H1-Y"]["nominal"], 0.0)
        self.assertEqual(std_checks["POS-F35-H2-X"]["nominal"], 0.0)
        self.assertEqual(std_checks["POS-F35-H2-Y"]["nominal"], 22.0)

        hd_checks = {c["check_id"]: c for c in hd["checks"]}
        self.assertEqual(hd_checks["CTQ-01"]["nominal"], 16.0)
        self.assertEqual(hd_checks["POS-F35-H1-X"]["nominal"], 26.0)
        self.assertEqual(hd_checks["POS-F36-H3-X"]["nominal"], -26.0)
        self.assertEqual(hd_checks["POS-F37-H4-Y"]["nominal"], -26.0)
        self.assertEqual(hd_checks["CTQ-09"]["nominal"], 88.0)

    def test_synthetic_nominal_midpoint_pass_and_markdown_output(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-pass-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            csv_path = tdp / "synthetic_pass.csv"
            out_json = tdp / "report.json"
            out_md = tdp / "report.md"
            plan_path.write_text(json.dumps(plan, indent=2), encoding="utf-8")
            _write_synthetic_csv(plan, csv_path, mode="midpoint_pass")

            rc = cmm.main(
                [
                    "--plan",
                    str(plan_path),
                    "--measurements",
                    str(csv_path),
                    "--out-json",
                    str(out_json),
                    "--out-md",
                    str(out_md),
                ]
            )
            self.assertEqual(rc, 0)
            report = json.loads(out_json.read_text(encoding="utf-8"))
            self.assertEqual(report["verdict"], "PASS")
            self.assertEqual(report["counts"]["passed"], 59)
            self.assertEqual(report["counts"]["failed"], 0)
            self.assertEqual(report["counts"]["pending"], 0)
            self.assertEqual(report["position_summary"]["passed"], 12)
            self.assertEqual(report["position_summary"]["failed"], 0)
            self.assertEqual(report["failures"], [])
            self.assertAlmostEqual(report["mass_summary"]["assembly_error_g"], 0.0, places=4)
            self.assertAlmostEqual(report["mass_summary"]["assembly_error_pct"], 0.0, places=4)

            md = out_md.read_text(encoding="utf-8")
            self.assertIn("**`PASS`**", md)
            self.assertIn("Dimensional CTQ Correlation (mm)", md)
            self.assertIn("Bolt-Pattern True-Position Correlation (mm)", md)
            self.assertIn("Mass Correlation (g)", md)

    def test_synthetic_exact_tolerance_boundaries_pass(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        # For circular true-position zones (⌖ Ø0.10 | A), placing X at ±0.05 with Y at nominal
        # sits exactly on the Ø0.10 mm boundary circle (whereas ±0.05 on BOTH X and Y is Ø0.1414).
        y_nom_overrides = {
            g["y_check_id"]: f"{g['nominal_y_mm']:.6f}" for g in plan["position_groups"]
        }
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-bound-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")
            for mode in ("lower_boundary", "upper_boundary"):
                csv_path = tdp / f"{mode}.csv"
                _write_synthetic_csv(plan, csv_path, mode=mode, overrides=y_nom_overrides)
                report = cmm.correlate_files(plan_path, csv_path)
                self.assertEqual(report["verdict"], "PASS", f"{mode} must pass")
                self.assertEqual(report["counts"]["failed"], 0)
                self.assertEqual(report["position_summary"]["failed"], 0)
                self.assertAlmostEqual(report["dimensional_summary"]["worst_margin_mm"], 0.0, places=6)
                self.assertAlmostEqual(report["position_summary"]["max_true_position_mm"], 0.1, places=6)
                self.assertAlmostEqual(report["position_summary"]["worst_margin_mm"], 0.0, places=6)

    def test_tangential_bolt_hole_displacement_and_opposing_radial_errors_fail(self) -> None:
        """Regression test (Codex P2): moving 1 hole tangentially along the bolt circle by ~2.20 mm
        while preserving its radius R=22.00 mm (or introducing opposing radial errors that cancel
        in an average) must change the plan and fail correlation."""
        # 1. Verify build_inspection_plan reflects a tangential displacement directly in nominals.
        theta = 0.10  # arc length ~2.20 mm on R=22.0 mm bolt circle
        displaced_x = 22.0 * math.cos(theta)
        displaced_y = 22.0 * math.sin(theta)
        self.assertAlmostEqual(math.hypot(displaced_x, displaced_y), 22.0, places=9)

        nominal_inputs = _synthetic_cadio_inputs()
        displaced_inputs = _synthetic_cadio_inputs()
        for body in displaced_inputs["facts_bodies"]:
            if body["id"] == "f35":
                for cyl in body["cylinders"]:
                    if cyl["kind"] == "bore" and abs(cyl["center"][0] - 22.0) < 1e-6:
                        cyl["center"][0] = displaced_x
                        cyl["center"][1] = displaced_y
        std_plan = mfg.build_inspection_plan(**nominal_inputs)
        shifted_plan = mfg.build_inspection_plan(**displaced_inputs)
        std_by_id = {c["check_id"]: c for c in std_plan["checks"]}
        shifted_by_id = {c["check_id"]: c for c in shifted_plan["checks"]}
        self.assertAlmostEqual(shifted_by_id["POS-F35-H1-X"]["nominal"], displaced_x, places=5)
        self.assertAlmostEqual(shifted_by_id["POS-F35-H1-Y"]["nominal"], displaced_y, places=5)
        self.assertNotAlmostEqual(
            shifted_by_id["POS-F35-H1-Y"]["nominal"],
            std_by_id["POS-F35-H1-Y"]["nominal"],
            places=2,
        )

        # 2. Verify physical correlation fails on tangential displacement preserving R=22.00 mm.
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-pos-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            plan_path.write_text(json.dumps(std_plan), encoding="utf-8")

            tangential_csv = tdp / "tangential_fail.csv"
            _write_synthetic_csv(
                std_plan,
                tangential_csv,
                mode="midpoint_pass",
                overrides={
                    "POS-F35-H1-X": f"{displaced_x:.6f}",
                    "POS-F35-H1-Y": f"{displaced_y:.6f}",
                },
            )
            rep_tan = cmm.correlate_files(plan_path, tangential_csv)
            self.assertEqual(rep_tan["verdict"], "FAIL")
            failed_ids = {f["check_id"] for f in rep_tan["failures"]}
            self.assertIn("POS-F35-H1-X", failed_ids)
            self.assertIn("POS-F35-H1-Y", failed_ids)
            self.assertIn("TP-F35-H1", failed_ids)
            tp_h1 = next(p for p in rep_tan["position_results"] if p["position_id"] == "TP-F35-H1")
            self.assertGreater(tp_h1["true_position_mm"], 4.0)

            # 3. Opposing radial errors (+0.08 on H1, -0.08 on H3) cancel in average radius -> MUST FAIL.
            opposing_csv = tdp / "opposing_radial_fail.csv"
            _write_synthetic_csv(
                std_plan,
                opposing_csv,
                mode="midpoint_pass",
                overrides={
                    "POS-F35-H1-X": "22.080000",
                    "POS-F35-H3-X": "-21.920000",
                },
            )
            rep_opp = cmm.correlate_files(plan_path, opposing_csv)
            self.assertEqual(rep_opp["verdict"], "FAIL")
            opp_failed = {f["check_id"] for f in rep_opp["failures"]}
            self.assertTrue({"POS-F35-H1-X", "POS-F35-H3-X", "TP-F35-H1", "TP-F35-H3"} <= opp_failed)

            # 4. Diagonal corner excursion (dx=+0.04, dy=+0.04): both axes pass +/-0.05 box,
            #    yet cylindrical true position 2*hypot(0.04, 0.04) = 0.1131 > 0.1000 mm -> MUST FAIL.
            corner_csv = tdp / "corner_tp_fail.csv"
            _write_synthetic_csv(
                std_plan,
                corner_csv,
                mode="midpoint_pass",
                overrides={
                    "POS-F37-H1-X": "22.040000",
                    "POS-F37-H1-Y": "0.040000",
                },
            )
            rep_corner = cmm.correlate_files(plan_path, corner_csv)
            self.assertEqual(rep_corner["verdict"], "FAIL")
            self.assertEqual(rep_corner["counts"]["failed"], 0)
            self.assertEqual(rep_corner["position_summary"]["failed"], 1)
            self.assertEqual([f["check_id"] for f in rep_corner["failures"]], ["TP-F37-H1"])

    def test_synthetic_out_of_tolerance_dimensional_and_mass_fail(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        checks = {c["check_id"]: c for c in plan["checks"]}
        # Exact CAD nominal 12.000 exceeds ISO 286 g6 upper limit 11.994 by +0.006 mm;
        # assembly mass +4.0% exceeds +/-2.5% tolerance.
        bad_asm_mass = checks["MASS-09"]["nominal"] * 1.04
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-fail-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            csv_path = tdp / "synthetic_fail.csv"
            out_json = tdp / "fail.json"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")
            _write_synthetic_csv(
                plan,
                csv_path,
                mode="midpoint_pass",
                overrides={
                    "CTQ-01": "12.0000",
                    "MASS-09": f"{bad_asm_mass:.4f}",
                },
            )
            rc = cmm.main(
                [
                    "--plan",
                    str(plan_path),
                    "--measurements",
                    str(csv_path),
                    "--out-json",
                    str(out_json),
                ]
            )
            self.assertEqual(rc, 1)
            report = json.loads(out_json.read_text(encoding="utf-8"))
            self.assertEqual(report["verdict"], "FAIL")
            self.assertEqual(report["counts"]["failed"], 2)
            failed_ids = [f["check_id"] for f in report["failures"]]
            self.assertEqual(failed_ids, ["CTQ-01", "MASS-09"])
            self.assertAlmostEqual(report["mass_summary"]["assembly_error_pct"], 4.0, places=2)

    def test_blank_cmm_template_yields_pending_physical_measurements(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-pending-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            csv_path = tdp / "cmm_template.csv"
            out_md = tdp / "pending.md"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")
            mfg.write_cmm_template_csv(plan, csv_path)

            # Default CLI exits 0 for honest pending state, --fail-on-pending exits 3.
            rc_default = cmm.main(
                ["--plan", str(plan_path), "--measurements", str(csv_path), "--out-md", str(out_md)]
            )
            self.assertEqual(rc_default, 0)
            rc_strict = cmm.main(
                [
                    "--plan",
                    str(plan_path),
                    "--measurements",
                    str(csv_path),
                    "--out-json",
                    str(tdp / "strict.json"),
                    "--fail-on-pending",
                ]
            )
            self.assertEqual(rc_strict, 3)

            report = cmm.correlate_files(plan_path, csv_path)
            self.assertEqual(report["verdict"], "PENDING_PHYSICAL_MEASUREMENTS")
            self.assertEqual(report["counts"]["measured"], 0)
            self.assertEqual(report["counts"]["pending"], 59)
            self.assertEqual(report["position_summary"]["pending"], 12)
            self.assertIn("Pending Physical Shop-Floor Measurements", out_md.read_text(encoding="utf-8"))

    def test_fail_takes_precedence_over_pending_on_partial_sheet(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-partial-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            csv_path = tdp / "partial_fail.csv"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")
            # Only CTQ-02 measured (out of tolerance); all other 58 rows blank.
            _write_synthetic_csv(plan, csv_path, mode="blank", overrides={"CTQ-02": "12.5000"})
            report = cmm.correlate_files(plan_path, csv_path)
            self.assertEqual(report["verdict"], "FAIL")
            self.assertEqual(report["counts"]["failed"], 1)
            self.assertEqual(report["counts"]["pending"], 58)

    def test_malformed_csv_inputs_are_rejected_with_exit_2(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-bad-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")

            cases: list[tuple[str, str]] = [
                ("missing_measured_col", "check_id,unit\nCTQ-01,mm\n"),
                ("non_numeric_value", "check_id,measured,unit\nCTQ-01,12.0mm,mm\n"),
                ("nan_value", "check_id,measured,unit\nCTQ-01,NaN,mm\n"),
                ("inf_value", "check_id,measured,unit\nCTQ-01,inf,mm\n"),
                ("duplicate_check_id", "check_id,measured,unit\nCTQ-01,11.99,mm\nCTQ-01,11.99,mm\n"),
                ("unknown_check_id", "check_id,measured,unit\nCTQ-999,10.0,mm\n"),
                ("unit_mismatch_inch", "check_id,measured,measured_unit\nCTQ-01,0.472,in\n"),
                ("unit_mismatch_g_vs_mm", "check_id,measured,measured_unit\nMASS-01,147.8,mm\n"),
                ("negative_mass", "check_id,measured,measured_unit\nMASS-01,-5.0,g\n"),
                ("empty_file", ""),
            ]
            for name, content in cases:
                bad_csv = tdp / f"{name}.csv"
                bad_csv.write_text(content, encoding="utf-8")
                with self.assertRaises(cmm.CorrelationSchemaError, msg=f"case {name} must fail"):
                    cmm.correlate_files(plan_path, bad_csv)
                proc = subprocess.run(
                    [
                        sys.executable,
                        str(Path(cmm.__file__).resolve()),
                        "--plan",
                        str(plan_path),
                        "--measurements",
                        str(bad_csv),
                    ],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(proc.returncode, 2, f"case {name} stderr={proc.stderr}")

    def test_select_cam_faces_finds_top_plane_bolt_holes_and_central_bore(self) -> None:
        """Regression test (Codex P1): CAM face discovery must extract the coaxial central bore
        face and diameter (distinct from the outer boss cylinder) in addition to top plane and
        the 4 M5 bolt holes."""
        faces = [
            {"face_id": 10, "surface": "plane", "normal": [0.0, 0.0, -1.0], "bbox": [[-32, -32, 0], [32, 32, 0]]},
            {"face_id": 11, "surface": "plane", "normal": [0.0, 0.0, 1.0], "bbox": [[-32, -32, 22], [32, 32, 22]]},
            {"face_id": 19, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-32, -32, 0], [32, 32, 22]]},
            {"face_id": 12, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-7, -7, 0], [7, 7, 22]]},
            {"face_id": 13, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[19.4, -2.6, 0], [24.6, 2.6, 22]]},
            {"face_id": 14, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-24.6, -2.6, 0], [-19.4, 2.6, 22]]},
            {"face_id": 15, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-2.6, 19.4, 0], [2.6, 24.6, 22]]},
            {"face_id": 16, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-2.6, -24.6, 0], [2.6, -19.4, 22]]},
        ]
        top_id, z_top, z_bot, bolt_holes, bore_id, bore_d = mfg._select_cam_faces(faces, "f36")
        self.assertEqual(top_id, 11)
        self.assertEqual(z_top, 22.0)
        self.assertEqual(z_bot, 0.0)
        self.assertEqual(bolt_holes, [13, 14, 15, 16])
        self.assertEqual(bore_id, 12)
        self.assertAlmostEqual(bore_d, 14.0, places=4)

        # Missing central bore face must fail closed instead of silently skipping bore machining.
        without_bore = [f for f in faces if f["face_id"] not in (12, 19)]
        with self.assertRaises(RuntimeError):
            mfg._select_cam_faces(without_bore, "f36")

    def test_cnc_gcode_generator_schedules_central_bore_h7_ream_and_breakthrough(self) -> None:
        """Regression test (Codex P1 #1 & #2): _generate_cnc_gcode_for_part must schedule
        central-bore drilling on f35/f36 and pilot + pre-ream + H7 G81 finish ream on f37,
        carry full cutting diameters through z_bot with tool-specific breakthrough overtravel and
        fixture clearance, and fail closed if breakthrough is missing or flute length is exceeded."""
        faces_f37 = [
            {"face_id": 224, "surface": "plane", "normal": [0.0, 0.0, -1.0], "bbox": [[-27, -27, 22], [27, 27, 22]]},
            {"face_id": 226, "surface": "plane", "normal": [0.0, 0.0, 1.0], "bbox": [[-27, -27, 32], [27, 27, 32]]},
            {"face_id": 225, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-27, -27, 22], [27, 27, 32]]},
            {"face_id": 227, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-6.1, -6.1, 22], [6.1, 6.1, 32]]},
            {"face_id": 228, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[19.4, -2.6, 22], [24.6, 2.6, 32]]},
            {"face_id": 229, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-24.6, -2.6, 22], [-19.4, 2.6, 32]]},
            {"face_id": 230, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-2.6, 19.4, 22], [2.6, 24.6, 32]]},
            {"face_id": 231, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-2.6, -24.6, 22], [2.6, -19.4, 32]]},
        ]
        f37_part = next(p for p in mfg.PARTS if p.part_id == "f37")
        captured_steps: list[dict] = []

        def _fake_run(cadio_bin, allow_paths, steps, scratch_dir, plan_name, *, emit_bore: bool):
            captured_steps.clear()
            captured_steps.extend(steps)
            out_nc = Path(steps[-1]["params"]["path"])
            nc_lines = [
                "%",
                "O0037",
                "(CADIO RS-274 G-CODE)",
                "G21",
                "T1 M06",
                "T2 M06",
                "G98 G83 X-22.000 Y0.000 Z22.000 R37.000 Q4.000 F220.0",
                "G98 G83 X0.000 Y-22.000 Z22.000 R37.000 Q4.000 F220.0",
                "G98 G83 X0.000 Y22.000 Z22.000 R37.000 Q4.000 F220.0",
                "G98 G83 X22.000 Y0.000 Z22.000 R37.000 Q4.000 F220.0",
                "G80",
            ]
            if emit_bore:
                nc_lines.extend([
                    "T3 M06",
                    "G98 G83 X0.000 Y0.000 Z22.000 R37.000 Q4.000 F200.0",
                    "G80",
                    "T4 M06",
                    "G98 G83 X0.000 Y0.000 Z22.000 R37.000 Q4.000 F160.0",
                    "G80",
                    "T5 M06",
                    "G98 G81 X0.000 Y0.000 Z22.000 R37.000 F80.0",
                    "G80",
                ])
            nc_lines.extend(["M05", "M30", "%"])
            text = "\n".join(nc_lines) + "\n"
            out_nc.write_text(text, encoding="ascii")
            op_entries = [
                {
                    "id": f"f{64 + i}",
                    "name": s["params"]["name"],
                    "body_id": "f37",
                    "operation": s["params"]["operation"]["kind"],
                    "passed": True,
                    "gouge_count": 0,
                    "max_gouge_mm": 0.0,
                    "total_cutting_length_mm": 100.0,
                    "estimated_cycle_time_sec": 10.0,
                }
                for i, s in enumerate(s for s in steps if s["id"] == "doc.generate_toolpath")
            ]
            step_results = [{"ok": True, "result": {}} for _ in steps]
            step_results[-2] = {"ok": True, "result": {"verified_count": len(op_entries), "all_passed": True, "entries": op_entries}}
            step_results[-1] = {"ok": True, "result": {"program_number": 37, "unit": "mm", "line_count": len(nc_lines), "bytes": len(text)}}
            return {"ok": True, "steps": step_results}

        orig_run = mfg.run_cadio_plan
        try:
            with tempfile.TemporaryDirectory(prefix="cadio-cam-unit-") as td:
                tdp = Path(td)
                mfg.run_cadio_plan = lambda **kw: _fake_run(**kw, emit_bore=True)
                nc_path = tdp / "f37.nc"
                summary = mfg._generate_cnc_gcode_for_part(
                    cadio_bin=Path("/bin/true"),
                    source_path=mfg.DEFAULT_SOURCE,
                    configuration="Standard",
                    part=f37_part,
                    faces=faces_f37,
                    out_nc=nc_path,
                    scratch_dir=tdp,
                )
                self.assertEqual(summary["central_bore_face_id"], 227)
                self.assertAlmostEqual(summary["central_bore_diameter_mm"], 12.2, places=4)
                self.assertTrue(summary["h7_finish_ream_included"])
                self.assertTrue(summary["breakthrough_applied"])
                self.assertGreaterEqual(summary["min_fixture_clearance_mm"], 7.0)
                toolpath_steps = [s for s in captured_steps if s["id"] == "doc.generate_toolpath"]
                self.assertEqual(len(toolpath_steps), 6)
                bore_ops = [
                    s for s in toolpath_steps
                    if s["params"]["operation"].get("hole_face_ids") == [227]
                ]
                self.assertEqual(len(bore_ops), 3)
                self.assertNotIn("peck_depth_mm", bore_ops[-1]["params"]["operation"])

                # Verify final G-code carries every tool past z_bot=22.0 by full tip/lead breakthrough.
                nc_text = nc_path.read_text(encoding="ascii")
                self.assertIn("SETUP: MOUNT BILLET ON >=", nc_text)
                self.assertNotIn("Z22.000", nc_text)  # No drill/reamer stops flush at z_bot!
                _, t2_bt = mfg.twist_drill_breakthrough_mm(5.2)
                _, t3_bt = mfg.twist_drill_breakthrough_mm(6.1)
                _, t4_bt = mfg.twist_drill_breakthrough_mm(11.8)
                t5_bt = mfg.reamer_breakthrough_mm()
                self.assertIn(f"Z{22.0 - t2_bt:.3f}", nc_text)
                self.assertIn(f"Z{22.0 - t3_bt:.3f}", nc_text)
                self.assertIn(f"Z{22.0 - t4_bt:.3f}", nc_text)
                self.assertIn(f"Z{22.0 - t5_bt:.3f}", nc_text)

                # Raw G-code stopping flush at z_bot=22.0 must fail breakthrough verification!
                raw_no_bt = (
                    "%\nO0037\nG21\nT4 M06\n"
                    "G98 G83 X0.000 Y0.000 Z22.000 R37.000 Q4.000 F160.0\nM30\n%\n"
                )
                with self.assertRaises(RuntimeError):
                    mfg.verify_through_hole_breakthrough(
                        raw_no_bt,
                        z_bot=22.0,
                        expected_cycles={
                            4: {"cycle": "G83", "count": 1, "min_breakthrough_mm": t4_bt, "central_bore": True}
                        },
                    )

                # Tool whose depth + breakthrough exceeds flute length must fail closed!
                with self.assertRaises(RuntimeError):
                    mfg.apply_through_hole_breakthrough(
                        raw_no_bt,
                        z_top=32.0,
                        z_bot=22.0,
                        tool_breakthroughs={
                            4: {"breakthrough_mm": t4_bt, "flute_length_mm": 12.0}
                        },
                    )

                # Omitting central bore cycles from G-code must fail closed.
                mfg.run_cadio_plan = lambda **kw: _fake_run(**kw, emit_bore=False)
                with self.assertRaises(RuntimeError):
                    mfg._generate_cnc_gcode_for_part(
                        cadio_bin=Path("/bin/true"),
                        source_path=mfg.DEFAULT_SOURCE,
                        configuration="Standard",
                        part=f37_part,
                        faces=faces_f37,
                        out_nc=tdp / "f37_missing_bore.nc",
                        scratch_dir=tdp,
                    )
        finally:
            mfg.run_cadio_plan = orig_run


if __name__ == "__main__":
    unittest.main()

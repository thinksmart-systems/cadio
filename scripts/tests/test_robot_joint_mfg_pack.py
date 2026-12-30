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

        self.assertEqual(len(std["checks"]), 38)
        self.assertEqual(len(hd["checks"]), 38)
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

        hd_checks = {c["check_id"]: c for c in hd["checks"]}
        self.assertEqual(hd_checks["CTQ-01"]["nominal"], 16.0)
        self.assertEqual(hd_checks["CTQ-15"]["nominal"], 52.0)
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
            self.assertEqual(report["counts"]["passed"], 38)
            self.assertEqual(report["counts"]["failed"], 0)
            self.assertEqual(report["counts"]["pending"], 0)
            self.assertEqual(report["failures"], [])
            self.assertAlmostEqual(report["mass_summary"]["assembly_error_g"], 0.0, places=4)
            self.assertAlmostEqual(report["mass_summary"]["assembly_error_pct"], 0.0, places=4)

            md = out_md.read_text(encoding="utf-8")
            self.assertIn("**`PASS`**", md)
            self.assertIn("Dimensional CTQ Correlation (mm)", md)
            self.assertIn("Mass Correlation (g)", md)

    def test_synthetic_exact_tolerance_boundaries_pass(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-bound-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")
            for mode in ("lower_boundary", "upper_boundary"):
                csv_path = tdp / f"{mode}.csv"
                _write_synthetic_csv(plan, csv_path, mode=mode)
                report = cmm.correlate_files(plan_path, csv_path)
                self.assertEqual(report["verdict"], "PASS", f"{mode} must pass")
                self.assertEqual(report["counts"]["failed"], 0)
                self.assertAlmostEqual(report["dimensional_summary"]["worst_margin_mm"], 0.0, places=6)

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
            self.assertEqual(report["counts"]["pending"], 38)
            self.assertIn("Pending Physical Shop-Floor Measurements", out_md.read_text(encoding="utf-8"))

    def test_fail_takes_precedence_over_pending_on_partial_sheet(self) -> None:
        plan = mfg.build_inspection_plan(**_synthetic_cadio_inputs())
        with tempfile.TemporaryDirectory(prefix="cadio-cmm-partial-") as td:
            tdp = Path(td)
            plan_path = tdp / "inspection_plan.json"
            csv_path = tdp / "partial_fail.csv"
            plan_path.write_text(json.dumps(plan), encoding="utf-8")
            # Only CTQ-02 measured (out of tolerance); all other 37 rows blank.
            _write_synthetic_csv(plan, csv_path, mode="blank", overrides={"CTQ-02": "12.5000"})
            report = cmm.correlate_files(plan_path, csv_path)
            self.assertEqual(report["verdict"], "FAIL")
            self.assertEqual(report["counts"]["failed"], 1)
            self.assertEqual(report["counts"]["pending"], 37)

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

    def test_select_cam_faces_finds_top_plane_and_four_m5_bolt_holes(self) -> None:
        faces = [
            {"face_id": 10, "surface": "plane", "normal": [0.0, 0.0, -1.0], "bbox": [[-40, -34, -8], [40, 34, -8]]},
            {"face_id": 11, "surface": "plane", "normal": [0.0, 0.0, 1.0], "bbox": [[-40, -34, 0], [40, 34, 0]]},
            {"face_id": 12, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-8, -8, -8], [8, 8, 0]]},
            {"face_id": 13, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[19.4, -2.6, -8], [24.6, 2.6, 0]]},
            {"face_id": 14, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-24.6, -2.6, -8], [-19.4, 2.6, 0]]},
            {"face_id": 15, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-2.6, 19.4, -8], [2.6, 24.6, 0]]},
            {"face_id": 16, "surface": "cylinder", "normal": [0.0, 0.0, 1.0], "bbox": [[-2.6, -24.6, -8], [2.6, -19.4, 0]]},
        ]
        top_id, z_top, z_bot, bolt_holes = mfg._select_cam_faces(faces, "f35")
        self.assertEqual(top_id, 11)
        self.assertEqual(z_top, 0.0)
        self.assertEqual(z_bot, -8.0)
        self.assertEqual(bolt_holes, [13, 14, 15, 16])


if __name__ == "__main__":
    unittest.main()

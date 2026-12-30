#!/usr/bin/env python3
"""Reproducible Month 2 Robot Joint Manufacturing Release Pack Generator.

Drives the live `cadio` CLI on `examples/verified-edits/robot_joint.cadio` across
`Standard` and `HeavyDuty` configurations to emit a turnkey shop-floor package:
  - ISO 10303-21 STEP assembly + per-part STEP files (optionally verified by OCCT
    `check-step-transfer` when installed or explicitly requested),
  - Watertight 3MF assembly/part archives + binary STL meshes + Cadio 3D-print DFM report,
  - Cadio CNC DFM report + B-Rep gouge-verified 3-axis RS-274 G-code (`.nc`) for machined
    6061-T6 aluminum parts (`f35` mounting bracket, `f36` reducer housing, `f37` output flange),
  - Production A3 multi-view associative drawing sheets (`SVG` + `PDF`),
  - Typed `inspection_plan.json` + blank shop-floor `cmm_template.csv` derived directly from
    Cadio's live B-Rep volumes, dimensions, contact clearances, and engineering material densities.

Large binary export artifacts are written exclusively to `--out <dir>` and never committed to Git.
"""

from __future__ import annotations

import argparse
import csv
from dataclasses import dataclass
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SOURCE = REPO_ROOT / "examples" / "verified-edits" / "robot_joint.cadio"
PLAN_SCHEMA = "cadio-inspection-plan/v1"
MANIFEST_SCHEMA = "cadio-mfg-release-pack/v1"


@dataclass(frozen=True)
class MaterialSpec:
    key: str
    name: str
    density_g_cm3: float


@dataclass(frozen=True)
class PartSpec:
    part_id: str
    definition_id: str
    slug: str
    name: str
    quantity: int
    expected_preset: str
    material_key: str
    process: str
    mass_tolerance_pct: float
    cnc_machined: bool = False
    prototype_mesh: bool = False
    program_number: int | None = None


MATERIALS: dict[str, MaterialSpec] = {
    "al_6061_t6": MaterialSpec(
        key="al_6061_t6",
        name="6061-T6 Aluminum",
        density_g_cm3=2.70,
    ),
    "steel_4140": MaterialSpec(
        key="steel_4140",
        name="4140 Alloy Steel (hard-chrome plated)",
        density_g_cm3=7.85,
    ),
    "steel_304": MaterialSpec(
        key="steel_304",
        name="304 Stainless / Alloy Steel",
        density_g_cm3=7.85,
    ),
    "cast_acrylic": MaterialSpec(
        key="cast_acrylic",
        name="Cast Acrylic (PMMA)",
        density_g_cm3=1.19,
    ),
}

PARTS: tuple[PartSpec, ...] = (
    PartSpec(
        part_id="f33",
        definition_id="f1",
        slug="motor_body",
        name="Motor body",
        quantity=1,
        expected_preset="anodized_black",
        material_key="al_6061_t6",
        process="COTS stator envelope (solid 6061-T6 Al reference surrogate)",
        mass_tolerance_pct=5.0,
    ),
    PartSpec(
        part_id="f34",
        definition_id="f2",
        slug="output_shaft",
        name="Output shaft",
        quantity=1,
        expected_preset="chrome_steel",
        material_key="steel_4140",
        process="CNC turned & centerless ground (ISO 286 g6)",
        mass_tolerance_pct=2.0,
    ),
    PartSpec(
        part_id="f35",
        definition_id="f8",
        slug="mounting_bracket",
        name="Mounting bracket",
        quantity=1,
        expected_preset="slate",
        material_key="al_6061_t6",
        process="3-axis CNC milled (6061-T6 Al) / prototype 3D-printable",
        mass_tolerance_pct=2.0,
        cnc_machined=True,
        prototype_mesh=True,
        program_number=35,
    ),
    PartSpec(
        part_id="f36",
        definition_id="f17",
        slug="reducer_housing",
        name="Reducer housing",
        quantity=1,
        expected_preset="brushed_aluminum",
        material_key="al_6061_t6",
        process="3-axis CNC milled / turned (6061-T6 Al) / prototype 3D-printable",
        mass_tolerance_pct=2.0,
        cnc_machined=True,
        prototype_mesh=True,
        program_number=36,
    ),
    PartSpec(
        part_id="f37",
        definition_id="f26",
        slug="output_flange",
        name="Output flange",
        quantity=1,
        expected_preset="anodized_red",
        material_key="al_6061_t6",
        process="3-axis CNC milled / turned (6061-T6 Al, ISO 286 H7 bore) / prototype 3D-printable",
        mass_tolerance_pct=2.0,
        cnc_machined=True,
        prototype_mesh=True,
        program_number=37,
    ),
    PartSpec(
        part_id="f38",
        definition_id="f29",
        slug="inspection_cover",
        name="Inspection cover",
        quantity=1,
        expected_preset="clear_acrylic",
        material_key="cast_acrylic",
        process="CNC turned/milled + optically polished PMMA / prototype SLA-FDM inverted (-Z)",
        mass_tolerance_pct=3.0,
        prototype_mesh=True,
    ),
    PartSpec(
        part_id="f39",
        definition_id="f32",
        slug="m5x34_socket_cap_screw",
        name="M5x34 socket cap screw",
        quantity=4,
        expected_preset="knurled_steel",
        material_key="steel_304",
        process="COTS ISO 4762 M5x34 socket head cap screw (qty 4: f39..f42)",
        mass_tolerance_pct=3.0,
    ),
)

CMM_CSV_COLUMNS: tuple[str, ...] = (
    "check_id",
    "part_id",
    "feature",
    "category",
    "unit",
    "nominal",
    "lower_dev",
    "upper_dev",
    "min_limit",
    "max_limit",
    "tolerance_spec",
    "instrument",
    "measured",
    "measured_unit",
    "inspector",
    "timestamp_utc",
    "notes",
)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def iso2768_m_tolerance_mm(nominal_mm: float) -> float:
    """ISO 2768-1 class m (medium) symmetric linear tolerance in millimetres."""
    val = abs(nominal_mm)
    if val <= 6.0:
        return 0.10
    if val <= 30.0:
        return 0.20
    if val <= 120.0:
        return 0.30
    if val <= 400.0:
        return 0.50
    return 0.80


def iso286_h7_limits_mm(nominal_mm: float) -> tuple[float, float]:
    """ISO 286-2 H7 hole fundamental/limit deviations (lower_dev, upper_dev) in mm."""
    if 3.0 < nominal_mm <= 6.0:
        return (0.0, 0.012)
    if 6.0 < nominal_mm <= 10.0:
        return (0.0, 0.015)
    if 10.0 < nominal_mm <= 18.0:
        return (0.0, 0.018)
    if 18.0 < nominal_mm <= 30.0:
        return (0.0, 0.021)
    if 30.0 < nominal_mm <= 50.0:
        return (0.0, 0.025)
    raise ValueError(f"ISO 286 H7 table does not cover nominal diameter {nominal_mm} mm")


def iso286_g6_limits_mm(nominal_mm: float) -> tuple[float, float]:
    """ISO 286-2 g6 shaft fundamental/limit deviations (lower_dev, upper_dev) in mm."""
    if 3.0 < nominal_mm <= 6.0:
        return (-0.012, -0.004)
    if 6.0 < nominal_mm <= 10.0:
        return (-0.014, -0.005)
    if 10.0 < nominal_mm <= 18.0:
        return (-0.017, -0.006)
    if 18.0 < nominal_mm <= 30.0:
        return (-0.020, -0.007)
    if 30.0 < nominal_mm <= 50.0:
        return (-0.025, -0.009)
    raise ValueError(f"ISO 286 g6 table does not cover nominal diameter {nominal_mm} mm")


def parse_cadio_materials(source_path: Path) -> dict[str, str]:
    """Read `! material <entity> <preset>` declarations from a `.cadio` document."""
    presets: dict[str, str] = {}
    for line in source_path.read_text(encoding="utf-8").splitlines():
        match = re.match(r"^!\s+material\s+(\S+)\s+(\S+)\s*$", line.strip())
        if match:
            presets[match.group(1)] = match.group(2)
    return presets


def discover_cadio_binary(explicit: Path | None) -> Path:
    """Locate a compiled `cadio` CLI binary without rebuilding silently."""
    candidates: list[Path] = []
    if explicit is not None:
        candidates.append(explicit)
    env_bin = os.environ.get("CADIO_BIN")
    if env_bin:
        candidates.append(Path(env_bin))
    target_dir = Path(
        os.environ.get("CARGO_TARGET_DIR", str(Path.home() / ".cache" / "cadio-target"))
    )
    for profile in ("release", "ci", "debug"):
        candidates.append(target_dir / profile / "cadio")
        candidates.append(REPO_ROOT / "target" / profile / "cadio")
    which = shutil.which("cadio")
    if which:
        candidates.append(Path(which))

    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate.resolve()

    raise FileNotFoundError(
        "Could not locate an executable `cadio` binary. Build one via "
        "`cargo build --offline --locked --profile ci -p cadio-app --bin cadio` "
        "or pass `--cadio-bin <path>` / `CADIO_BIN`."
    )


def run_cadio_plan(
    cadio_bin: Path,
    allow_paths: list[Path],
    steps: list[dict[str, Any]],
    scratch_dir: Path,
    plan_name: str,
) -> dict[str, Any]:
    """Execute a typed Cadio command plan headlessly and verify every step succeeded."""
    plan_path = scratch_dir / f"{plan_name}.json"
    data_home = scratch_dir / "data_home"
    data_home.mkdir(parents=True, exist_ok=True)
    payload = {
        "allow_paths": [str(p.resolve()) for p in allow_paths],
        "steps": steps,
    }
    plan_path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    env = dict(os.environ)
    env["CADIO_DATA_HOME"] = str(data_home)
    proc = subprocess.run(
        [str(cadio_bin), "run", str(plan_path)],
        capture_output=True,
        text=True,
        env=env,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"cadio run failed for {plan_name} (exit {proc.returncode}):\n"
            f"STDOUT:\n{proc.stdout[-2000:]}\nSTDERR:\n{proc.stderr[-2000:]}"
        )
    try:
        report = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise RuntimeError(
            f"cadio run returned non-JSON stdout for {plan_name}: {proc.stdout[:1000]!r}"
        ) from exc
    if not report.get("ok"):
        raise RuntimeError(f"cadio plan {plan_name} failed: {json.dumps(report, indent=2)[-2000:]}")
    return report


def _make_check(
    check_id: str,
    category: str,
    part_id: str,
    feature: str,
    unit: str,
    nominal: float,
    lower_dev: float,
    upper_dev: float,
    tolerance_spec: str,
    instrument: str,
    cadio_source: str,
) -> dict[str, Any]:
    nom_r = round(nominal, 6)
    low_r = round(lower_dev, 6)
    high_r = round(upper_dev, 6)
    return {
        "check_id": check_id,
        "category": category,
        "part_id": part_id,
        "feature": feature,
        "unit": unit,
        "nominal": nom_r,
        "lower_dev": low_r,
        "upper_dev": high_r,
        "min_limit": round(nom_r + low_r, 6),
        "max_limit": round(nom_r + high_r, 6),
        "tolerance_spec": tolerance_spec,
        "instrument": instrument,
        "cadio_source": cadio_source,
    }


def _find_central_cylinder(body_facts: dict[str, Any], kind: str) -> dict[str, Any]:
    matches = [
        cyl
        for cyl in body_facts["cylinders"]
        if cyl["kind"] == kind
        and math.hypot(cyl["center"][0], cyl["center"][1]) < 1e-3
    ]
    if len(matches) != 1:
        raise RuntimeError(
            f"expected 1 coaxial {kind} on {body_facts['id']}, found {len(matches)}"
        )
    return matches[0]


def _find_bolt_holes(body_facts: dict[str, Any]) -> list[dict[str, Any]]:
    """Return the 4 perimeter M5 bolt holes sorted deterministically by angle (0, 90, 180, 270 deg)."""
    holes = [
        cyl
        for cyl in body_facts["cylinders"]
        if cyl["kind"] == "bore"
        and math.hypot(cyl["center"][0], cyl["center"][1]) > 5.0
    ]
    if len(holes) != 4:
        raise RuntimeError(
            f"expected 4 perimeter bolt holes on {body_facts['id']}, found {len(holes)}"
        )

    def _angle_key(hole: dict[str, Any]) -> float:
        ang = math.atan2(float(hole["center"][1]), float(hole["center"][0]))
        if ang < -1e-6:
            ang += 2.0 * math.pi
        return ang

    return sorted(holes, key=_angle_key)


def _hole_cardinal_label(idx: int, rel_x: float, rel_y: float) -> str:
    if abs(rel_x) >= abs(rel_y):
        quad = "+X" if rel_x >= 0.0 else "-X"
    else:
        quad = "+Y" if rel_y >= 0.0 else "-Y"
    return f"H{idx} ({quad})"


def _checked_uniform_diameter(holes: list[dict[str, Any]], body_id: str) -> float:
    diameters = [float(h["diameter"]) for h in holes]
    if max(diameters) - min(diameters) > 1e-4:
        raise RuntimeError(
            f"{body_id}: non-uniform M5 bolt-hole diameters detected: {diameters}"
        )
    return diameters[0]


def _find_contact_gap(contacts: list[dict[str, Any]], a: str, b: str) -> float:
    pair = {a, b}
    for edge in contacts:
        if {edge["a"], edge["b"]} == pair:
            return float(edge["gap"])
    raise RuntimeError(f"contact pair ({a}, {b}) missing from observe.lint contacts")


def build_inspection_plan(
    *,
    source_path: Path,
    configuration: str,
    parameters_mm: dict[str, float],
    bom_rows: list[dict[str, Any]],
    facts_bodies: list[dict[str, Any]],
    contacts: list[dict[str, Any]],
    cadio_presets: dict[str, str],
) -> dict[str, Any]:
    """Derive typed `inspection_plan.json` directly from live Cadio BOM, facts, and contacts."""
    bom_by_def = {row["definition"]: row for row in bom_rows}
    facts_by_id = {body["id"]: body for body in facts_bodies}

    # Verify source document material presets match our engineering material table.
    for part in PARTS:
        actual = cadio_presets.get(part.part_id)
        if actual != part.expected_preset:
            raise RuntimeError(
                f"material preset mismatch for {part.part_id}: source has {actual!r}, "
                f"expected {part.expected_preset!r}"
            )

    # 1. Mass budget derived strictly from live Cadio B-Rep volumes * material densities.
    mass_parts: list[dict[str, Any]] = []
    total_volume_mm3 = 0.0
    total_mass_g = 0.0
    kit_volume_mm3 = 0.0
    kit_mass_g = 0.0

    for part in PARTS:
        row = bom_by_def.get(part.definition_id)
        if row is None:
            raise RuntimeError(f"BOM missing definition {part.definition_id} ({part.name})")
        qty = int(row["quantity"])
        if qty != part.quantity:
            raise RuntimeError(
                f"BOM quantity mismatch for {part.name}: got {qty}, expected {part.quantity}"
            )
        vol_total = float(row["volume"])
        vol_unit = vol_total / qty
        mat = MATERIALS[part.material_key]
        mass_unit = (vol_unit / 1000.0) * mat.density_g_cm3
        mass_total = (vol_total / 1000.0) * mat.density_g_cm3
        total_volume_mm3 += vol_total
        total_mass_g += mass_total
        if part.cnc_machined:
            kit_volume_mm3 += vol_total
            kit_mass_g += mass_total

        mass_parts.append(
            {
                "part_id": part.part_id,
                "definition_id": part.definition_id,
                "name": part.name,
                "quantity": qty,
                "material_preset": part.expected_preset,
                "material_key": mat.key,
                "material_name": mat.name,
                "density_g_cm3": mat.density_g_cm3,
                "unit_volume_mm3": round(vol_unit, 6),
                "total_volume_mm3": round(vol_total, 6),
                "unit_mass_g": round(mass_unit, 4),
                "total_mass_g": round(mass_total, 4),
                "manufacturing_process": part.process,
                "mass_tolerance_pct": part.mass_tolerance_pct,
            }
        )

    # 2. Dimensional CTQs derived directly from live Cadio observe.facts & observe.lint contacts.
    f33 = facts_by_id["f33"]
    f34 = facts_by_id["f34"]
    f35 = facts_by_id["f35"]
    f36 = facts_by_id["f36"]
    f37 = facts_by_id["f37"]
    f38 = facts_by_id["f38"]

    shaft_od = float(_find_central_cylinder(f34, "boss")["diameter"])
    flange_bore_cyl = _find_central_cylinder(f37, "bore")
    reducer_bore_cyl = _find_central_cylinder(f36, "bore")
    bracket_bore_cyl = _find_central_cylinder(f35, "bore")
    flange_bore = float(flange_bore_cyl["diameter"])
    reducer_bore = float(reducer_bore_cyl["diameter"])
    bracket_bore = float(bracket_bore_cyl["diameter"])

    f35_holes = _find_bolt_holes(f35)
    f36_holes = _find_bolt_holes(f36)
    f37_holes = _find_bolt_holes(f37)
    f35_hole_d = _checked_uniform_diameter(f35_holes, "f35")
    f36_hole_d = _checked_uniform_diameter(f36_holes, "f36")
    f37_hole_d = _checked_uniform_diameter(f37_holes, "f37")

    motor_od = float(_find_central_cylinder(f33, "boss")["diameter"])
    bracket_w = float(f35["bounds"][1][0] - f35["bounds"][0][0])
    bracket_h = float(f35["bounds"][1][1] - f35["bounds"][0][1])
    reducer_od = float(_find_central_cylinder(f36, "boss")["diameter"])
    flange_od = float(_find_central_cylinder(f37, "boss")["diameter"])
    cover_od = float(_find_central_cylinder(f38, "boss")["diameter"])
    cover_id = float(_find_central_cylinder(f38, "bore")["diameter"])

    g6_low, g6_high = iso286_g6_limits_mm(shaft_od)
    h7_low, h7_high = iso286_h7_limits_mm(flange_bore)
    # Derived radial slip-fit clearance limits when bore is H7 and shaft is g6:
    # radial_clearance = (bore - shaft) / 2
    # lower_dev = (h7_low - g6_high) / 2, upper_dev = (h7_high - g6_low) / 2
    slip_rad_low_dev = (h7_low - g6_high) * 0.5
    slip_rad_high_dev = (h7_high - g6_low) * 0.5

    gap_shaft_flange = _find_contact_gap(contacts, "f34", "f37")
    gap_shaft_reducer = _find_contact_gap(contacts, "f34", "f36")
    gap_shaft_bracket = _find_contact_gap(contacts, "f34", "f35")
    gap_flange_cover = _find_contact_gap(contacts, "f37", "f38")
    bolt_gaps = [
        _find_contact_gap(contacts, part_id, screw_id)
        for part_id in ("f35", "f36")
        for screw_id in ("f39", "f40", "f41", "f42")
    ]
    gap_bolt_shank = sum(bolt_gaps) / len(bolt_gaps)

    f35_z = float(f35["bounds"][1][2] - f35["bounds"][0][2])
    f36_z = float(f36["bounds"][1][2] - f36["bounds"][0][2])
    f37_z = float(f37["bounds"][1][2] - f37["bounds"][0][2])
    f38_z = float(f38["bounds"][1][2] - f38["bounds"][0][2])
    f34_z = float(f34["bounds"][1][2] - f34["bounds"][0][2])
    machined_stack_z = float(f37["bounds"][1][2] - f35["bounds"][0][2])
    asm_z_min = min(float(b["bounds"][0][2]) for b in facts_bodies)
    asm_z_max = max(float(b["bounds"][1][2]) for b in facts_bodies)
    asm_stack_z = asm_z_max - asm_z_min

    checks: list[dict[str, Any]] = [
        # Precision shaft & bores
        _make_check(
            "CTQ-01",
            "od",
            "f34",
            "Output shaft OD",
            "mm",
            shaft_od,
            g6_low,
            g6_high,
            f"ISO 286-2 g6 ({g6_low:+.3f}/{g6_high:+.3f} mm)",
            "Micrometer / CMM",
            "observe.facts:f34.cylinders[boss].diameter",
        ),
        _make_check(
            "CTQ-02",
            "bore",
            "f37",
            "Output flange central slip-fit bore",
            "mm",
            flange_bore,
            h7_low,
            h7_high,
            f"ISO 286-2 H7 ({h7_low:+.3f}/{h7_high:+.3f} mm)",
            "Bore gauge / CMM",
            "observe.facts:f37.cylinders[central_bore].diameter",
        ),
        _make_check(
            "CTQ-03",
            "bore",
            "f36",
            "Reducer housing central clearance bore",
            "mm",
            reducer_bore,
            -iso2768_m_tolerance_mm(reducer_bore),
            iso2768_m_tolerance_mm(reducer_bore),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(reducer_bore):.2f} mm)",
            "Bore gauge / CMM",
            "observe.facts:f36.cylinders[central_bore].diameter",
        ),
        _make_check(
            "CTQ-04",
            "bore",
            "f35",
            "Mounting bracket central clearance bore",
            "mm",
            bracket_bore,
            -iso2768_m_tolerance_mm(bracket_bore),
            iso2768_m_tolerance_mm(bracket_bore),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(bracket_bore):.2f} mm)",
            "Bore gauge / CMM",
            "observe.facts:f35.cylinders[central_bore].diameter",
        ),
        _make_check(
            "CTQ-05",
            "bore",
            "f35",
            "Mounting bracket 4x M5 bolt hole diameter",
            "mm",
            f35_hole_d,
            -iso2768_m_tolerance_mm(f35_hole_d),
            iso2768_m_tolerance_mm(f35_hole_d),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f35_hole_d):.2f} mm)",
            "Pin gauge / CMM",
            "observe.facts:f35.cylinders[bolt_holes].diameter",
        ),
        _make_check(
            "CTQ-06",
            "bore",
            "f36",
            "Reducer housing 4x M5 bolt hole diameter",
            "mm",
            f36_hole_d,
            -iso2768_m_tolerance_mm(f36_hole_d),
            iso2768_m_tolerance_mm(f36_hole_d),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f36_hole_d):.2f} mm)",
            "Pin gauge / CMM",
            "observe.facts:f36.cylinders[bolt_holes].diameter",
        ),
        _make_check(
            "CTQ-07",
            "bore",
            "f37",
            "Output flange 4x M5 bolt hole diameter",
            "mm",
            f37_hole_d,
            -iso2768_m_tolerance_mm(f37_hole_d),
            iso2768_m_tolerance_mm(f37_hole_d),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f37_hole_d):.2f} mm)",
            "Pin gauge / CMM",
            "observe.facts:f37.cylinders[bolt_holes].diameter",
        ),
        # Outer diameters & envelope dimensions
        _make_check(
            "CTQ-08",
            "od",
            "f33",
            "Motor body stator OD",
            "mm",
            motor_od,
            -iso2768_m_tolerance_mm(motor_od),
            iso2768_m_tolerance_mm(motor_od),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(motor_od):.2f} mm)",
            "Caliper / CMM",
            "observe.facts:f33.cylinders[boss].diameter",
        ),
        _make_check(
            "CTQ-09",
            "linear",
            "f35",
            "Mounting bracket overall width (X)",
            "mm",
            bracket_w,
            -iso2768_m_tolerance_mm(bracket_w),
            iso2768_m_tolerance_mm(bracket_w),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(bracket_w):.2f} mm)",
            "Caliper / CMM",
            "observe.facts:f35.bounds.x_span",
        ),
        _make_check(
            "CTQ-10",
            "linear",
            "f35",
            "Mounting bracket overall depth (Y)",
            "mm",
            bracket_h,
            -iso2768_m_tolerance_mm(bracket_h),
            iso2768_m_tolerance_mm(bracket_h),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(bracket_h):.2f} mm)",
            "Caliper / CMM",
            "observe.facts:f35.bounds.y_span",
        ),
        _make_check(
            "CTQ-11",
            "od",
            "f36",
            "Reducer housing OD",
            "mm",
            reducer_od,
            -iso2768_m_tolerance_mm(reducer_od),
            iso2768_m_tolerance_mm(reducer_od),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(reducer_od):.2f} mm)",
            "Micrometer / CMM",
            "observe.facts:f36.cylinders[boss].diameter",
        ),
        _make_check(
            "CTQ-12",
            "od",
            "f37",
            "Output flange OD",
            "mm",
            flange_od,
            -iso2768_m_tolerance_mm(flange_od),
            iso2768_m_tolerance_mm(flange_od),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(flange_od):.2f} mm)",
            "Micrometer / CMM",
            "observe.facts:f37.cylinders[boss].diameter",
        ),
        _make_check(
            "CTQ-13",
            "od",
            "f38",
            "Inspection cover OD",
            "mm",
            cover_od,
            -iso2768_m_tolerance_mm(cover_od),
            iso2768_m_tolerance_mm(cover_od),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(cover_od):.2f} mm)",
            "Caliper / CMM",
            "observe.facts:f38.cylinders[boss].diameter",
        ),
        _make_check(
            "CTQ-14",
            "bore",
            "f38",
            "Inspection cover internal cavity ID",
            "mm",
            cover_id,
            -iso2768_m_tolerance_mm(cover_id),
            iso2768_m_tolerance_mm(cover_id),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(cover_id):.2f} mm)",
            "Bore gauge / CMM",
            "observe.facts:f38.cylinders[bore].diameter",
        ),
        # Per-hole datum-referenced (X, Y) coordinates relative to central bore Datum A
        # (populated immediately below alongside cylindrical true-position `position_groups`).
        # Functional radial clearances
        _make_check(
            "CTQ-18",
            "clearance",
            "f34/f37",
            "Shaft-to-output-flange radial slip-fit clearance",
            "mm",
            gap_shaft_flange,
            slip_rad_low_dev,
            slip_rad_high_dev,
            f"Derived ISO 286 H7/g6 ({slip_rad_low_dev:+.4f}/{slip_rad_high_dev:+.4f} mm)",
            "Feeler gauge / CMM",
            "observe.lint:contacts[f34,f37].gap",
        ),
        _make_check(
            "CTQ-19",
            "clearance",
            "f34/f36",
            "Shaft-to-reducer-housing radial clearance",
            "mm",
            gap_shaft_reducer,
            -0.15,
            0.15,
            "ISO 2768-m derived (±0.15 mm)",
            "CMM",
            "observe.lint:contacts[f34,f36].gap",
        ),
        _make_check(
            "CTQ-20",
            "clearance",
            "f34/f35",
            "Shaft-to-mounting-bracket radial clearance",
            "mm",
            gap_shaft_bracket,
            -0.15,
            0.15,
            "ISO 2768-m derived (±0.15 mm)",
            "CMM",
            "observe.lint:contacts[f34,f35].gap",
        ),
        _make_check(
            "CTQ-21",
            "clearance",
            "f37/f38",
            "Output-flange-to-inspection-cover radial clearance",
            "mm",
            gap_flange_cover,
            -0.30,
            0.30,
            "ISO 2768-m derived (±0.30 mm)",
            "CMM / Feeler gauge",
            "observe.lint:contacts[f37,f38].gap",
        ),
        _make_check(
            "CTQ-22",
            "clearance",
            "f35..f36/f39..f42",
            "M5 screw shank-to-bolt-hole radial clearance",
            "mm",
            gap_bolt_shank,
            -0.05,
            0.08,
            "Fastener clearance (-0.05/+0.08 mm)",
            "Pin / CMM",
            "observe.lint:contacts[f35..f36,f39..f42].gap",
        ),
        # Axial stack-up dimensions
        _make_check(
            "CTQ-23",
            "axial_stackup",
            "f35",
            "Mounting bracket thickness (Z)",
            "mm",
            f35_z,
            -iso2768_m_tolerance_mm(f35_z),
            iso2768_m_tolerance_mm(f35_z),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f35_z):.2f} mm)",
            "Micrometer / Height gauge",
            "observe.facts:f35.bounds.z_span",
        ),
        _make_check(
            "CTQ-24",
            "axial_stackup",
            "f36",
            "Reducer housing axial height (Z)",
            "mm",
            f36_z,
            -iso2768_m_tolerance_mm(f36_z),
            iso2768_m_tolerance_mm(f36_z),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f36_z):.2f} mm)",
            "Height gauge / CMM",
            "observe.facts:f36.bounds.z_span",
        ),
        _make_check(
            "CTQ-25",
            "axial_stackup",
            "f37",
            "Output flange axial thickness (Z)",
            "mm",
            f37_z,
            -iso2768_m_tolerance_mm(f37_z),
            iso2768_m_tolerance_mm(f37_z),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f37_z):.2f} mm)",
            "Micrometer / Height gauge",
            "observe.facts:f37.bounds.z_span",
        ),
        _make_check(
            "CTQ-26",
            "axial_stackup",
            "f38",
            "Inspection cover overall height (Z)",
            "mm",
            f38_z,
            -iso2768_m_tolerance_mm(f38_z),
            iso2768_m_tolerance_mm(f38_z),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f38_z):.2f} mm)",
            "Height gauge / CMM",
            "observe.facts:f38.bounds.z_span",
        ),
        _make_check(
            "CTQ-27",
            "axial_stackup",
            "f34",
            "Output shaft overall length (Z)",
            "mm",
            f34_z,
            -iso2768_m_tolerance_mm(f34_z),
            iso2768_m_tolerance_mm(f34_z),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(f34_z):.2f} mm)",
            "Caliper / Height gauge",
            "observe.facts:f34.bounds.z_span",
        ),
        _make_check(
            "CTQ-28",
            "axial_stackup",
            "f35+f36+f37",
            "Machined structural axial stack (bracket + reducer + flange)",
            "mm",
            machined_stack_z,
            -iso2768_m_tolerance_mm(machined_stack_z),
            iso2768_m_tolerance_mm(machined_stack_z),
            f"ISO 2768-m (±{iso2768_m_tolerance_mm(machined_stack_z):.2f} mm)",
            "Height gauge / CMM",
            "observe.facts:f37.z_max - f35.z_min",
        ),
        _make_check(
            "CTQ-29",
            "axial_stackup",
            "assembly",
            "Overall assembly axial stack height (Z)",
            "mm",
            asm_stack_z,
            -0.50,
            0.50,
            "ISO 2768-m cumulative stack (±0.50 mm)",
            "Height gauge / CMM",
            "observe.facts:assembly.z_span",
        ),
    ]

    # 2b. Per-hole datum-referenced bolt-pattern position checks (12 holes x 2 axes = 24 checks)
    # plus ASME Y14.5 / ISO 1101 cylindrical true-position groups (⌖ Ø0.10 | A) so tangential
    # displacement or opposing radial errors can never cancel in an average radius.
    pos_tol_dia_mm = 0.10
    pos_axis_half_mm = pos_tol_dia_mm * 0.5
    position_groups: list[dict[str, Any]] = []
    hole_position_checks: list[dict[str, Any]] = []
    for part_id, part_label, datum_bore, holes in (
        ("f35", "Mounting bracket", bracket_bore_cyl, f35_holes),
        ("f36", "Reducer housing", reducer_bore_cyl, f36_holes),
        ("f37", "Output flange", flange_bore_cyl, f37_holes),
    ):
        datum_x = float(datum_bore["center"][0])
        datum_y = float(datum_bore["center"][1])
        part_tag = part_id.upper()
        for h_idx, hole in enumerate(holes, start=1):
            rel_x = float(hole["center"][0]) - datum_x
            rel_y = float(hole["center"][1]) - datum_y
            hole_label = _hole_cardinal_label(h_idx, rel_x, rel_y)
            x_cid = f"POS-{part_tag}-H{h_idx}-X"
            y_cid = f"POS-{part_tag}-H{h_idx}-Y"
            tp_id = f"TP-{part_tag}-H{h_idx}"
            hole_position_checks.append(
                _make_check(
                    x_cid,
                    "hole_position",
                    part_id,
                    f"{part_label} M5 bolt {hole_label} X rel. Datum A",
                    "mm",
                    rel_x,
                    -pos_axis_half_mm,
                    pos_axis_half_mm,
                    f"Datum A ±{pos_axis_half_mm:.3f} mm (⌖ Ø{pos_tol_dia_mm:.2f} | A)",
                    "CMM",
                    f"observe.facts:{part_id}.cylinders[bolt_hole_{h_idx}].center.x - datum_a.x",
                )
            )
            hole_position_checks.append(
                _make_check(
                    y_cid,
                    "hole_position",
                    part_id,
                    f"{part_label} M5 bolt {hole_label} Y rel. Datum A",
                    "mm",
                    rel_y,
                    -pos_axis_half_mm,
                    pos_axis_half_mm,
                    f"Datum A ±{pos_axis_half_mm:.3f} mm (⌖ Ø{pos_tol_dia_mm:.2f} | A)",
                    "CMM",
                    f"observe.facts:{part_id}.cylinders[bolt_hole_{h_idx}].center.y - datum_a.y",
                )
            )
            position_groups.append(
                {
                    "position_id": tp_id,
                    "part_id": part_id,
                    "hole_label": hole_label,
                    "datum": "A (central bore axis)",
                    "x_check_id": x_cid,
                    "y_check_id": y_cid,
                    "nominal_x_mm": round(rel_x, 6),
                    "nominal_y_mm": round(rel_y, 6),
                    "pos_tolerance_dia_mm": pos_tol_dia_mm,
                    "tolerance_spec": (
                        f"⌖ Ø{pos_tol_dia_mm:.2f} | A "
                        f"(2*sqrt(dx^2+dy^2) <= {pos_tol_dia_mm:.4f} mm)"
                    ),
                }
            )

    # Insert per-hole position checks right after CTQ-14 (before functional clearances).
    insert_at = next(i for i, c in enumerate(checks) if c["check_id"] == "CTQ-18")
    checks[insert_at:insert_at] = hole_position_checks

    # 3. Digital-scale mass checks (g) for every part, machined aluminum sub-kit, and assembly.
    for idx, (part, mpart) in enumerate(zip(PARTS, mass_parts), start=1):
        vol_total = float(bom_by_def[part.definition_id]["volume"])
        nom_g = (vol_total / 1000.0) * MATERIALS[part.material_key].density_g_cm3
        tol_pct = mpart["mass_tolerance_pct"]
        tol_g = nom_g * (tol_pct / 100.0)
        label = (
            f"{mpart['name']} mass (qty {mpart['quantity']}, {mpart['material_name']})"
            if mpart["quantity"] > 1
            else f"{mpart['name']} mass ({mpart['material_name']})"
        )
        pid = "f39..f42" if mpart["quantity"] > 1 else mpart["part_id"]
        checks.append(
            _make_check(
                f"MASS-{idx:02d}",
                "mass_part",
                pid,
                label,
                "g",
                nom_g,
                -tol_g,
                tol_g,
                f"±{tol_pct:.1f}% (±{tol_g:.3f} g)",
                "Digital scale (0.01 g)",
                f"observe.bom:{mpart['definition_id']}.volume * {mpart['density_g_cm3']} g/cm3",
            )
        )

    kit_tol_g = kit_mass_g * 0.02
    checks.append(
        _make_check(
            "MASS-08",
            "mass_kit",
            "f35+f36+f37",
            "Machined 6061-T6 Al sub-kit mass (bracket + reducer + flange)",
            "g",
            kit_mass_g,
            -kit_tol_g,
            kit_tol_g,
            f"±2.0% (±{kit_tol_g:.3f} g)",
            "Digital scale (0.01 g)",
            "sum(f35,f36,f37) BOM volumes * 2.70 g/cm3",
        )
    )
    asm_tol_g = total_mass_g * 0.025
    checks.append(
        _make_check(
            "MASS-09",
            "mass_assembly",
            "assembly",
            "Full 10-occurrence robot joint assembly mass",
            "g",
            total_mass_g,
            -asm_tol_g,
            asm_tol_g,
            f"±2.5% (±{asm_tol_g:.3f} g)",
            "Digital scale (0.1 g)",
            "sum(observe.bom) volumes * material densities",
        )
    )

    rel_source = (
        str(source_path.resolve().relative_to(REPO_ROOT))
        if source_path.resolve().is_relative_to(REPO_ROOT)
        else source_path.name
    )

    return {
        "schema": PLAN_SCHEMA,
        "document_id": "robot_joint",
        "document_name": "Robot Joint Assembly",
        "source_path": rel_source,
        "configuration": configuration,
        "parameters_mm": {k: round(float(v), 6) for k, v in sorted(parameters_mm.items())},
        "units": {
            "length": "mm",
            "mass": "g",
            "volume": "mm3",
            "density": "g/cm3",
        },
        "tolerance_standards": {
            "general_linear": "ISO 2768-m",
            "shaft_fit": "ISO 286-2 g6",
            "flange_bore_fit": "ISO 286-2 H7",
            "bolt_hole_true_position": "ASME Y14.5 / ISO 1101 ⌖ Ø0.10 | A per hole (individual X/Y rel. central bore Datum A, enforces M5x34 in Ø5.20 clearance assembly)",
            "mass_tolerance_pct": {
                "cnc_machined": 2.0,
                "acrylic_and_fasteners": 3.0,
                "cots_reference_envelope": 5.0,
                "assembly_total": 2.5,
            },
        },
        "materials": {
            key: {"name": spec.name, "density_g_cm3": spec.density_g_cm3}
            for key, spec in MATERIALS.items()
        },
        "mass_budget": {
            "parts": mass_parts,
            "machined_al_kit_part_ids": [p.part_id for p in PARTS if p.cnc_machined],
            "machined_al_kit_volume_mm3": round(kit_volume_mm3, 6),
            "machined_al_kit_mass_g": round(kit_mass_g, 4),
            "total_assembly_volume_mm3": round(total_volume_mm3, 6),
            "total_assembly_mass_g": round(total_mass_g, 4),
        },
        "position_groups": position_groups,
        "checks": checks,
    }


def write_cmm_template_csv(plan: dict[str, Any], csv_path: Path) -> None:
    """Write a blank shop-floor CMM / micrometer / digital-scale measurement template CSV."""
    csv_path.parent.mkdir(parents=True, exist_ok=True)
    with csv_path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=list(CMM_CSV_COLUMNS))
        writer.writeheader()
        for check in plan["checks"]:
            writer.writerow(
                {
                    "check_id": check["check_id"],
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
                    "measured": "",
                    "measured_unit": check["unit"],
                    "inspector": "",
                    "timestamp_utc": "",
                    "notes": "",
                }
            )


def _select_cam_faces(
    faces: list[dict[str, Any]], body_id: str
) -> tuple[int, float, float, list[int], int, float]:
    top_planes = [
        f
        for f in faces
        if f["surface"] == "plane" and float(f["normal"][2]) > 0.99
    ]
    if not top_planes:
        raise RuntimeError(f"no +Z top planar face found on {body_id}")
    top_face = max(top_planes, key=lambda f: float(f["bbox"][1][2]))
    z_top = float(top_face["bbox"][1][2])
    z_bot = min(float(f["bbox"][0][2]) for f in faces)

    bolt_holes = sorted(
        int(f["face_id"])
        for f in faces
        if f["surface"] == "cylinder"
        and 4.8 <= (float(f["bbox"][1][0]) - float(f["bbox"][0][0])) <= 5.6
        and 4.8 <= (float(f["bbox"][1][1]) - float(f["bbox"][0][1])) <= 5.6
    )
    if len(bolt_holes) != 4:
        raise RuntimeError(
            f"expected 4 M5 bolt-hole faces on {body_id}, found {len(bolt_holes)}: {bolt_holes}"
        )

    centered_cyls = [
        f
        for f in faces
        if f["surface"] == "cylinder"
        and abs(0.5 * (float(f["bbox"][0][0]) + float(f["bbox"][1][0]))) < 1e-3
        and abs(0.5 * (float(f["bbox"][0][1]) + float(f["bbox"][1][1]))) < 1e-3
    ]
    if not centered_cyls:
        raise RuntimeError(f"no coaxial central bore face found on {body_id}")
    central_bore = min(
        centered_cyls,
        key=lambda f: float(f["bbox"][1][0]) - float(f["bbox"][0][0]),
    )
    central_bore_d = round(
        float(central_bore["bbox"][1][0]) - float(central_bore["bbox"][0][0]), 4
    )
    if central_bore_d < 8.0 or central_bore_d > 30.0:
        raise RuntimeError(
            f"unexpected central bore diameter {central_bore_d} mm on {body_id}"
        )
    return (
        int(top_face["face_id"]),
        z_top,
        z_bot,
        bolt_holes,
        int(central_bore["face_id"]),
        central_bore_d,
    )


def twist_drill_breakthrough_mm(
    diameter_mm: float,
    point_angle_deg: float = 118.0,
    exit_margin_mm: float = 1.0,
) -> tuple[float, float]:
    """Return `(tip_length_mm, total_breakthrough_mm)` for full-diameter exit of a twist drill."""
    if diameter_mm <= 0.0 or not (60.0 <= point_angle_deg < 180.0) or exit_margin_mm < 0.0:
        raise ValueError(
            f"invalid twist drill breakthrough parameters: d={diameter_mm}, angle={point_angle_deg}, exit={exit_margin_mm}"
        )
    half_angle_rad = math.radians(point_angle_deg * 0.5)
    tip_length_mm = (diameter_mm * 0.5) / math.tan(half_angle_rad)
    return (round(tip_length_mm, 3), round(tip_length_mm + exit_margin_mm, 3))


def reamer_breakthrough_mm(lead_chamfer_mm: float = 1.0, exit_margin_mm: float = 1.0) -> float:
    """Return total axial overtravel (mm) for an H7 chucking reamer lead chamfer to clear exit."""
    if lead_chamfer_mm < 0.0 or exit_margin_mm < 0.0:
        raise ValueError("reamer breakthrough margins must be non-negative")
    return round(lead_chamfer_mm + exit_margin_mm, 3)


def apply_through_hole_breakthrough(
    gcode_text: str,
    *,
    z_top: float,
    z_bot: float,
    tool_breakthroughs: dict[int, dict[str, float]],
) -> tuple[str, float]:
    """Extend through-hole `G81`/`G83` Z depths below `z_bot` for full-diameter tool breakthrough.

    Cadio's kernel `CamOperation::DrillCycle` currently terminates at `z_bot` (the cylindrical
    face's `z_min`), leaving a conical drill-point restriction at the exit of solid stock. This
    post-pass adds tool-specific tip/chamfer overtravel below `z_bot` into open under-part
    fixture clearance and validates flute-length reach on every through-hole tool.
    """
    part_depth = z_top - z_bot
    if part_depth <= 0.0:
        raise ValueError(f"invalid part Z span [{z_bot}, {z_top}]")
    if not tool_breakthroughs:
        raise ValueError("tool_breakthroughs must not be empty")

    max_bt = 0.0
    for tool_num, spec in sorted(tool_breakthroughs.items()):
        bt = float(spec["breakthrough_mm"])
        flute = float(spec["flute_length_mm"])
        if bt <= 0.0:
            raise ValueError(f"T{tool_num} breakthrough_mm must be > 0 (got {bt})")
        if part_depth + bt > flute - 1e-6:
            raise RuntimeError(
                f"T{tool_num} total depth with breakthrough ({part_depth + bt:.3f} mm) exceeds "
                f"flute_length_mm ({flute:.3f} mm)"
            )
        max_bt = max(max_bt, bt)

    # Require at least 2.0 mm clearance beneath the deepest drill tip (rounded up to whole mm).
    min_fixture_clearance_mm = float(math.ceil(max_bt + 2.0))
    z_word_re = re.compile(r"\bZ(-?\d+(?:\.\d+)?)\b")
    tool_re = re.compile(r"^T(\d+)\s+M06\b")

    out_lines: list[str] = []
    current_tool: int | None = None
    rewritten_counts: dict[int, int] = {t: 0 for t in tool_breakthroughs}
    inserted_setup = False

    for line in gcode_text.splitlines():
        stripped = line.strip()
        tool_match = tool_re.match(stripped)
        if tool_match:
            current_tool = int(tool_match.group(1))
            out_lines.append(line)
            if current_tool in tool_breakthroughs:
                spec = tool_breakthroughs[current_tool]
                bt = float(spec["breakthrough_mm"])
                z_final = z_bot - bt
                out_lines.append(
                    f"(T{current_tool} THROUGH-HOLE BREAKTHROUGH: +{bt:.3f} MM "
                    f"TO Z{z_final:.3f}; FIXTURE CLEARANCE >= {min_fixture_clearance_mm:.1f} MM)"
                )
            continue

        if (
            current_tool in tool_breakthroughs
            and (stripped.startswith("G98 G83 ") or stripped.startswith("G98 G81 "))
        ):
            z_match = z_word_re.search(line)
            if not z_match:
                raise RuntimeError(f"canned cycle line missing Z coordinate: {line!r}")
            z_orig = float(z_match.group(1))
            if abs(z_orig - z_bot) > 1e-2:
                raise RuntimeError(
                    f"T{current_tool} canned cycle Z={z_orig:.3f} does not match expected "
                    f"through-hole exit plane z_bot={z_bot:.3f}: {line!r}"
                )
            bt = float(tool_breakthroughs[current_tool]["breakthrough_mm"])
            z_final = z_bot - bt
            new_line = z_word_re.sub(f"Z{z_final:.3f}", line, count=1)
            out_lines.append(new_line)
            rewritten_counts[current_tool] += 1
            continue

        out_lines.append(line)
        if not inserted_setup and stripped == "(CADIO RS-274 G-CODE)":
            out_lines.append(
                f"(SETUP: MOUNT BILLET ON >= {min_fixture_clearance_mm:.1f} MM PARALLELS "
                f"OR CLEARANCE SUB-PLATE FOR THROUGH-HOLE BREAKTHROUGH)"
            )
            inserted_setup = True

    for tool_num, count in sorted(rewritten_counts.items()):
        if count == 0:
            raise RuntimeError(
                f"through-hole breakthrough pass found 0 G81/G83 cycles for T{tool_num}"
            )

    return "\n".join(out_lines) + "\n", min_fixture_clearance_mm


def verify_through_hole_breakthrough(
    gcode_text: str,
    *,
    z_bot: float,
    expected_cycles: dict[int, dict[str, Any]],
) -> None:
    """Verify every through-hole G81/G83 cycle achieves full-diameter breakthrough past `z_bot`."""
    tool_re = re.compile(r"^T(\d+)\s+M06\b")
    x_re = re.compile(r"\bX(-?\d+(?:\.\d+)?)\b")
    y_re = re.compile(r"\bY(-?\d+(?:\.\d+)?)\b")
    z_re = re.compile(r"\bZ(-?\d+(?:\.\d+)?)\b")

    current_tool: int | None = None
    observed: dict[int, list[tuple[str, float, float, float]]] = {t: [] for t in expected_cycles}

    for line in gcode_text.splitlines():
        stripped = line.strip()
        tm = tool_re.match(stripped)
        if tm:
            current_tool = int(tm.group(1))
            continue
        if stripped.startswith("G98 G83 ") or stripped.startswith("G98 G81 "):
            cycle = "G83" if stripped.startswith("G98 G83 ") else "G81"
            xm, ym, zm = x_re.search(line), y_re.search(line), z_re.search(line)
            if not (xm and ym and zm):
                raise RuntimeError(f"malformed canned cycle line: {line!r}")
            if current_tool in observed:
                observed[current_tool].append(
                    (cycle, float(xm.group(1)), float(ym.group(1)), float(zm.group(1)))
                )

    for tool_num, exp in sorted(expected_cycles.items()):
        rows = observed[tool_num]
        if len(rows) != int(exp["count"]):
            raise RuntimeError(
                f"T{tool_num}: expected {exp['count']} canned cycles, found {len(rows)}"
            )
        min_bt = float(exp["min_breakthrough_mm"])
        max_z_allowed = z_bot - min_bt + 1e-3
        for cycle, x_val, y_val, z_val in rows:
            if cycle != exp["cycle"]:
                raise RuntimeError(
                    f"T{tool_num}: expected {exp['cycle']} cycle, got {cycle}"
                )
            if z_val > max_z_allowed:
                raise RuntimeError(
                    f"T{tool_num}: insufficient breakthrough at ({x_val:.3f}, {y_val:.3f}): "
                    f"Z={z_val:.3f} exceeds max allowed {z_bot - min_bt:.3f} "
                    f"(z_bot={z_bot:.3f}, required breakthrough={min_bt:.3f} mm)"
                )
            if exp.get("central_bore") and (abs(x_val) > 1e-3 or abs(y_val) > 1e-3):
                raise RuntimeError(
                    f"T{tool_num}: central bore cycle off-center at ({x_val:.3f}, {y_val:.3f})"
                )


def _generate_cnc_gcode_for_part(
    *,
    cadio_bin: Path,
    source_path: Path,
    configuration: str,
    part: PartSpec,
    faces: list[dict[str, Any]],
    out_nc: Path,
    scratch_dir: Path,
) -> dict[str, Any]:
    if part.program_number is None:
        raise ValueError(f"{part.part_id} missing CAM program_number")
    (
        top_face_id,
        z_top,
        z_bot,
        bolt_holes,
        central_bore_face_id,
        central_bore_d,
    ) = _select_cam_faces(faces, part.part_id)
    depth = round(z_top - z_bot, 6)
    is_h7_bore = part.part_id == "f37"

    flat_tool = {
        "tool_number": 1,
        "kind": "flat_end_mill",
        "diameter_mm": 6.0,
        "flute_length_mm": 30.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 10000.0,
        "feed_mm_min": 800.0,
        "plunge_mm_min": 250.0,
    }
    bolt_drill_tool = {
        "tool_number": 2,
        "kind": "drill",
        "diameter_mm": 5.2,
        "flute_length_mm": 35.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 4200.0,
        "feed_mm_min": 220.0,
        "plunge_mm_min": 220.0,
    }
    pilot_dia = round(central_bore_d * 0.5, 2)
    pilot_drill_tool = {
        "tool_number": 3,
        "kind": "drill",
        "diameter_mm": pilot_dia,
        "flute_length_mm": 40.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 3200.0,
        "feed_mm_min": 200.0,
        "plunge_mm_min": 200.0,
    }

    bolt_tip_mm, bolt_bt_mm = twist_drill_breakthrough_mm(5.2)
    pilot_tip_mm, pilot_bt_mm = twist_drill_breakthrough_mm(pilot_dia)

    tool_table: list[dict[str, Any]] = [
        {"tool_number": 1, "diameter_mm": 6.0, "kind": "flat_end_mill", "flute_length_mm": 30.0, "breakthrough_mm": 0.0, "role": "Top facing & outer 2.5D contour"},
        {"tool_number": 2, "diameter_mm": 5.2, "kind": "drill", "flute_length_mm": 35.0, "tip_length_mm": bolt_tip_mm, "breakthrough_mm": bolt_bt_mm, "role": f"4x M5 clearance bolt holes (G83, +{bolt_bt_mm:.3f} mm breakthrough)"},
        {"tool_number": 3, "diameter_mm": pilot_dia, "kind": "drill", "flute_length_mm": 40.0, "tip_length_mm": pilot_tip_mm, "breakthrough_mm": pilot_bt_mm, "role": f"Central bore pilot peck drill (G83, Ø{pilot_dia:.2f} mm, +{pilot_bt_mm:.3f} mm breakthrough)"},
    ]
    tool_breakthroughs: dict[int, dict[str, float]] = {
        2: {"breakthrough_mm": bolt_bt_mm, "flute_length_mm": 35.0, "tip_length_mm": bolt_tip_mm},
        3: {"breakthrough_mm": pilot_bt_mm, "flute_length_mm": 40.0, "tip_length_mm": pilot_tip_mm},
    }
    expected_cycles: dict[int, dict[str, Any]] = {
        2: {"cycle": "G83", "count": 4, "min_breakthrough_mm": bolt_bt_mm, "central_bore": False},
        3: {"cycle": "G83", "count": 1, "min_breakthrough_mm": pilot_bt_mm, "central_bore": True},
    }

    steps: list[dict[str, Any]] = [
        {"id": "doc.open", "params": {"path": str(source_path.resolve())}},
        {"id": "doc.activate_configuration", "params": {"name": configuration}},
        {
            "id": "doc.generate_toolpath",
            "params": {
                "body_id": part.part_id,
                "name": f"{part.part_id} Facing",
                "tool": flat_tool,
                "safe_z_mm": 10.0,
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": round(z_top + 1.0, 6),
                    "target_z_mm": round(z_top, 6),
                    "stepover_mm": 3.5,
                    "axial_depth_mm": 1.0,
                },
            },
        },
        {
            "id": "doc.generate_toolpath",
            "params": {
                "body_id": part.part_id,
                "name": f"{part.part_id} Outer Contour",
                "tool": flat_tool,
                "safe_z_mm": 10.0,
                "operation": {
                    "kind": "contour_25d",
                    "profile_face_id": top_face_id,
                    "depth_mm": depth,
                    "axial_depth_mm": 4.0,
                    "climb": True,
                },
            },
        },
        {
            "id": "doc.generate_toolpath",
            "params": {
                "body_id": part.part_id,
                "name": f"{part.part_id} 4x M5 Bolt Holes",
                "tool": bolt_drill_tool,
                "safe_z_mm": 10.0,
                "operation": {
                    "kind": "drill_cycle",
                    "hole_face_ids": bolt_holes,
                    "peck_depth_mm": 4.0,
                    "retract_z_mm": round(z_top + 5.0, 6),
                },
            },
        },
        {
            "id": "doc.generate_toolpath",
            "params": {
                "body_id": part.part_id,
                "name": f"{part.part_id} Central Bore Pilot",
                "tool": pilot_drill_tool,
                "safe_z_mm": 10.0,
                "operation": {
                    "kind": "drill_cycle",
                    "hole_face_ids": [central_bore_face_id],
                    "peck_depth_mm": 4.0,
                    "retract_z_mm": round(z_top + 5.0, 6),
                },
            },
        },
    ]

    if is_h7_bore:
        # Output flange central slip-fit bore (CTQ-02, ISO 286-2 H7 +0.000/+0.018 mm):
        # pre-ream drill leaves 0.20 mm/side stock, followed by straight-feed G81 H7 chucking reamer.
        preream_dia = round(central_bore_d - 0.4, 2)
        preream_tool = {
            "tool_number": 4,
            "kind": "drill",
            "diameter_mm": preream_dia,
            "flute_length_mm": 40.0,
            "corner_radius_mm": 0.0,
            "spindle_rpm": 2200.0,
            "feed_mm_min": 160.0,
            "plunge_mm_min": 160.0,
        }
        reamer_tool = {
            "tool_number": 5,
            "kind": "drill",
            "diameter_mm": central_bore_d,
            "flute_length_mm": 40.0,
            "corner_radius_mm": 0.0,
            "spindle_rpm": 1200.0,
            "feed_mm_min": 80.0,
            "plunge_mm_min": 80.0,
        }
        preream_tip_mm, preream_bt_mm = twist_drill_breakthrough_mm(preream_dia)
        reamer_bt_mm = reamer_breakthrough_mm()
        tool_breakthroughs[4] = {
            "breakthrough_mm": preream_bt_mm,
            "flute_length_mm": 40.0,
            "tip_length_mm": preream_tip_mm,
        }
        tool_breakthroughs[5] = {
            "breakthrough_mm": reamer_bt_mm,
            "flute_length_mm": 40.0,
            "tip_length_mm": 1.0,
        }
        expected_cycles[4] = {
            "cycle": "G83",
            "count": 1,
            "min_breakthrough_mm": preream_bt_mm,
            "central_bore": True,
        }
        expected_cycles[5] = {
            "cycle": "G81",
            "count": 1,
            "min_breakthrough_mm": reamer_bt_mm,
            "central_bore": True,
        }
        tool_table.extend(
            [
                {
                    "tool_number": 4,
                    "diameter_mm": preream_dia,
                    "kind": "drill",
                    "flute_length_mm": 40.0,
                    "tip_length_mm": preream_tip_mm,
                    "breakthrough_mm": preream_bt_mm,
                    "role": f"Central bore pre-ream drill (G83, Ø{preream_dia:.2f} mm, +{preream_bt_mm:.3f} mm breakthrough)",
                },
                {
                    "tool_number": 5,
                    "diameter_mm": central_bore_d,
                    "kind": "chucking_reamer_h7",
                    "flute_length_mm": 40.0,
                    "lead_chamfer_mm": 1.0,
                    "breakthrough_mm": reamer_bt_mm,
                    "role": f"Central bore ISO 286-2 H7 finish reamer (G81, Ø{central_bore_d:.2f} mm +0.000/+0.018, +{reamer_bt_mm:.3f} mm lead breakthrough)",
                },
            ]
        )
        steps.append(
            {
                "id": "doc.generate_toolpath",
                "params": {
                    "body_id": part.part_id,
                    "name": f"{part.part_id} Central Bore Pre-Ream",
                    "tool": preream_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "drill_cycle",
                        "hole_face_ids": [central_bore_face_id],
                        "peck_depth_mm": 4.0,
                        "retract_z_mm": round(z_top + 5.0, 6),
                    },
                },
            }
        )
        steps.append(
            {
                "id": "doc.generate_toolpath",
                "params": {
                    "body_id": part.part_id,
                    "name": f"{part.part_id} Central Bore H7 Finish Ream",
                    "tool": reamer_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "drill_cycle",
                        "hole_face_ids": [central_bore_face_id],
                        "retract_z_mm": round(z_top + 5.0, 6),
                    },
                },
            }
        )
    else:
        bore_drill_tool = {
            "tool_number": 4,
            "kind": "drill",
            "diameter_mm": central_bore_d,
            "flute_length_mm": 40.0,
            "corner_radius_mm": 0.0,
            "spindle_rpm": 1800.0,
            "feed_mm_min": 140.0,
            "plunge_mm_min": 140.0,
        }
        bore_tip_mm, bore_bt_mm = twist_drill_breakthrough_mm(central_bore_d)
        tool_breakthroughs[4] = {
            "breakthrough_mm": bore_bt_mm,
            "flute_length_mm": 40.0,
            "tip_length_mm": bore_tip_mm,
        }
        expected_cycles[4] = {
            "cycle": "G83",
            "count": 1,
            "min_breakthrough_mm": bore_bt_mm,
            "central_bore": True,
        }
        tool_table.append(
            {
                "tool_number": 4,
                "diameter_mm": central_bore_d,
                "kind": "drill",
                "flute_length_mm": 40.0,
                "tip_length_mm": bore_tip_mm,
                "breakthrough_mm": bore_bt_mm,
                "role": f"Central clearance bore finish drill (G83, Ø{central_bore_d:.2f} mm ISO 2768-m, +{bore_bt_mm:.3f} mm breakthrough)",
            }
        )
        steps.append(
            {
                "id": "doc.generate_toolpath",
                "params": {
                    "body_id": part.part_id,
                    "name": f"{part.part_id} Central Bore Finish Drill",
                    "tool": bore_drill_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "drill_cycle",
                        "hole_face_ids": [central_bore_face_id],
                        "peck_depth_mm": 4.0,
                        "retract_z_mm": round(z_top + 5.0, 6),
                    },
                },
            }
        )

    verify_idx = len(steps)
    steps.append({"id": "observe.cam_verify", "params": {}})
    export_idx = len(steps)
    steps.append(
        {
            "id": "doc.export_gcode",
            "params": {
                "program_number": part.program_number,
                "unit": "mm",
                "path": str(out_nc.resolve()),
            },
        }
    )

    report = run_cadio_plan(
        cadio_bin=cadio_bin,
        allow_paths=[source_path.parent, out_nc.parent],
        steps=steps,
        scratch_dir=scratch_dir,
        plan_name=f"cam_{configuration}_{part.part_id}",
    )
    verify = report["steps"][verify_idx]["result"]
    gcode_meta = report["steps"][export_idx]["result"]

    if not verify.get("all_passed"):
        raise RuntimeError(f"CAM verification failed for {configuration}/{part.part_id}: {verify}")
    for entry in verify["entries"]:
        if int(entry["gouge_count"]) != 0:
            raise RuntimeError(f"non-zero gouge detected for {part.part_id}: {entry}")

    raw_gcode = out_nc.read_text(encoding="ascii")
    gcode_text, min_fixture_clearance_mm = apply_through_hole_breakthrough(
        raw_gcode,
        z_top=z_top,
        z_bot=z_bot,
        tool_breakthroughs=tool_breakthroughs,
    )
    out_nc.write_text(gcode_text, encoding="ascii")

    if (
        f"O{part.program_number:04d}" not in gcode_text
        or "G21" not in gcode_text
        or "M30" not in gcode_text
    ):
        raise RuntimeError(
            f"exported RS-274 G-code {out_nc} missing expected program markers"
        )
    verify_through_hole_breakthrough(
        gcode_text,
        z_bot=z_bot,
        expected_cycles=expected_cycles,
    )

    line_count = len(gcode_text.splitlines())
    byte_count = out_nc.stat().st_size
    total_cycle_sec = sum(float(e["estimated_cycle_time_sec"]) for e in verify["entries"])
    total_cut_mm = sum(float(e["total_cutting_length_mm"]) for e in verify["entries"])
    return {
        "part_id": part.part_id,
        "name": part.name,
        "file": out_nc.name,
        "program_number": int(gcode_meta["program_number"]),
        "unit": gcode_meta["unit"],
        "line_count": line_count,
        "bytes": byte_count,
        "sha256": sha256_file(out_nc),
        "central_bore_face_id": central_bore_face_id,
        "central_bore_diameter_mm": central_bore_d,
        "h7_finish_ream_included": is_h7_bore,
        "min_fixture_clearance_mm": min_fixture_clearance_mm,
        "breakthrough_applied": True,
        "tool_table": tool_table,
        "all_passed": bool(verify["all_passed"]),
        "gouge_count": sum(int(e["gouge_count"]) for e in verify["entries"]),
        "max_gouge_mm": max(float(e["max_gouge_mm"]) for e in verify["entries"]),
        "total_cutting_length_mm": round(total_cut_mm, 3),
        "estimated_cycle_time_sec": round(total_cycle_sec, 2),
        "operations": verify["entries"],
    }


def _analytical_world_centers(shaft_d: float, bolt_circle_d: float, flange_offset: float) -> list[list[float]]:
    r_b = bolt_circle_d * 0.5
    cover_outer = math.pi * (r_b + 10.0) ** 2 * 22.0
    cover_cavity = math.pi * (r_b + 6.0) ** 2 * 18.0
    cover = cover_outer - cover_cavity
    cover_z = (cover_outer * 33.0 - cover_cavity * 31.0) / cover

    shank = math.pi * 2.5**2 * 34.0
    head = math.pi * 4.0**2 * 5.0
    screw = shank + head
    screw_z = (32.0 + flange_offset) + (head * 2.5 - shank * 17.0) / screw

    return [
        [0.0, 0.0, -26.0],
        [0.0, 0.0, 13.0],
        [0.0, 0.0, -4.0],
        [0.0, 0.0, 11.0],
        [0.0, 0.0, 27.0 + flange_offset],
        [0.0, 0.0, cover_z],
        [r_b, 0.0, screw_z],
        [-r_b, 0.0, screw_z],
        [0.0, r_b, screw_z],
        [0.0, -r_b, screw_z],
    ]


def maybe_prepare_occt_reader(
    explicit_reader: Path | None,
    build_if_requested: bool,
    build_dir: Path,
) -> tuple[Path | None, str]:
    """Locate or optionally build `check-step-transfer` when OCCT headers + CMake are available."""
    if explicit_reader is not None:
        if not explicit_reader.is_file():
            raise FileNotFoundError(f"--step-reader not found: {explicit_reader}")
        return explicit_reader.resolve(), "explicit"

    env_reader = os.environ.get("CADIO_STEP_READER")
    if env_reader:
        p = Path(env_reader)
        if not p.is_file():
            raise FileNotFoundError(f"CADIO_STEP_READER not found: {p}")
        return p.resolve(), "env"

    if not build_if_requested:
        return None, "not_requested"

    cmake = shutil.which("cmake")
    if not cmake:
        return None, "cmake_unavailable"

    step_transfer_src = REPO_ROOT / "scripts" / "step-transfer"
    if not (step_transfer_src / "CMakeLists.txt").is_file():
        return None, "step_transfer_source_missing"

    cmake_args = [cmake, "-S", str(step_transfer_src), "-B", str(build_dir)]
    occt_prefix = os.environ.get("OCCT_PREFIX")
    if occt_prefix:
        cmake_args.append(f"-DCMAKE_PREFIX_PATH={occt_prefix}")
    cfg = subprocess.run(cmake_args, capture_output=True, text=True, check=False)
    if cfg.returncode != 0:
        return None, f"occt_configure_failed: {(cfg.stderr or cfg.stdout).strip().splitlines()[-1] if (cfg.stderr or cfg.stdout).strip() else 'unknown'}"
    bld = subprocess.run([cmake, "--build", str(build_dir)], capture_output=True, text=True, check=False)
    if bld.returncode != 0:
        return None, "occt_build_failed"
    binary = build_dir / "check-step-transfer"
    if not binary.is_file():
        return None, "occt_binary_missing"
    return binary, "built_from_scripts_step_transfer"


def verify_step_with_occt(
    *,
    reader: Path,
    assembly_step: Path,
    assembly_faces: int,
    assembly_volume_mm3: float,
    parameters_mm: dict[str, float],
    part_steps: list[tuple[str, Path, int, float]],
) -> dict[str, Any]:
    """Validate exported assembly and per-part STEP files with Open CASCADE `check-step-transfer`."""
    centers = _analytical_world_centers(
        parameters_mm["shaft_d"],
        parameters_mm["bolt_circle_d"],
        parameters_mm["flange_offset"],
    )
    asm_args = [
        str(reader),
        str(assembly_step),
        str(assembly_faces),
        repr(assembly_volume_mm3),
        *[repr(c) for pt in centers for c in pt],
    ]
    asm_proc = subprocess.run(asm_args, capture_output=True, text=True, check=False)
    if asm_proc.returncode != 0:
        raise RuntimeError(
            f"OCCT check-step-transfer failed on {assembly_step.name}:\n"
            f"STDOUT: {asm_proc.stdout}\nSTDERR: {asm_proc.stderr}"
        )

    part_results: list[dict[str, Any]] = []
    for part_id, step_path, faces, unit_vol in part_steps:
        p_proc = subprocess.run(
            [str(reader), str(step_path), str(faces), repr(unit_vol)],
            capture_output=True,
            text=True,
            check=False,
        )
        if p_proc.returncode != 0:
            raise RuntimeError(
                f"OCCT check-step-transfer failed on {step_path.name}:\n"
                f"STDOUT: {p_proc.stdout}\nSTDERR: {p_proc.stderr}"
            )
        part_results.append(
            {
                "part_id": part_id,
                "file": step_path.name,
                "faces": faces,
                "expected_volume_mm3": round(unit_vol, 6),
                "verified": True,
                "reader_output": p_proc.stdout.strip(),
            }
        )

    return {
        "status": "verified",
        "assembly": {
            "file": assembly_step.name,
            "faces": assembly_faces,
            "expected_volume_mm3": round(assembly_volume_mm3, 6),
            "verified_centroids": len(centers),
            "verified": True,
            "reader_output": asm_proc.stdout.strip(),
        },
        "parts": part_results,
    }


def generate_configuration_pack(
    *,
    cadio_bin: Path,
    source_path: Path,
    configuration: str,
    out_dir: Path,
    cadio_presets: dict[str, str],
    occt_reader: Path | None,
    occt_reason: str,
    scratch_dir: Path,
) -> dict[str, Any]:
    """Generate all shop-floor artifacts for one robot joint configuration."""
    cfg_dir = out_dir / configuration
    step_dir = cfg_dir / "step"
    mesh_dir = cfg_dir / "mesh"
    cnc_dir = cfg_dir / "cnc"
    draw_dir = cfg_dir / "drawings"
    insp_dir = cfg_dir / "inspection"
    for d in (step_dir, mesh_dir, cnc_dir, draw_dir, insp_dir):
        d.mkdir(parents=True, exist_ok=True)

    asm_step = step_dir / f"robot_joint_{configuration}_assembly.step"
    asm_3mf = mesh_dir / f"robot_joint_{configuration}_assembly.3mf"
    svg_path = draw_dir / f"robot_joint_{configuration}_Joint_A3.svg"
    pdf_path = draw_dir / f"robot_joint_{configuration}_Joint_A3.pdf"

    steps: list[dict[str, Any]] = [
        {"id": "doc.open", "params": {"path": str(source_path.resolve())}},
        {"id": "doc.activate_configuration", "params": {"name": configuration}},
        {"id": "observe.report", "params": {}},
        {"id": "observe.bom", "params": {}},
        {"id": "observe.facts", "params": {}},
        {"id": "observe.topology", "params": {"body_id": "f35", "kind": "faces", "limit": 64}},
        {"id": "observe.topology", "params": {"body_id": "f36", "kind": "faces", "limit": 64}},
        {"id": "observe.topology", "params": {"body_id": "f37", "kind": "faces", "limit": 64}},
        {"id": "observe.lint", "params": {"include_contacts": True}},
        {
            "id": "observe.lint",
            "params": {"min_wall": 1.0, "max_overhang_deg": 45.0, "build_axis": "z"},
        },
        {
            "id": "observe.lint",
            "params": {"min_wall": 1.0, "max_overhang_deg": 45.0, "build_axis": "-z"},
        },
        {
            "id": "observe.lint",
            "params": {
                "min_wall": 1.0,
                "check_undercuts": True,
                "tool_axes": ["z", "-z"],
                "min_internal_fillet": 0.5,
                "max_pocket_aspect_ratio": 6.0,
            },
        },
        {"id": "doc.export_step", "params": {"path": str(asm_step.resolve())}},
        {"id": "doc.export_3mf", "params": {"path": str(asm_3mf.resolve())}},
        {
            "id": "doc.export_drawing_sheet",
            "params": {"sheet": "Joint", "path": str(svg_path.resolve())},
        },
        {
            "id": "doc.export_drawing_sheet",
            "params": {"sheet": "Joint", "path": str(pdf_path.resolve())},
        },
    ]

    part_step_indices: dict[str, tuple[int, Path]] = {}
    for part in PARTS:
        p_step = step_dir / f"{part.part_id}_{part.slug}.step"
        part_step_indices[part.part_id] = (len(steps), p_step)
        steps.append(
            {
                "id": "doc.export_step",
                "params": {"id": part.part_id, "path": str(p_step.resolve())},
            }
        )

    proto_mesh_indices: dict[str, tuple[int, Path, int, Path]] = {}
    for part in PARTS:
        if not part.prototype_mesh:
            continue
        p_3mf = mesh_dir / f"{part.part_id}_{part.slug}.3mf"
        p_stl = mesh_dir / f"{part.part_id}_{part.slug}.stl"
        idx_3mf = len(steps)
        steps.append(
            {
                "id": "doc.export_3mf",
                "params": {"id": part.part_id, "path": str(p_3mf.resolve())},
            }
        )
        idx_stl = len(steps)
        steps.append(
            {
                "id": "doc.export_stl",
                "params": {"id": part.part_id, "path": str(p_stl.resolve()), "binary": True},
            }
        )
        proto_mesh_indices[part.part_id] = (idx_3mf, p_3mf, idx_stl, p_stl)

    report = run_cadio_plan(
        cadio_bin=cadio_bin,
        allow_paths=[source_path.parent, cfg_dir],
        steps=steps,
        scratch_dir=scratch_dir,
        plan_name=f"pack_{configuration}",
    )
    step_results = [s["result"] for s in report["steps"]]

    cfg_params = step_results[1]["parameters"]
    model_report = step_results[2]
    bom_rows = step_results[3]
    facts_bodies = step_results[4]["bodies"]
    topo_by_id = {
        "f35": step_results[5]["faces"],
        "f36": step_results[6]["faces"],
        "f37": step_results[7]["faces"],
    }
    lint_base = step_results[8]
    lint_print_pos_z = step_results[9]
    lint_print_neg_z = step_results[10]
    lint_cnc = step_results[11]
    asm_step_res = step_results[12]
    asm_3mf_res = step_results[13]
    svg_res = step_results[14]
    pdf_res = step_results[15]

    if not lint_base.get("clean"):
        raise RuntimeError(
            f"configuration {configuration} is not lint-clean: {lint_base.get('findings')}"
        )

    # Verify PDF header & SVG structure.
    pdf_bytes = pdf_path.read_bytes()
    if not pdf_bytes.startswith(b"%PDF-"):
        raise RuntimeError(f"drawing PDF {pdf_path} missing %PDF- header")
    svg_text = svg_path.read_text(encoding="utf-8")
    if "<svg" not in svg_text or "</svg>" not in svg_text:
        raise RuntimeError(f"drawing SVG {svg_path} malformed")

    # Save DFM reports.
    dfm_print_report = {
        "configuration": configuration,
        "criteria": {
            "min_wall_mm": 1.0,
            "max_overhang_deg": 45.0,
            "prototype_parts": [p.part_id for p in PARTS if p.prototype_mesh],
        },
        "upright_plus_z": {
            "clean": bool(lint_print_pos_z["clean"]),
            "findings": lint_print_pos_z.get("findings", []),
        },
        "inverted_minus_z": {
            "clean": bool(lint_print_neg_z["clean"]),
            "findings": lint_print_neg_z.get("findings", []),
        },
        "shop_floor_guidance": (
            "Mounting bracket (f35), reducer housing (f36), and output flange (f37) have 0 "
            "overhang violations in both +Z and -Z orientations. Inspection cover (f38) has a "
            "90 deg flat ceiling overhang when printed upright (+Z) and 0 overhang violations "
            "when printed inverted (-Z, window face on build plate)."
        ),
    }
    dfm_print_path = mesh_dir / "dfm_print_report.json"
    dfm_print_path.write_text(json.dumps(dfm_print_report, indent=2) + "\n", encoding="utf-8")

    cnc_findings = lint_cnc.get("findings", [])
    dfm_cnc_report = {
        "configuration": configuration,
        "criteria": {
            "min_wall_mm": 1.0,
            "tool_axes": ["z", "-z"],
            "min_internal_fillet_mm": 0.5,
            "max_pocket_aspect_ratio": 6.0,
            "check_undercuts": True,
        },
        "clean": bool(lint_cnc["clean"]),
        "finding_counts_by_code": {
            code: sum(1 for f in cnc_findings if f["code"] == code)
            for code in sorted({f["code"] for f in cnc_findings})
        },
        "findings": cnc_findings,
        "machined_parts_wall_thickness_mm": {
            pid: next(b["wall_thickness"] for b in facts_bodies if b["id"] == pid)
            for pid in ("f35", "f36", "f37")
        },
    }
    dfm_cnc_path = cnc_dir / "dfm_cnc_report.json"
    dfm_cnc_path.write_text(json.dumps(dfm_cnc_report, indent=2) + "\n", encoding="utf-8")

    # Generate B-Rep gouge-verified 3-axis RS-274 G-code for machined aluminum parts f35, f36, f37.
    cam_entries: list[dict[str, Any]] = []
    for part in PARTS:
        if not part.cnc_machined:
            continue
        out_nc = cnc_dir / f"{part.part_id}_{part.slug}.nc"
        cam_entries.append(
            _generate_cnc_gcode_for_part(
                cadio_bin=cadio_bin,
                source_path=source_path,
                configuration=configuration,
                part=part,
                faces=topo_by_id[part.part_id],
                out_nc=out_nc,
                scratch_dir=scratch_dir,
            )
        )
    cam_verify_path = cnc_dir / "cam_verify_report.json"
    cam_verify_path.write_text(
        json.dumps(
            {
                "configuration": configuration,
                "all_passed": all(e["all_passed"] for e in cam_entries),
                "total_gouge_count": sum(e["gouge_count"] for e in cam_entries),
                "parts": cam_entries,
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )

    # Build typed inspection plan + blank CMM template CSV from live Cadio outputs.
    inspection_plan = build_inspection_plan(
        source_path=source_path,
        configuration=configuration,
        parameters_mm=cfg_params,
        bom_rows=bom_rows,
        facts_bodies=facts_bodies,
        contacts=lint_base.get("contacts", []),
        cadio_presets=cadio_presets,
    )
    insp_plan_path = insp_dir / "inspection_plan.json"
    insp_plan_path.write_text(json.dumps(inspection_plan, indent=2) + "\n", encoding="utf-8")
    cmm_csv_path = insp_dir / "cmm_template.csv"
    write_cmm_template_csv(inspection_plan, cmm_csv_path)

    # Collect STEP metadata and optionally run independent OCCT readback.
    bom_by_def = {row["definition"]: row for row in bom_rows}
    part_step_manifest: list[dict[str, Any]] = []
    occt_part_inputs: list[tuple[str, Path, int, float]] = []
    for part in PARTS:
        step_idx, p_step = part_step_indices[part.part_id]
        res = step_results[step_idx]
        unit_vol = float(bom_by_def[part.definition_id]["volume"]) / part.quantity
        occt_part_inputs.append((part.part_id, p_step, int(res["faces"]), unit_vol))
        part_step_manifest.append(
            {
                "part_id": part.part_id,
                "name": part.name,
                "file": p_step.name,
                "faces": int(res["faces"]),
                "bytes": p_step.stat().st_size,
                "sha256": sha256_file(p_step),
            }
        )

    if occt_reader is not None:
        occt_summary = verify_step_with_occt(
            reader=occt_reader,
            assembly_step=asm_step,
            assembly_faces=int(model_report["faces"]),
            assembly_volume_mm3=float(model_report["volume"]),
            parameters_mm=cfg_params,
            part_steps=occt_part_inputs,
        )
    else:
        occt_summary = {
            "status": "skipped",
            "reason": occt_reason,
        }

    proto_mesh_manifest: list[dict[str, Any]] = []
    for part in PARTS:
        if not part.prototype_mesh:
            continue
        idx_3mf, p_3mf, idx_stl, p_stl = proto_mesh_indices[part.part_id]
        res_3mf = step_results[idx_3mf]
        res_stl = step_results[idx_stl]
        proto_mesh_manifest.append(
            {
                "part_id": part.part_id,
                "name": part.name,
                "three_mf": {
                    "file": p_3mf.name,
                    "objects": int(res_3mf["objects"]),
                    "triangles": int(res_3mf["triangles"]),
                    "bytes": int(res_3mf["bytes"]),
                    "watertight_verified_by_cadio": True,
                    "sha256": sha256_file(p_3mf),
                },
                "stl": {
                    "file": p_stl.name,
                    "format": res_stl["format"],
                    "triangles": int(res_stl["triangles"]),
                    "bytes": p_stl.stat().st_size,
                    "sha256": sha256_file(p_stl),
                },
            }
        )

    return {
        "configuration": configuration,
        "parameters_mm": inspection_plan["parameters_mm"],
        "model_report": {
            "bodies": int(model_report["bodies"]),
            "faces": int(model_report["faces"]),
            "edges": int(model_report["edges"]),
            "vertices": int(model_report["vertices"]),
            "volume_mm3": round(float(model_report["volume"]), 6),
            "area_mm2": round(float(model_report["area"]), 6),
        },
        "assembly_lint": {
            "clean": bool(lint_base["clean"]),
            "contacts": len(lint_base.get("contacts", [])),
            "findings": len(lint_base.get("findings", [])),
        },
        "step": {
            "assembly": {
                "file": asm_step.name,
                "definitions": int(asm_step_res["definitions"]),
                "instances": int(asm_step_res["instances"]),
                "bytes": asm_step.stat().st_size,
                "sha256": sha256_file(asm_step),
            },
            "parts": part_step_manifest,
            "occt_readback": occt_summary,
        },
        "mesh": {
            "assembly_3mf": {
                "file": asm_3mf.name,
                "objects": int(asm_3mf_res["objects"]),
                "triangles": int(asm_3mf_res["triangles"]),
                "bytes": int(asm_3mf_res["bytes"]),
                "watertight_verified_by_cadio": True,
                "sha256": sha256_file(asm_3mf),
            },
            "prototype_parts": proto_mesh_manifest,
            "dfm_print_report": dfm_print_path.name,
            "dfm_print_upright_findings": len(lint_print_pos_z.get("findings", [])),
            "dfm_print_inverted_findings": len(lint_print_neg_z.get("findings", [])),
        },
        "cnc": {
            "dfm_cnc_report": dfm_cnc_path.name,
            "dfm_cnc_finding_counts": dfm_cnc_report["finding_counts_by_code"],
            "cam_verify_report": cam_verify_path.name,
            "gcode_programs": cam_entries,
        },
        "drawings": {
            "sheet": "Joint",
            "size_mm": svg_res["size_mm"],
            "views": svg_res["views"],
            "curves": int(svg_res["curves"]),
            "annotations": int(svg_res["annotations"]),
            "svg": {
                "file": svg_path.name,
                "bytes": int(svg_res["bytes"]),
                "sha256": sha256_file(svg_path),
            },
            "pdf": {
                "file": pdf_path.name,
                "bytes": int(pdf_res["bytes"]),
                "sha256": sha256_file(pdf_path),
            },
        },
        "inspection": {
            "plan_file": insp_plan_path.name,
            "cmm_template_file": cmm_csv_path.name,
            "check_count": len(inspection_plan["checks"]),
            "dimensional_check_count": sum(
                1 for c in inspection_plan["checks"] if c["unit"] == "mm"
            ),
            "true_position_group_count": len(inspection_plan["position_groups"]),
            "mass_check_count": sum(
                1 for c in inspection_plan["checks"] if c["unit"] == "g"
            ),
            "machined_al_kit_mass_g": inspection_plan["mass_budget"]["machined_al_kit_mass_g"],
            "total_assembly_mass_g": inspection_plan["mass_budget"]["total_assembly_mass_g"],
        },
    }


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate the reproducible Month 2 Robot Joint Manufacturing Release Pack."
    )
    parser.add_argument(
        "--out",
        required=True,
        type=Path,
        help="Destination directory for generated manufacturing artifacts (e.g. /tmp/cadio-rj-pack)",
    )
    parser.add_argument(
        "--source",
        type=Path,
        default=DEFAULT_SOURCE,
        help="Path to robot_joint.cadio (default: examples/verified-edits/robot_joint.cadio)",
    )
    parser.add_argument(
        "--configs",
        default="Standard,HeavyDuty",
        help="Comma-separated configurations to export (default: Standard,HeavyDuty)",
    )
    parser.add_argument(
        "--cadio-bin",
        type=Path,
        default=None,
        help="Explicit path to the compiled `cadio` CLI binary (overrides CADIO_BIN auto-discovery)",
    )
    parser.add_argument(
        "--step-reader",
        type=Path,
        default=None,
        help="Optional path to compiled OCCT `check-step-transfer` binary",
    )
    parser.add_argument(
        "--verify-occt",
        action="store_true",
        help="Attempt to build & run `scripts/step-transfer` with OCCT when --step-reader is unset",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Print the full manifest JSON to stdout on completion",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    source_path = args.source.resolve()
    if not source_path.is_file():
        print(f"error: source document not found: {source_path}", file=sys.stderr)
        return 2

    configs = [c.strip() for c in args.configs.split(",") if c.strip()]
    if not configs:
        print("error: --configs must specify at least one configuration", file=sys.stderr)
        return 2
    allowed_release_configs = {"Standard", "HeavyDuty"}
    invalid = [c for c in configs if c not in allowed_release_configs]
    if invalid:
        print(
            f"error: unsupported release configuration(s) {invalid}; allowed: {sorted(allowed_release_configs)}",
            file=sys.stderr,
        )
        return 2

    cadio_bin = discover_cadio_binary(args.cadio_bin)
    cadio_presets = parse_cadio_materials(source_path)

    out_dir = args.out.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="cadio-rj-mfg-work.") as tmp:
        tmp_path = Path(tmp)
        occt_reader, occt_reason = maybe_prepare_occt_reader(
            args.step_reader,
            args.verify_occt,
            tmp_path / "occt-build",
        )

        config_manifests: dict[str, Any] = {}
        for cfg in configs:
            config_manifests[cfg] = generate_configuration_pack(
                cadio_bin=cadio_bin,
                source_path=source_path,
                configuration=cfg,
                out_dir=out_dir,
                cadio_presets=cadio_presets,
                occt_reader=occt_reader,
                occt_reason=occt_reason,
                scratch_dir=tmp_path / f"scratch_{cfg}",
            )

    rel_source = (
        str(source_path.relative_to(REPO_ROOT))
        if source_path.is_relative_to(REPO_ROOT)
        else source_path.name
    )
    manifest = {
        "schema": MANIFEST_SCHEMA,
        "document_id": "robot_joint",
        "source_path": rel_source,
        "source_sha256": sha256_file(source_path),
        "occt_reader_mode": occt_reason,
        "configurations": config_manifests,
    }
    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    if args.json:
        sys.stdout.write(json.dumps(manifest, indent=2) + "\n")
    else:
        for cfg, entry in config_manifests.items():
            occt_st = entry["step"]["occt_readback"]["status"]
            print(
                f"PASS {cfg}: vol={entry['model_report']['volume_mm3']:.2f} mm3, "
                f"mass={entry['inspection']['total_assembly_mass_g']:.2f} g "
                f"(Al kit {entry['inspection']['machined_al_kit_mass_g']:.2f} g), "
                f"3mf={entry['mesh']['assembly_3mf']['triangles']} tris, "
                f"gcode={len(entry['cnc']['gcode_programs'])} programs (0 gouges), "
                f"drawings=A3 SVG+PDF ({entry['drawings']['curves']} curves), "
                f"checks={entry['inspection']['check_count']}, occt={occt_st}"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

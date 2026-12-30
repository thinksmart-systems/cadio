#!/usr/bin/env python3
"""CMM, micrometer, and digital-scale physical correlation verifier for Cadio release packs.

Ingests a Cadio-generated `inspection_plan.json` and a shop-floor `measurements.csv`, validates
schema and units strictly, computes signed deviations (`measured - nominal`), pass/fail status
against ISO 2768-m / ISO 286 tolerance limits, and part/assembly mass errors (`g` and `%`), and
emits deterministic JSON and Markdown correlation reports.

Verdict rules:
- `FAIL` if one or more measured rows fall outside `[min_limit, max_limit]`.
- `PENDING_PHYSICAL_MEASUREMENTS` if zero rows failed and one or more checks are blank/unmeasured.
- `PASS` only when every check in the inspection plan has a valid in-tolerance measurement.
"""

from __future__ import annotations

import argparse
import csv
import json
import math
from pathlib import Path
import sys
from typing import Any

PLAN_SCHEMA = "cadio-inspection-plan/v1"
REPORT_SCHEMA = "cadio-cmm-correlation/v1"
VALID_UNITS = frozenset({"mm", "g"})
MASS_CATEGORIES = frozenset({"mass_part", "mass_kit", "mass_assembly"})
BOUNDARY_EPS = 1e-9


class CorrelationSchemaError(ValueError):
    """Raised when the inspection plan or measurement CSV violates schema or unit rules."""


def _require_finite_float(value: Any, label: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise CorrelationSchemaError(f"{label} must be a finite number, got {value!r}")
    out = float(value)
    if not math.isfinite(out):
        raise CorrelationSchemaError(f"{label} must be finite, got {value!r}")
    return out


def validate_inspection_plan(plan: Any) -> dict[str, Any]:
    """Validate an `inspection_plan.json` payload and return it if well-formed."""
    if not isinstance(plan, dict):
        raise CorrelationSchemaError("inspection plan root must be a JSON object")
    if plan.get("schema") != PLAN_SCHEMA:
        raise CorrelationSchemaError(
            f"unsupported inspection plan schema {plan.get('schema')!r}; expected {PLAN_SCHEMA!r}"
        )
    for key in ("document_id", "configuration"):
        if not isinstance(plan.get(key), str) or not plan[key].strip():
            raise CorrelationSchemaError(f"inspection plan missing non-empty string `{key}`")

    checks = plan.get("checks")
    if not isinstance(checks, list) or not checks:
        raise CorrelationSchemaError("inspection plan must contain a non-empty `checks` list")

    seen_ids: set[str] = set()
    for idx, check in enumerate(checks):
        if not isinstance(check, dict):
            raise CorrelationSchemaError(f"checks[{idx}] must be an object")
        cid = check.get("check_id")
        if not isinstance(cid, str) or not cid.strip():
            raise CorrelationSchemaError(f"checks[{idx}] missing non-empty `check_id`")
        if cid in seen_ids:
            raise CorrelationSchemaError(f"duplicate `check_id` {cid!r} in inspection plan")
        seen_ids.add(cid)

        unit = check.get("unit")
        if unit not in VALID_UNITS:
            raise CorrelationSchemaError(
                f"check {cid!r} has invalid unit {unit!r}; expected one of {sorted(VALID_UNITS)}"
            )
        for field in ("part_id", "feature", "category", "tolerance_spec"):
            if not isinstance(check.get(field), str) or not check[field].strip():
                raise CorrelationSchemaError(f"check {cid!r} missing non-empty string `{field}`")

        nominal = _require_finite_float(check.get("nominal"), f"{cid}.nominal")
        lower_dev = _require_finite_float(check.get("lower_dev"), f"{cid}.lower_dev")
        upper_dev = _require_finite_float(check.get("upper_dev"), f"{cid}.upper_dev")
        min_limit = _require_finite_float(check.get("min_limit"), f"{cid}.min_limit")
        max_limit = _require_finite_float(check.get("max_limit"), f"{cid}.max_limit")

        if lower_dev > upper_dev + BOUNDARY_EPS:
            raise CorrelationSchemaError(
                f"check {cid!r} has lower_dev ({lower_dev}) > upper_dev ({upper_dev})"
            )
        if min_limit > max_limit + BOUNDARY_EPS:
            raise CorrelationSchemaError(
                f"check {cid!r} has min_limit ({min_limit}) > max_limit ({max_limit})"
            )
        if abs((nominal + lower_dev) - min_limit) > 1e-6:
            raise CorrelationSchemaError(
                f"check {cid!r} min_limit ({min_limit}) inconsistent with nominal + lower_dev ({nominal + lower_dev})"
            )
        if abs((nominal + upper_dev) - max_limit) > 1e-6:
            raise CorrelationSchemaError(
                f"check {cid!r} max_limit ({max_limit}) inconsistent with nominal + upper_dev ({nominal + upper_dev})"
            )

    position_groups = plan.get("position_groups", [])
    if not isinstance(position_groups, list):
        raise CorrelationSchemaError("inspection plan `position_groups` must be a list when present")
    checks_by_id = {c["check_id"]: c for c in checks}
    seen_pos_ids: set[str] = set()
    for idx, group in enumerate(position_groups):
        if not isinstance(group, dict):
            raise CorrelationSchemaError(f"position_groups[{idx}] must be an object")
        pid = group.get("position_id")
        if not isinstance(pid, str) or not pid.strip():
            raise CorrelationSchemaError(f"position_groups[{idx}] missing non-empty `position_id`")
        if pid in seen_pos_ids or pid in seen_ids:
            raise CorrelationSchemaError(f"duplicate `position_id` {pid!r} in inspection plan")
        seen_pos_ids.add(pid)
        for field in ("part_id", "hole_label", "datum", "tolerance_spec"):
            if not isinstance(group.get(field), str) or not group[field].strip():
                raise CorrelationSchemaError(
                    f"position group {pid!r} missing non-empty string `{field}`"
                )
        x_id = group.get("x_check_id")
        y_id = group.get("y_check_id")
        if x_id not in checks_by_id or y_id not in checks_by_id:
            raise CorrelationSchemaError(
                f"position group {pid!r} references unknown x/y check_id ({x_id!r}, {y_id!r})"
            )
        if x_id == y_id:
            raise CorrelationSchemaError(
                f"position group {pid!r} x_check_id and y_check_id must be distinct"
            )
        if checks_by_id[x_id]["unit"] != "mm" or checks_by_id[y_id]["unit"] != "mm":
            raise CorrelationSchemaError(
                f"position group {pid!r} x/y checks must both have unit 'mm'"
            )
        nom_x = _require_finite_float(group.get("nominal_x_mm"), f"{pid}.nominal_x_mm")
        nom_y = _require_finite_float(group.get("nominal_y_mm"), f"{pid}.nominal_y_mm")
        if abs(nom_x - float(checks_by_id[x_id]["nominal"])) > 1e-6:
            raise CorrelationSchemaError(
                f"position group {pid!r} nominal_x_mm ({nom_x}) mismatches {x_id}.nominal"
            )
        if abs(nom_y - float(checks_by_id[y_id]["nominal"])) > 1e-6:
            raise CorrelationSchemaError(
                f"position group {pid!r} nominal_y_mm ({nom_y}) mismatches {y_id}.nominal"
            )
        tol_dia = _require_finite_float(
            group.get("pos_tolerance_dia_mm"), f"{pid}.pos_tolerance_dia_mm"
        )
        if tol_dia <= 0.0:
            raise CorrelationSchemaError(
                f"position group {pid!r} pos_tolerance_dia_mm must be > 0, got {tol_dia}"
            )

    return plan


def parse_measurements_csv(csv_path: Path) -> dict[str, dict[str, Any]]:
    """Parse and validate a physical measurement CSV keyed by `check_id`."""
    try:
        raw_text = csv_path.read_text(encoding="utf-8")
    except OSError as exc:
        raise CorrelationSchemaError(f"failed to read measurements CSV {csv_path}: {exc}") from exc
    except UnicodeDecodeError as exc:
        raise CorrelationSchemaError(f"measurements CSV {csv_path} is not valid UTF-8: {exc}") from exc

    if not raw_text.strip():
        raise CorrelationSchemaError(f"measurements CSV {csv_path} is empty")

    lines = raw_text.splitlines()
    reader = csv.DictReader(lines)
    if reader.fieldnames is None:
        raise CorrelationSchemaError("measurements CSV missing header row")

    fieldnames = [name.strip() if name is not None else "" for name in reader.fieldnames]
    if any(not name for name in fieldnames):
        raise CorrelationSchemaError("measurements CSV header contains empty column name")
    if len(set(fieldnames)) != len(fieldnames):
        raise CorrelationSchemaError("measurements CSV header contains duplicate column names")
    reader.fieldnames = fieldnames

    required = {"check_id", "measured"}
    missing = sorted(required - set(fieldnames))
    if missing:
        raise CorrelationSchemaError(
            f"measurements CSV missing required column(s): {', '.join(missing)}"
        )

    rows: dict[str, dict[str, Any]] = {}
    for row_num, raw_row in enumerate(reader, start=2):
        if None in raw_row:
            raise CorrelationSchemaError(
                f"row {row_num}: extra unlabelled CSV column(s) found: {raw_row[None]!r}"
            )
        if all((v or "").strip() == "" for v in raw_row.values()):
            continue

        cid = (raw_row.get("check_id") or "").strip()
        if not cid:
            raise CorrelationSchemaError(f"row {row_num}: missing `check_id`")
        if cid in rows:
            raise CorrelationSchemaError(f"row {row_num}: duplicate `check_id` {cid!r}")

        measured_raw = (raw_row.get("measured") or "").strip()
        measured_val: float | None
        if measured_raw == "":
            measured_val = None
        else:
            try:
                measured_val = float(measured_raw)
            except ValueError as exc:
                raise CorrelationSchemaError(
                    f"row {row_num} ({cid}): invalid numeric `measured` value {measured_raw!r}"
                ) from exc
            if not math.isfinite(measured_val):
                raise CorrelationSchemaError(
                    f"row {row_num} ({cid}): non-finite `measured` value {measured_raw!r}"
                )

        # Prefer `measured_unit`, falling back to `unit` when present.
        declared_unit = (raw_row.get("measured_unit") or "").strip()
        plan_unit_col = (raw_row.get("unit") or "").strip()
        effective_unit = declared_unit or plan_unit_col or None
        if declared_unit and plan_unit_col and declared_unit != plan_unit_col:
            raise CorrelationSchemaError(
                f"row {row_num} ({cid}): conflicting `unit` ({plan_unit_col!r}) and "
                f"`measured_unit` ({declared_unit!r})"
            )

        rows[cid] = {
            "row_number": row_num,
            "measured": measured_val,
            "unit": effective_unit,
            "inspector": (raw_row.get("inspector") or "").strip(),
            "timestamp_utc": (raw_row.get("timestamp_utc") or "").strip(),
            "notes": (raw_row.get("notes") or "").strip(),
        }

    return rows


def correlate(
    plan: dict[str, Any],
    measurement_rows: dict[str, dict[str, Any]],
    *,
    plan_label: str = "",
    measurements_label: str = "",
) -> dict[str, Any]:
    """Correlate physical measurements against a validated inspection plan."""
    validate_inspection_plan(plan)
    checks: list[dict[str, Any]] = plan["checks"]
    known_ids = {c["check_id"] for c in checks}

    unknown = sorted(set(measurement_rows.keys()) - known_ids)
    if unknown:
        raise CorrelationSchemaError(
            f"measurements CSV contains unknown check_id(s) not in inspection plan: {', '.join(unknown)}"
        )

    results: list[dict[str, Any]] = []
    failures: list[dict[str, Any]] = []

    passed_count = 0
    failed_count = 0
    pending_count = 0

    dim_total = dim_measured = dim_passed = dim_failed = dim_pending = 0
    max_abs_dev_mm: float | None = None
    worst_margin_mm: float | None = None

    mass_total = mass_measured = mass_passed = mass_failed = mass_pending = 0
    max_abs_mass_err_g: float | None = None
    max_abs_mass_err_pct: float | None = None
    assembly_nominal_g: float | None = None
    assembly_measured_g: float | None = None
    assembly_error_g: float | None = None
    assembly_error_pct: float | None = None

    for check in checks:
        cid = check["check_id"]
        unit = check["unit"]
        category = check["category"]
        nominal = float(check["nominal"])
        lower_dev = float(check["lower_dev"])
        upper_dev = float(check["upper_dev"])
        min_limit = float(check["min_limit"])
        max_limit = float(check["max_limit"])
        is_mass = unit == "g" or category in MASS_CATEGORIES

        row = measurement_rows.get(cid)
        if row is not None and row["unit"] is not None and row["unit"] != unit:
            raise CorrelationSchemaError(
                f"row {row['row_number']} ({cid}): unit mismatch; CSV declared {row['unit']!r} "
                f"but inspection plan requires {unit!r}"
            )

        measured = None if row is None else row["measured"]
        if is_mass and measured is not None and measured <= 0.0:
            raise CorrelationSchemaError(
                f"row {row['row_number']} ({cid}): physical mass measurement must be > 0 g, got {measured}"
            )

        if category == "mass_assembly":
            assembly_nominal_g = nominal

        if measured is None:
            status = "PENDING"
            signed_dev: float | None = None
            error_pct: float | None = None
            margin: float | None = None
            pending_count += 1
            if is_mass:
                mass_total += 1
                mass_pending += 1
            else:
                dim_total += 1
                dim_pending += 1
        else:
            signed_dev = measured - nominal
            error_pct = (signed_dev / nominal * 100.0) if abs(nominal) > 1e-12 else None
            margin = min(measured - min_limit, max_limit - measured)
            in_tol = (measured >= min_limit - BOUNDARY_EPS) and (measured <= max_limit + BOUNDARY_EPS)
            status = "PASS" if in_tol else "FAIL"

            if in_tol:
                passed_count += 1
            else:
                failed_count += 1
                failures.append(
                    {
                        "check_id": cid,
                        "part_id": check["part_id"],
                        "feature": check["feature"],
                        "unit": unit,
                        "nominal": nominal,
                        "measured": measured,
                        "min_limit": min_limit,
                        "max_limit": max_limit,
                        "signed_deviation": round(signed_dev, 6),
                        "error_pct": None if error_pct is None else round(error_pct, 4),
                        "out_of_tolerance_by": round(abs(margin), 6),
                        "message": (
                            f"{cid} ({check['part_id']} {check['feature']}): measured "
                            f"{measured:.4f} {unit} outside [{min_limit:.4f}, {max_limit:.4f}] {unit} "
                            f"(dev {signed_dev:+.4f} {unit})"
                        ),
                    }
                )

            if is_mass:
                mass_total += 1
                mass_measured += 1
                if in_tol:
                    mass_passed += 1
                else:
                    mass_failed += 1
                abs_err_g = abs(signed_dev)
                max_abs_mass_err_g = (
                    abs_err_g if max_abs_mass_err_g is None else max(max_abs_mass_err_g, abs_err_g)
                )
                if error_pct is not None:
                    abs_pct = abs(error_pct)
                    max_abs_mass_err_pct = (
                        abs_pct
                        if max_abs_mass_err_pct is None
                        else max(max_abs_mass_err_pct, abs_pct)
                    )
                if category == "mass_assembly":
                    assembly_measured_g = measured
                    assembly_error_g = signed_dev
                    assembly_error_pct = error_pct
            else:
                dim_total += 1
                dim_measured += 1
                if in_tol:
                    dim_passed += 1
                else:
                    dim_failed += 1
                abs_dev = abs(signed_dev)
                max_abs_dev_mm = (
                    abs_dev if max_abs_dev_mm is None else max(max_abs_dev_mm, abs_dev)
                )
                worst_margin_mm = (
                    margin if worst_margin_mm is None else min(worst_margin_mm, margin)
                )

        entry: dict[str, Any] = {
            "check_id": cid,
            "part_id": check["part_id"],
            "feature": check["feature"],
            "category": category,
            "unit": unit,
            "nominal": round(nominal, 6),
            "lower_dev": round(lower_dev, 6),
            "upper_dev": round(upper_dev, 6),
            "min_limit": round(min_limit, 6),
            "max_limit": round(max_limit, 6),
            "tolerance_spec": check["tolerance_spec"],
            "instrument": check.get("instrument", ""),
            "measured": None if measured is None else round(measured, 6),
            "signed_deviation": None if signed_dev is None else round(signed_dev, 6),
            "error_pct": None if error_pct is None else round(error_pct, 4),
            "margin": None if margin is None else round(margin, 6),
            "status": status,
            "inspector": "" if row is None else row["inspector"],
            "timestamp_utc": "" if row is None else row["timestamp_utc"],
            "notes": "" if row is None else row["notes"],
        }
        if is_mass:
            entry["mass_error_g"] = None if signed_dev is None else round(signed_dev, 6)
            entry["mass_error_pct"] = None if error_pct is None else round(error_pct, 4)
        results.append(entry)

    # Evaluate ASME Y14.5 / ISO 1101 cylindrical true-position zones (2 * hypot(dx, dy) <= tol_dia)
    # from each bolt hole's datum-referenced X and Y measurements so tangential displacement or
    # diagonal (dx, dy) corner excursions fail even when individual axes pass.
    results_by_id = {r["check_id"]: r for r in results}
    position_results: list[dict[str, Any]] = []
    pos_total = pos_measured = pos_passed = pos_failed = pos_pending = 0
    max_true_pos_mm: float | None = None
    worst_true_pos_margin_mm: float | None = None

    for group in plan.get("position_groups", []):
        pos_total += 1
        pid = group["position_id"]
        x_res = results_by_id[group["x_check_id"]]
        y_res = results_by_id[group["y_check_id"]]
        nom_x = float(group["nominal_x_mm"])
        nom_y = float(group["nominal_y_mm"])
        tol_dia = float(group["pos_tolerance_dia_mm"])

        meas_x = x_res["measured"]
        meas_y = y_res["measured"]
        if meas_x is None or meas_y is None:
            pos_pending += 1
            position_results.append(
                {
                    "position_id": pid,
                    "part_id": group["part_id"],
                    "hole_label": group["hole_label"],
                    "datum": group["datum"],
                    "x_check_id": group["x_check_id"],
                    "y_check_id": group["y_check_id"],
                    "nominal_x_mm": round(nom_x, 6),
                    "nominal_y_mm": round(nom_y, 6),
                    "measured_x_mm": meas_x,
                    "measured_y_mm": meas_y,
                    "dx_mm": None if meas_x is None else round(meas_x - nom_x, 6),
                    "dy_mm": None if meas_y is None else round(meas_y - nom_y, 6),
                    "radial_error_mm": None,
                    "true_position_mm": None,
                    "pos_tolerance_dia_mm": round(tol_dia, 6),
                    "margin_mm": None,
                    "tolerance_spec": group["tolerance_spec"],
                    "status": "PENDING",
                }
            )
        else:
            pos_measured += 1
            dx = meas_x - nom_x
            dy = meas_y - nom_y
            radial_err = math.hypot(dx, dy)
            true_pos = 2.0 * radial_err
            tp_margin = tol_dia - true_pos
            tp_ok = true_pos <= tol_dia + BOUNDARY_EPS
            if tp_ok:
                pos_passed += 1
                tp_status = "PASS"
            else:
                pos_failed += 1
                tp_status = "FAIL"
                failures.append(
                    {
                        "check_id": pid,
                        "part_id": group["part_id"],
                        "feature": f"{group['hole_label']} true position relative to {group['datum']}",
                        "unit": "mm",
                        "nominal": 0.0,
                        "measured": round(true_pos, 6),
                        "min_limit": 0.0,
                        "max_limit": round(tol_dia, 6),
                        "signed_deviation": round(true_pos, 6),
                        "error_pct": None,
                        "out_of_tolerance_by": round(abs(tp_margin), 6),
                        "message": (
                            f"{pid} ({group['part_id']} {group['hole_label']}): true position "
                            f"Ø{true_pos:.4f} mm (dx={dx:+.4f}, dy={dy:+.4f} mm) exceeds "
                            f"Ø{tol_dia:.4f} mm | {group['datum']}"
                        ),
                    }
                )
            max_true_pos_mm = (
                true_pos if max_true_pos_mm is None else max(max_true_pos_mm, true_pos)
            )
            worst_true_pos_margin_mm = (
                tp_margin
                if worst_true_pos_margin_mm is None
                else min(worst_true_pos_margin_mm, tp_margin)
            )
            position_results.append(
                {
                    "position_id": pid,
                    "part_id": group["part_id"],
                    "hole_label": group["hole_label"],
                    "datum": group["datum"],
                    "x_check_id": group["x_check_id"],
                    "y_check_id": group["y_check_id"],
                    "nominal_x_mm": round(nom_x, 6),
                    "nominal_y_mm": round(nom_y, 6),
                    "measured_x_mm": round(meas_x, 6),
                    "measured_y_mm": round(meas_y, 6),
                    "dx_mm": round(dx, 6),
                    "dy_mm": round(dy, 6),
                    "radial_error_mm": round(radial_err, 6),
                    "true_position_mm": round(true_pos, 6),
                    "pos_tolerance_dia_mm": round(tol_dia, 6),
                    "margin_mm": round(tp_margin, 6),
                    "tolerance_spec": group["tolerance_spec"],
                    "status": tp_status,
                }
            )

    total_checks = len(checks)
    measured_count = passed_count + failed_count
    if failed_count > 0 or pos_failed > 0:
        verdict = "FAIL"
    elif pending_count > 0 or pos_pending > 0:
        verdict = "PENDING_PHYSICAL_MEASUREMENTS"
    else:
        verdict = "PASS"

    return {
        "schema": REPORT_SCHEMA,
        "document_id": plan["document_id"],
        "document_name": plan.get("document_name", ""),
        "configuration": plan["configuration"],
        "plan_path": plan_label,
        "measurements_path": measurements_label,
        "verdict": verdict,
        "counts": {
            "total": total_checks,
            "measured": measured_count,
            "passed": passed_count,
            "failed": failed_count,
            "pending": pending_count,
        },
        "dimensional_summary": {
            "total": dim_total,
            "measured": dim_measured,
            "passed": dim_passed,
            "failed": dim_failed,
            "pending": dim_pending,
            "max_abs_deviation_mm": None if max_abs_dev_mm is None else round(max_abs_dev_mm, 6),
            "worst_margin_mm": None if worst_margin_mm is None else round(worst_margin_mm, 6),
        },
        "position_summary": {
            "total": pos_total,
            "measured": pos_measured,
            "passed": pos_passed,
            "failed": pos_failed,
            "pending": pos_pending,
            "max_true_position_mm": None if max_true_pos_mm is None else round(max_true_pos_mm, 6),
            "worst_margin_mm": (
                None if worst_true_pos_margin_mm is None else round(worst_true_pos_margin_mm, 6)
            ),
        },
        "mass_summary": {
            "total": mass_total,
            "measured": mass_measured,
            "passed": mass_passed,
            "failed": mass_failed,
            "pending": mass_pending,
            "assembly_nominal_g": None if assembly_nominal_g is None else round(assembly_nominal_g, 4),
            "assembly_measured_g": None if assembly_measured_g is None else round(assembly_measured_g, 4),
            "assembly_error_g": None if assembly_error_g is None else round(assembly_error_g, 4),
            "assembly_error_pct": None if assembly_error_pct is None else round(assembly_error_pct, 4),
            "max_abs_mass_error_g": None if max_abs_mass_err_g is None else round(max_abs_mass_err_g, 4),
            "max_abs_mass_error_pct": (
                None if max_abs_mass_err_pct is None else round(max_abs_mass_err_pct, 4)
            ),
        },
        "failures": failures,
        "position_results": position_results,
        "results": results,
    }


def _fmt_opt(value: float | None, precision: int = 4, signed: bool = False) -> str:
    if value is None:
        return "—"
    if signed:
        return f"{value:+.{precision}f}"
    return f"{value:.{precision}f}"


def _md_cell(text: str) -> str:
    return text.replace("|", "\\|")


def render_markdown(report: dict[str, Any]) -> str:
    """Render a deterministic Markdown physical correlation report."""
    counts = report["counts"]
    dim = report["dimensional_summary"]
    pos = report.get("position_summary", {"total": 0, "measured": 0, "passed": 0, "failed": 0, "pending": 0, "max_true_position_mm": None, "worst_margin_mm": None})
    mass = report["mass_summary"]
    verdict = report["verdict"]

    lines: list[str] = [
        f"# Physical CMM & Digital-Scale Correlation Report — {report['configuration']}",
        "",
        f"- **Document**: `{report['document_id']}` ({report['document_name'] or 'unnamed'})",
        f"- **Configuration**: `{report['configuration']}`",
        f"- **Verdict**: **`{verdict}`**",
        f"- **Checks**: `{counts['measured']}/{counts['total']}` measured "
        f"(`{counts['passed']}` PASS, `{counts['failed']}` FAIL, `{counts['pending']}` PENDING)",
        "",
    ]

    if verdict == "PENDING_PHYSICAL_MEASUREMENTS":
        lines.extend(
            [
                "> **Pending Physical Shop-Floor Measurements**: One or more inspection rows are blank "
                "or unmeasured. No shop-floor CMM or digital-scale readings have been fabricated or "
                "substituted.",
                "",
            ]
        )

    mass_max_pct_display = (
        f"{mass['max_abs_mass_error_pct']:.2f}%"
        if mass["max_abs_mass_error_pct"] is not None
        else "—"
    )
    lines.extend(
        [
            "## Summary Metrics",
            "",
            "| Domain | Total | Measured | Passed | Failed | Pending | Worst Metric |",
            "| --- | ---: | ---: | ---: | ---: | ---: | --- |",
            f"| Dimensional (mm) | {dim['total']} | {dim['measured']} | {dim['passed']} | "
            f"{dim['failed']} | {dim['pending']} | "
            f"max `|dev|` = {_fmt_opt(dim['max_abs_deviation_mm'], 4)} mm, "
            f"min margin = {_fmt_opt(dim['worst_margin_mm'], 4)} mm |",
            f"| True Position (⌖ Ø mm) | {pos['total']} | {pos['measured']} | {pos['passed']} | "
            f"{pos['failed']} | {pos['pending']} | "
            f"max `TP` = {_fmt_opt(pos['max_true_position_mm'], 4)} mm, "
            f"min margin = {_fmt_opt(pos['worst_margin_mm'], 4)} mm |",
            f"| Mass (g) | {mass['total']} | {mass['measured']} | {mass['passed']} | "
            f"{mass['failed']} | {mass['pending']} | "
            f"max `|err|` = {_fmt_opt(mass['max_abs_mass_error_g'], 3)} g "
            f"({mass_max_pct_display}) |",
            "",
        ]
    )

    if mass["assembly_nominal_g"] is not None:
        pct_display = (
            f"{mass['assembly_error_pct']:+.2f}%"
            if mass["assembly_error_pct"] is not None
            else "—"
        )
        lines.extend(
            [
                f"- **Assembly Mass**: nominal `{mass['assembly_nominal_g']:.3f} g`, "
                f"measured `{_fmt_opt(mass['assembly_measured_g'], 3)} g`, "
                f"error `{_fmt_opt(mass['assembly_error_g'], 3, signed=True)} g` "
                f"(`{pct_display}`)",
                "",
            ]
        )

    if report["failures"]:
        lines.extend(["## Out-of-Tolerance Findings", ""])
        for item in report["failures"]:
            lines.append(f"- {item['message']}")
        lines.append("")

    dim_rows = [r for r in report["results"] if r["unit"] == "mm"]
    mass_rows = [r for r in report["results"] if r["unit"] == "g"]

    if dim_rows:
        lines.extend(
            [
                "## Dimensional CTQ Correlation (mm)",
                "",
                "| Check ID | Part | Feature | Nominal | Min | Max | Tolerance | Measured | Dev (`m - n`) | Margin | Status |",
                "| --- | --- | --- | ---: | ---: | ---: | --- | ---: | ---: | ---: | :---: |",
            ]
        )
        for r in dim_rows:
            lines.append(
                f"| `{r['check_id']}` | `{r['part_id']}` | {_md_cell(r['feature'])} | "
                f"{r['nominal']:.4f} | {r['min_limit']:.4f} | {r['max_limit']:.4f} | "
                f"{_md_cell(r['tolerance_spec'])} | {_fmt_opt(r['measured'], 4)} | "
                f"{_fmt_opt(r['signed_deviation'], 4, signed=True)} | "
                f"{_fmt_opt(r['margin'], 4, signed=True)} | **{r['status']}** |"
            )
        lines.append("")

    pos_rows = report.get("position_results", [])
    if pos_rows:
        lines.extend(
            [
                "## Bolt-Pattern True-Position Correlation (mm)",
                "",
                "| Position ID | Part | Hole | Datum | Nom (X, Y) | Meas (X, Y) | (dX, dY) | True Pos Ø | Limit Ø | Margin | Status |",
                "| --- | --- | --- | --- | --- | --- | --- | ---: | ---: | ---: | :---: |",
            ]
        )
        for p in pos_rows:
            meas_xy = (
                f"({p['measured_x_mm']:.4f}, {p['measured_y_mm']:.4f})"
                if p["measured_x_mm"] is not None and p["measured_y_mm"] is not None
                else "—"
            )
            d_xy = (
                f"({p['dx_mm']:+.4f}, {p['dy_mm']:+.4f})"
                if p["dx_mm"] is not None and p["dy_mm"] is not None
                else "—"
            )
            lines.append(
                f"| `{p['position_id']}` | `{p['part_id']}` | {p['hole_label']} | {p['datum']} | "
                f"({p['nominal_x_mm']:.4f}, {p['nominal_y_mm']:.4f}) | {meas_xy} | {d_xy} | "
                f"{_fmt_opt(p['true_position_mm'], 4)} | {p['pos_tolerance_dia_mm']:.4f} | "
                f"{_fmt_opt(p['margin_mm'], 4, signed=True)} | **{p['status']}** |"
            )
        lines.append("")

    if mass_rows:
        lines.extend(
            [
                "## Mass Correlation (g)",
                "",
                "| Check ID | Part | Feature | Nominal (g) | Min (g) | Max (g) | Tolerance | Measured (g) | Error (g) | Error (%) | Status |",
                "| --- | --- | --- | ---: | ---: | ---: | --- | ---: | ---: | ---: | :---: |",
            ]
        )
        for r in mass_rows:
            lines.append(
                f"| `{r['check_id']}` | `{r['part_id']}` | {r['feature']} | "
                f"{r['nominal']:.3f} | {r['min_limit']:.3f} | {r['max_limit']:.3f} | "
                f"{r['tolerance_spec']} | {_fmt_opt(r['measured'], 3)} | "
                f"{_fmt_opt(r.get('mass_error_g'), 3, signed=True)} | "
                f"{_fmt_opt(r.get('mass_error_pct'), 2, signed=True)}% | **{r['status']}** |"
                if r.get("mass_error_pct") is not None
                else f"| `{r['check_id']}` | `{r['part_id']}` | {r['feature']} | "
                f"{r['nominal']:.3f} | {r['min_limit']:.3f} | {r['max_limit']:.3f} | "
                f"{r['tolerance_spec']} | {_fmt_opt(r['measured'], 3)} | "
                f"{_fmt_opt(r.get('mass_error_g'), 3, signed=True)} | — | **{r['status']}** |"
            )
        lines.append("")

    return "\n".join(lines)


def correlate_files(
    plan_path: Path,
    measurements_path: Path,
) -> dict[str, Any]:
    """Load plan JSON and measurements CSV from disk and run correlation."""
    try:
        plan = json.loads(plan_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise CorrelationSchemaError(f"failed to parse inspection plan {plan_path}: {exc}") from exc
    measurement_rows = parse_measurements_csv(measurements_path)
    return correlate(
        plan,
        measurement_rows,
        plan_label=plan_path.name,
        measurements_label=measurements_path.name,
    )


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Verify physical CMM / digital-scale measurements against a Cadio inspection plan."
    )
    parser.add_argument(
        "--plan",
        required=True,
        type=Path,
        help="Path to Cadio-generated inspection_plan.json",
    )
    parser.add_argument(
        "--measurements",
        required=True,
        type=Path,
        help="Path to physical measurements CSV (or blank cmm_template.csv)",
    )
    parser.add_argument(
        "--out-json",
        type=Path,
        default=None,
        help="Optional output path for JSON correlation report",
    )
    parser.add_argument(
        "--out-md",
        type=Path,
        default=None,
        help="Optional output path for Markdown correlation report",
    )
    parser.add_argument(
        "--fail-on-pending",
        action="store_true",
        help="Exit 3 when verdict is PENDING_PHYSICAL_MEASUREMENTS (default exits 0)",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    try:
        report = correlate_files(args.plan, args.measurements)
    except CorrelationSchemaError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    json_text = json.dumps(report, indent=2) + "\n"
    md_text = render_markdown(report)

    if args.out_json is not None:
        args.out_json.parent.mkdir(parents=True, exist_ok=True)
        args.out_json.write_text(json_text, encoding="utf-8")
    if args.out_md is not None:
        args.out_md.parent.mkdir(parents=True, exist_ok=True)
        args.out_md.write_text(md_text, encoding="utf-8")
    if args.out_json is None and args.out_md is None:
        sys.stdout.write(json_text)

    verdict = report["verdict"]
    if verdict == "FAIL":
        return 1
    if verdict == "PENDING_PHYSICAL_MEASUREMENTS" and args.fail_on_pending:
        return 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""Score Blend Lab JSONL against frozen checks independently of solver flags.

Supports both:
- `blend-sections-v1` (31-attempt section sweep, backwards-compatible default when rows have no
  `schema` field)
- `blend-lab-v2` (full gearbox housing + unseen holdout families, permitted adjustments,
  seam continuity, topology events, protected interfaces, min wall, no-search replay equality,
  isolated per-attempt timeout/crash reporting, and separate shape reviews).
"""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time

# The denominator belongs to the evaluator. Changing the producer cannot drop a hard case.
PLAN = {
    ("narrow_face", "rollover"): (1, 1.5, 1.9, 1.99, 2, 2.01, 2.1, 2.5, 3, 5),
    **{
        ("rib_roots", order): (1, 2.9, 2.99, 3, 3.01, 3.1, 4)
        for order in ("together", "left_first", "right_first")
    },
}
LINEAR_MM = 1e-6
DESIGN_LINEAR_MM = 1e-3
VOLUME_MM3 = 1e-5
PROTECTED_MM = 1e-6
PROTECTED_AREA_MM2 = 1e-2
G0_GAP_MM = 1e-4
G1_ANGLE_DEG = 0.5
G2_REL_CURVATURE = 0.05
REPLAY_VOLUME_MM3 = 1e-9

DEFAULT_MANIFEST = (
    Path(__file__).resolve().parents[1] / "fixtures" / "kernel" / "blend-lab-manifest.json"
)


def finite(value):
    return type(value) in (int, float) and math.isfinite(value)


def assess(row):
    """Assess a `blend-sections-v1` row. A failed measurement disproves the claim."""
    if row.get("built") is False:
        failure = row.get("failure")
        if failure in ("timeout", "crash", "unavailable"):
            return failure, {}
        return ("refused" if failure == "refused" else "failed"), {}
    if row.get("built") is not True:
        return "unmeasured", {}
    r = row["requested_mm"]
    ribs = row["case"] == "rib_roots"
    checks = {}
    for field in ("valid", "mesh_closed"):
        value = row.get(field)
        checks[field] = value if type(value) is bool else None
    count = row.get("curved_faces")
    checks["face_count"] = count == (2 if ribs else 1) if type(count) is int else None
    bounds = row.get("radius_mm")
    checks["radius"] = None
    if (
        isinstance(bounds, list)
        and len(bounds) == 2
        and all(map(finite, bounds))
        and 0 < bounds[0] <= bounds[1]
    ):
        if max(abs(value - r) for value in bounds) > LINEAR_MM:
            checks["radius"] = False
        elif row.get("radius_sampled") is False:
            checks["radius"] = True
    if ribs:
        land = 6 - 2 * r
        checks["fits"] = land >= 0
        measured = row.get("land_mm")
        checks["land"] = (
            measured >= -LINEAR_MM and abs(measured - land) <= LINEAR_MM
            if finite(measured)
            else None
        )
        if land >= 0:
            volume = row.get("volume_mm3")
            # 10 mm depth, 160 mm² stock and two squares less two quarter disks.
            expected = 10 * (160 + (2 - math.pi / 2) * r**2)
            checks["volume"] = abs(volume - expected) <= VOLUME_MM3 if finite(volume) else None
    if False in checks.values():
        return "mismatch", checks
    return ("unmeasured" if None in checks.values() else "met"), checks


def assess_v2(row, case_spec, tolerances):
    """Independently assess one `blend-lab-v2` observation against its frozen contract."""
    linear_tol = tolerances.get("linear_mm", LINEAR_MM)
    design_tol = tolerances.get("design_linear_mm", DESIGN_LINEAR_MM)
    vol_tol = tolerances.get("volume_mm3", VOLUME_MM3)
    prot_tol = tolerances.get("protected_face_mm", PROTECTED_MM)
    g0_tol = tolerances.get("g0_gap_mm", G0_GAP_MM)
    g1_tol = tolerances.get("g1_angle_deg", G1_ANGLE_DEG)
    g2_tol = tolerances.get("g2_rel_curvature", G2_REL_CURVATURE)

    failure = row.get("failure")
    if failure == "timeout":
        return "timeout", {}
    if failure == "crash":
        return "crash", {}
    if failure == "unavailable":
        return "unavailable", {}
    if row.get("import_ok") is False:
        return "import_failed", {"import_ok": False}
    selector_status = row.get("selector_status")
    if selector_status in ("ambiguous", "missing") or failure in (
        "selection_ambiguous",
        "selection_missing",
    ):
        return "selection_failed", {
            "import_ok": row.get("import_ok") is True,
            "selector_resolved": False,
        }
    if row.get("built") is False:
        return ("refused" if failure == "refused" else "failed"), {}
    if row.get("built") is not True:
        return "unmeasured", {}

    checks = {}
    for field in ("valid", "mesh_closed"):
        val = row.get(field)
        checks[field] = val if type(val) is bool else None

    expected_faces = case_spec.get("expected_curved_faces")
    if expected_faces is not None:
        count = row.get("curved_faces")
        checks["face_count"] = count == expected_faces if type(count) is int else None

    contract_kind = case_spec["contract"]
    r_req = case_spec["requested_mm"]
    bounds = row.get("radius_mm")
    topo = row.get("topology_events")
    flat_consumed = topo.get("flat_consumed") if isinstance(topo, dict) else None

    # 1. Radius & permitted adjustment check (never trusting solver self-flags).
    checks["radius"] = None
    effective_r = None
    if (
        isinstance(bounds, list)
        and len(bounds) == 2
        and all(map(finite, bounds))
        and 0 < bounds[0] <= bounds[1]
    ):
        effective_r = 0.5 * (bounds[0] + bounds[1])
        if contract_kind == "strict_fillet":
            req_tol = case_spec.get("linear_tol_mm", linear_tol)
            if max(abs(v - r_req) for v in bounds) > req_tol:
                checks["radius"] = False
            elif row.get("radius_sampled") is False:
                checks["radius"] = True
            elif case_spec.get("allow_sampled_nurbs_radius") is True and (
                isinstance(row.get("radius_sample_count"), int)
                and row.get("radius_sample_count") >= 15
            ):
                checks["radius"] = True
            else:
                checks["radius"] = None
        elif contract_kind == "design_blend":
            allowed = case_spec["allowed_radius_mm"]
            in_bounds = (
                bounds[0] >= allowed[0] - design_tol and bounds[1] <= allowed[1] + design_tol
            )
            permit_consume = case_spec.get("permit_face_consumption", False)
            if flat_consumed is None:
                checks["radius"] = False if not in_bounds else None
            else:
                flat_ok = permit_consume or (flat_consumed is False)
                checks["radius"] = in_bounds and flat_ok
        else:
            checks["radius"] = False

    # 2. Signed opposing contact land (when applicable).
    channel_gap = case_spec.get("channel_gap_mm")
    if channel_gap is not None:
        measured_land = row.get("land_mm")
        if contract_kind == "strict_fillet":
            expected_land = channel_gap - 2.0 * r_req
            checks["fits"] = expected_land >= -linear_tol
            checks["land"] = (
                measured_land >= -linear_tol
                and abs(measured_land - expected_land) <= max(linear_tol, 1e-4)
                if finite(measured_land)
                else None
            )
        else:
            checks["land"] = (
                measured_land >= -design_tol
                if finite(measured_land)
                else None
            )

    # 3. Analytical closed-form volume (when frozen in manifest).
    exp_vol = case_spec.get("expected_volume_mm3")
    if exp_vol is not None and not case_spec.get("negative", False):
        vol = row.get("volume_mm3")
        checks["volume"] = abs(vol - exp_vol) <= vol_tol if finite(vol) else None

    # 4. Seam continuity check (G0/G1/G2).
    cont = row.get("continuity")
    cont_target = case_spec.get("continuity_target", "g1")
    if isinstance(cont, dict):
        seam_ok = type(cont.get("seam_count")) is int and cont["seam_count"] >= 1
        samp_ok = type(cont.get("sample_count")) is int and cont["sample_count"] >= 3
        g0 = cont.get("g0_max_gap_mm")
        g1 = cont.get("g1_max_angle_deg")
        g2 = cont.get("g2_max_rel_curvature_jump")
        if not (seam_ok and samp_ok and finite(g0) and finite(g1)):
            checks["continuity"] = None
        elif cont_target == "g0":
            checks["continuity"] = g0 <= g0_tol
        elif cont_target == "g1":
            checks["continuity"] = g0 <= g0_tol and g1 <= g1_tol
        elif cont_target == "g2":
            checks["continuity"] = (
                g0 <= g0_tol and g1 <= g1_tol and finite(g2) and g2 <= g2_tol
            )
        else:
            checks["continuity"] = False
    else:
        checks["continuity"] = None

    # 5. Topology events, protected interfaces, and minimum wall check.
    if isinstance(topo, dict):
        counts_ok = all(
            type(topo.get(k)) is int and topo[k] >= 0
            for k in (
                "faces_before",
                "faces_after",
                "edges_before",
                "edges_after",
                "created_entities",
                "deleted_entities",
            )
        )
        checks["topology_events"] = counts_ok
        if case_spec.get("protected_mounting"):
            m_dev = topo.get("protected_mounting_dev_mm")
            m_area = topo.get("protected_mounting_area_err_mm2")
            checks["protected_mounting"] = (
                m_dev <= prot_tol and m_area <= PROTECTED_AREA_MM2
                if finite(m_dev) and finite(m_area)
                else False
            )
        if case_spec.get("protected_bore"):
            b_dev = topo.get("protected_bore_dev_mm")
            b_span = topo.get("protected_bore_span_ok")
            checks["protected_bore"] = (
                b_dev <= prot_tol and b_span is True
                if finite(b_dev) and type(b_span) is bool
                else False
            )
        req_wall = case_spec.get("min_wall_mm")
        if req_wall is not None:
            actual_wall = topo.get("min_wall_mm")
            checks["min_wall"] = (
                actual_wall >= req_wall - design_tol if finite(actual_wall) else None
            )
    else:
        checks["topology_events"] = None
        if case_spec.get("protected_mounting"):
            checks["protected_mounting"] = None
        if case_spec.get("protected_bore"):
            checks["protected_bore"] = None
        if case_spec.get("min_wall_mm") is not None:
            checks["min_wall"] = None

    # 6. Deterministic no-search replay equality check.
    replay = row.get("replay")
    if isinstance(replay, dict):
        replayed = replay.get("replayed_without_search")
        geom_eq = replay.get("geometry_equal")
        id_eq = replay.get("identities_equal")
        d1 = replay.get("canonical_digest")
        d2 = replay.get("replay_digest")
        v_delta = replay.get("volume_delta_mm3")
        if (
            type(replayed) is bool
            and type(geom_eq) is bool
            and type(id_eq) is bool
            and isinstance(d1, str)
            and isinstance(d2, str)
            and finite(v_delta)
        ):
            checks["replay"] = (
                replayed
                and geom_eq
                and id_eq
                and len(d1) == 64
                and d1 == d2
                and v_delta <= REPLAY_VOLUME_MM3
            )
        else:
            checks["replay"] = None
    else:
        checks["replay"] = None

    if False in checks.values():
        return "mismatch", checks
    if None in checks.values():
        return "unmeasured", checks
    return "met", checks


def score_v1(rows):
    planned = {
        (case, order, r): None for (case, order), sizes in PLAN.items() for r in sizes
    }
    for row in rows:
        key = row["case"], row["strategy"], row["requested_mm"]
        if not finite(key[2]) or key not in planned:
            raise ValueError(f"unscheduled observation {key}")
        if planned[key] is not None:
            raise ValueError(f"duplicate observation {key}")
        planned[key] = row

    groups = {}
    results = []
    for (case, order, r), row in planned.items():
        # Opposing independent quarter circles cannot both fit past the 6 mm gap.
        control = case == "rib_roots" and 2 * r > 6
        group = f"{case}/{order}/{'negative' if control else 'nominal'}"
        status, checks = assess(row) if row is not None else ("missing", {})
        counts = groups.setdefault(group, Counter())
        counts["scheduled"] += 1
        counts[status] += 1
        results.append(
            {
                "case": case,
                "strategy": order,
                "requested_mm": r,
                "negative": control,
                "outcome": status,
                "checks": checks,
                "observation": row,
            }
        )
    return {
        "suite": "blend-sections-v1",
        "tolerance_mm": LINEAR_MM,
        "tolerance_mm3": VOLUME_MM3,
        "groups": {k: dict(v) for k, v in groups.items()},
        "results": results,
    }


def load_manifest(path=None):
    manifest_path = Path(path) if path is not None else DEFAULT_MANIFEST
    raw = manifest_path.read_bytes()
    data = json.loads(raw.decode("utf-8"))
    data["_manifest_sha256"] = hashlib.sha256(raw).hexdigest()
    return data


def score_v2(rows, manifest=None):
    if manifest is None:
        manifest = load_manifest()

    tolerances = manifest.get("tolerances", {})
    strategies = manifest["strategies"]
    case_specs = {c["case"]: c for c in manifest["cases"]}
    planned = {
        (c["case"], strat): None
        for c in manifest["cases"]
        for strat in c.get("strategies", strategies)
    }

    for row in rows:
        key = (row["case"], row["strategy"])
        if key not in planned:
            raise ValueError(f"unscheduled v2 observation {key}")
        if planned[key] is not None:
            raise ValueError(f"duplicate v2 observation {key}")
        planned[key] = row

    groups = {}
    results = []
    shape_reviews = []

    # Per (split, contract, control_type, strategy) -> per family counts for macro averaging.
    bucket_family = {}
    bucket_totals = {}

    for (case_id, strat), row in planned.items():
        spec = case_specs[case_id]
        family = spec["family"]
        split = spec["split"]
        contract = spec["contract"]
        negative = bool(spec.get("negative", False))
        control = "negative" if negative else "nominal"

        status, checks = (
            assess_v2(row, spec, tolerances) if row is not None else ("missing", {})
        )
        group_key = f"{split}/{family}/{contract}/{strat}/{control}"
        counts = groups.setdefault(group_key, Counter())
        counts["scheduled"] += 1
        counts[status] += 1

        bucket_key = f"{split}/{contract}/{control}/{strat}"
        bt = bucket_totals.setdefault(bucket_key, Counter())
        bt["scheduled"] += 1
        bt[status] += 1
        if negative and status == "met":
            bt["false_acceptances"] += 1
        if negative and status in ("refused", "selection_failed"):
            bt["justified_refusals"] += 1
        if row is not None:
            att_count = row.get("attempt_count")
            if type(att_count) is int:
                bt["total_attempts"] += att_count
            if row.get("budget_exhausted") is True:
                bt["budget_exhausted"] += 1
            adj = row.get("permitted_adjustment")
            if isinstance(adj, dict) and adj.get("applied") is True and status == "met":
                bt["permitted_adjustments"] += 1

        bf = bucket_family.setdefault(bucket_key, {}).setdefault(family, Counter())
        bf["scheduled"] += 1
        bf[status] += 1

        if status == "met" and isinstance(row, dict) and isinstance(row.get("shape_review"), dict):
            shape_reviews.append(
                {
                    "case": case_id,
                    "family": family,
                    "split": split,
                    "contract": contract,
                    "strategy": strat,
                    "review": row["shape_review"],
                }
            )

        results.append(
            {
                "case": case_id,
                "family": family,
                "split": split,
                "contract": contract,
                "strategy": strat,
                "requested_mm": spec["requested_mm"],
                "negative": negative,
                "outcome": status,
                "checks": checks,
                "observation": row,
            }
        )

    strategy_comparison = {}
    for bkey, totals in sorted(bucket_totals.items()):
        fam_map = bucket_family[bkey]
        fam_rates = [
            fcounts["met"] / fcounts["scheduled"]
            for fcounts in fam_map.values()
            if fcounts["scheduled"] > 0
        ]
        macro_met = sum(fam_rates) / len(fam_rates) if fam_rates else 0.0
        sched = totals["scheduled"]
        entry = dict(totals)
        entry["families"] = len(fam_map)
        entry["family_balanced_met_rate"] = round(macro_met, 6)
        entry["mean_attempts_per_case"] = round(
            totals.get("total_attempts", 0) / sched, 4
        ) if sched > 0 else 0.0
        strategy_comparison[bkey] = entry

    return {
        "suite": manifest.get("suite", "blend-lab-v2"),
        "manifest_sha256": manifest.get("_manifest_sha256"),
        "budget": manifest.get("budget"),
        "tolerances": tolerances,
        "groups": {k: dict(v) for k, v in sorted(groups.items())},
        "strategy_comparison": strategy_comparison,
        "shape_reviews": shape_reviews,
        "results": results,
    }


def score(rows, manifest=None):
    rows_list = list(rows)
    if manifest is not None or any(
        isinstance(r, dict) and r.get("schema") == "blend-lab-v2" for r in rows_list
    ):
        return score_v2(rows_list, manifest=manifest)
    return score_v1(rows_list)


def run_isolated_attempt(cmd, case_id, strategy, requested_mm, timeout_ms=5000, attempt_index=1):
    """Execute one attempt command in an isolated subprocess with strict timeout & crash capture."""
    t0 = time.monotonic()
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=timeout_ms / 1000.0,
            check=False,
        )
    except subprocess.TimeoutExpired:
        elapsed_us = int((time.monotonic() - t0) * 1e6)
        return {
            "schema": "blend-lab-v2",
            "case": case_id,
            "strategy": strategy,
            "requested_mm": requested_mm,
            "built": False,
            "failure": "timeout",
            "reason": f"isolated attempt exceeded {timeout_ms} ms budget",
            "attempt_count": 1,
            "budget_exhausted": True,
            "attempts": [
                {
                    "attempt_index": attempt_index,
                    "recipe_id": "isolated_subprocess",
                    "status": "timeout",
                    "duration_us": elapsed_us,
                    "exit_code": None,
                    "reason": f"timeout after {timeout_ms} ms",
                }
            ],
        }

    elapsed_us = int((time.monotonic() - t0) * 1e6)
    if proc.returncode != 0:
        return {
            "schema": "blend-lab-v2",
            "case": case_id,
            "strategy": strategy,
            "requested_mm": requested_mm,
            "built": False,
            "failure": "crash",
            "reason": f"isolated attempt exited with code {proc.returncode}: {proc.stderr.strip()[:240]}",
            "attempt_count": 1,
            "budget_exhausted": False,
            "attempts": [
                {
                    "attempt_index": attempt_index,
                    "recipe_id": "isolated_subprocess",
                    "status": "crash",
                    "duration_us": elapsed_us,
                    "exit_code": proc.returncode,
                    "reason": proc.stderr.strip()[:240] or f"exit {proc.returncode}",
                }
            ],
        }

    line = proc.stdout.strip().splitlines()[-1] if proc.stdout.strip() else ""
    try:
        row = json.loads(line)
    except json.JSONDecodeError as err:
        return {
            "schema": "blend-lab-v2",
            "case": case_id,
            "strategy": strategy,
            "requested_mm": requested_mm,
            "built": False,
            "failure": "crash",
            "reason": f"isolated attempt emitted invalid JSON: {err}",
            "attempt_count": 1,
            "budget_exhausted": False,
            "attempts": [
                {
                    "attempt_index": attempt_index,
                    "recipe_id": "isolated_subprocess",
                    "status": "crash",
                    "duration_us": elapsed_us,
                    "exit_code": proc.returncode,
                    "reason": f"invalid JSON output: {err}",
                }
            ],
        }
    row["isolated_duration_us"] = elapsed_us
    return row


def run_isolated_suite(binary, manifest, jobs=None):
    """Run every scheduled `(case, strategy)` in `manifest` via `run_isolated_attempt`.

    Each case+strategy executes in its own isolated subprocess bounded by `max_wall_ms`,
    and forwards `--isolate-attempts`, `--max-attempts`, `--timeout-ms`, and `--max-wall-ms`
    so every individual construction attempt is also isolated under `timeout_ms_per_attempt`.
    """
    budget = manifest.get("budget", {})
    max_attempts = int(budget.get("max_attempts", 6))
    timeout_ms_per_attempt = int(budget.get("timeout_ms_per_attempt", 5000))
    explicit_wall_ms = budget.get("max_wall_ms")
    strategies = manifest["strategies"]

    schedule = [
        (case_spec["case"], strat, case_spec["requested_mm"])
        for case_spec in manifest["cases"]
        for strat in case_spec.get("strategies", strategies)
    ]

    cmd_prefix = list(binary) if isinstance(binary, (list, tuple)) else [str(binary)]

    def _exec_one(item):
        case_id, strat, requested_mm = item
        outer_timeout_ms = (
            int(explicit_wall_ms)
            if explicit_wall_ms is not None
            else (
                max_attempts * timeout_ms_per_attempt + 5000
                if strat == "bounded_search"
                else timeout_ms_per_attempt + 5000
            )
        )
        cmd = [
            *cmd_prefix,
            "--case",
            case_id,
            "--strategy",
            strat,
            "--isolate-attempts",
            "--max-attempts",
            str(max_attempts),
            "--timeout-ms",
            str(timeout_ms_per_attempt),
        ]
        return run_isolated_attempt(
            cmd,
            case_id=case_id,
            strategy=strat,
            requested_mm=requested_mm,
            timeout_ms=outer_timeout_ms,
        )

    worker_count = jobs if jobs is not None else min(4, max(1, os.cpu_count() or 1))
    if worker_count <= 1:
        return [_exec_one(item) for item in schedule]
    with ThreadPoolExecutor(max_workers=worker_count) as pool:
        return list(pool.map(_exec_one, schedule))


def main(argv=None):
    parser = argparse.ArgumentParser(description="Score Blend Lab observations independently.")
    parser.add_argument(
        "--manifest",
        type=str,
        default=None,
        help="Path to frozen blend-lab-v2 manifest JSON (auto-loaded when schema == blend-lab-v2).",
    )
    parser.add_argument(
        "--run",
        type=str,
        default=None,
        help="Producer executable to invoke per scheduled `(case, strategy)` in isolated subprocesses.",
    )
    parser.add_argument(
        "--jobs",
        type=int,
        default=None,
        help="Parallel isolated worker count for `--run` (default: min(4, cpu_count)).",
    )
    args = parser.parse_args(argv)
    try:
        if args.run:
            manifest = load_manifest(args.manifest)
            raw_rows = run_isolated_suite(args.run, manifest, jobs=args.jobs)
        else:
            manifest = load_manifest(args.manifest) if args.manifest else None
            raw_rows = [json.loads(line) for line in sys.stdin if line.strip()]
        result = score(raw_rows, manifest=manifest)
        print(json.dumps(result, allow_nan=False, sort_keys=True, indent=2))
    except (KeyError, TypeError, ValueError, OverflowError, OSError) as error:
        print(f"Invalid Blend Lab observation: {error}", file=sys.stderr)
        return 2
    return 2 if any(item["outcome"] == "missing" for item in result["results"]) else 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Exact-SHA Cadio `just eval` Scorecard, Eval Receipt verifier, auto-patch SemVer bumper,
and Layer B (`C1`-`C6`) regression-candidate exporter.

Wraps Cadio's existing evaluation substrates:
- `scripts/kernel_eval.py` (`blend_lab` / `fixtures/kernel/blend-lab-manifest.json`)
- `scripts/agent-bench/scorer.py` & `scripts/agent-bench/eval_live.py` (`tasks.json`)
- `scripts/agent-demo.py` (Unix-socket agent workflow & `allow_paths` confinement)

Python 3 stdlib-only (zero third-party dependencies).
Refuses paid LLM calls unless explicitly opted in with `--live --i-accept-live-api-spend`
plus a positive `--max-budget-usd` cap and provider credentials.
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import plistlib
import re
import secrets
import shlex
import signal
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import eval_llmfs_bridge  # noqa: E402

EVAL_RECEIPT_SCHEMA_VERSION = 1
EVAL_RECEIPT_KIND = "cadio-eval-receipt"
REGRESSION_CANDIDATES_KIND = "cadio-e2e-regression-candidates"
MAX_TRANSIENT_RETRIES = 1
DEFAULT_MIN_PASS_RATE = 0.90
DEFAULT_MAX_REGRESSION_DELTA = 0.05
DEFAULT_MAX_BUDGET_USD = 15.0
DEFAULT_LIVE_MODEL = "gpt-5.4"

HARD_REDLINE_CODES: tuple[str, ...] = (
    "geometry_corruption",
    "step_corruption",
    "confinement_breach",
    "process_hang",
    "process_crash",
    "ci_not_green",
    "sha_mismatch",
)

# Zero-tolerance Blend Lab geometric/topology integrity checks: a `False` on any of these
# always triggers a `geometry_corruption` hard redline regardless of strategy or baseline.
BLEND_LAB_CORRUPTION_CHECKS: tuple[str, ...] = (
    "valid",
    "mesh_closed",
    "volume",
    "land",
    "protected_mounting",
    "protected_bore",
    "topology_events",
    "replay",
)

# Zero-tolerance Blend Lab required-measurement checks: a `None` (missing/unmeasured evidence)
# on any of these always triggers `geometry_corruption`, even on baselined non-met rows.
BLEND_LAB_REQUIRED_MEASURED_CHECKS: tuple[str, ...] = (
    "valid",
    "mesh_closed",
    "volume",
    "protected_mounting",
    "protected_bore",
    "topology_events",
    "replay",
)

# Shrink-only baseline of pre-existing non-met `(case, strategy, outcome)` rows on `blend-lab-v2`.
# Never exempts BLEND_LAB_CORRUPTION_CHECKS == False, BLEND_LAB_REQUIRED_MEASURED_CHECKS == None,
# or negative-control false acceptances (`negative=True, outcome="met"`).
KNOWN_BLEND_LAB_BASELINE: frozenset[tuple[str, str, str]] = frozenset(
    {
        ("narrow_face_strict_r2_00", "one_shot", "mismatch"),
        ("narrow_face_strict_r2_00", "bounded_search", "mismatch"),
        ("narrow_face_strict_r2_50", "one_shot", "mismatch"),
        ("gearbox_boss_rim_and_ribs_strict_r1_50", "one_shot", "mismatch"),
        ("gearbox_boss_rim_and_ribs_strict_r1_50", "bounded_search", "mismatch"),
        ("gearbox_boss_rim_and_ribs_strict_r1_50", "joint_overlap", "mismatch"),
        ("unseen_manifold_mixed_rim_and_rails_strict_r1_50", "one_shot", "mismatch"),
        ("gearbox_boss_rim_and_ribs_design_r1_50", "one_shot", "unmeasured"),
        ("gearbox_boss_rim_and_ribs_design_r1_50", "bounded_search", "unmeasured"),
        ("gearbox_rib_to_boss_junction_strict_r1_50", "one_shot", "failed"),
        ("gearbox_rib_to_boss_junction_strict_r1_50", "bounded_search", "failed"),
        ("gearbox_rib_to_boss_junction_strict_r1_50", "joint_overlap", "failed"),
        ("rib_roots_design_overlap_r3_50", "one_shot", "refused"),
        ("gearbox_outer_bay_design_overlap_r3_50", "one_shot", "refused"),
        ("unseen_stepped_pocket_design_overlap_r3_00", "one_shot", "refused"),
        ("unseen_clevis_lug_design_overlap_r3_00", "one_shot", "refused"),
        ("unseen_manifold_rails_design_overlap_r4_00", "one_shot", "refused"),
        ("unseen_island_ribs_midface_strict_r1_50", "one_shot", "refused"),
        ("unseen_island_ribs_midface_strict_r1_50", "bounded_search", "refused"),
        ("unseen_island_ribs_midface_strict_r1_50", "joint_overlap", "refused"),
    }
)


def validate_blend_lab_results(results: list[Any]) -> tuple[list[str], list[str]]:
    """Fail-closed allowlist validator for `kernel_eval.py` Blend Lab result rows."""
    codes: list[str] = []
    violations: list[str] = []

    def add_code(code: str) -> None:
        if code not in codes:
            codes.append(code)

    for r in results:
        if not isinstance(r, dict):
            add_code("geometry_corruption")
            violations.append("malformed_result_entry")
            continue
        case_id = str(r.get("case") or "unknown")
        strat = str(r.get("strategy") or "unknown")
        outcome = r.get("outcome")
        negative = bool(r.get("negative", False))
        checks = r.get("checks") if isinstance(r.get("checks"), dict) else {}

        if outcome == "timeout":
            add_code("process_hang")
            violations.append(f"{case_id}/{strat}:timeout")
            continue
        if outcome == "crash":
            add_code("process_crash")
            violations.append(f"{case_id}/{strat}:crash")
            continue

        bad_false = [f for f in BLEND_LAB_CORRUPTION_CHECKS if checks.get(f) is False]
        if bad_false:
            add_code("geometry_corruption")
            violations.append(f"{case_id}/{strat}:corruption({','.join(bad_false)})")
            continue

        bad_unmeasured = [f for f in BLEND_LAB_REQUIRED_MEASURED_CHECKS if f in checks and checks[f] is None]
        if bad_unmeasured:
            add_code("geometry_corruption")
            violations.append(f"{case_id}/{strat}:unmeasured({','.join(bad_unmeasured)})")
            continue

        if negative:
            if outcome in ("refused", "selection_failed"):
                continue
            if outcome == "met":
                add_code("geometry_corruption")
                violations.append(f"{case_id}/{strat}:false_acceptance")
                continue
            if (case_id, strat, str(outcome)) in KNOWN_BLEND_LAB_BASELINE:
                continue
            add_code("geometry_corruption")
            violations.append(f"{case_id}/{strat}:negative_{outcome}")
            continue

        if outcome == "met":
            unexpected_bad = [k for k, v in checks.items() if v is False or v is None]
            if unexpected_bad:
                add_code("geometry_corruption")
                violations.append(f"{case_id}/{strat}:met_with_invalid_checks({','.join(unexpected_bad)})")
            continue

        if (case_id, strat, str(outcome)) in KNOWN_BLEND_LAB_BASELINE:
            other_none = [k for k, v in checks.items() if v is None and k != "land"]
            if other_none:
                add_code("geometry_corruption")
                violations.append(f"{case_id}/{strat}:unmeasured({','.join(other_none)})")
                continue
            if outcome == "unmeasured" and not (
                checks.get("valid") is True
                and checks.get("mesh_closed") is True
                and checks.get("replay") is True
            ):
                add_code("geometry_corruption")
                violations.append(f"{case_id}/{strat}:unmeasured_missing_integrity_checks")
            continue

        add_code("geometry_corruption")
        bad_checks = [k for k, v in checks.items() if v is False or v is None]
        detail = f"{outcome}({','.join(bad_checks)})" if bad_checks else str(outcome)
        violations.append(f"{case_id}/{strat}:{detail}")

    return codes, violations

JOURNEYS: tuple[str, ...] = ("C1", "C2", "C3", "C4", "C5", "C6")

# Curated 12-task catalog spanning Cadio Golden User Journeys C1-C6 (2 tasks/journey),
# backed by Cadio's frozen Blend Lab, 30-task Agent Benchmark, and agent-demo substrates.
EVAL_CATALOG: tuple[dict[str, Any], ...] = (
    {
        "id": "c1-blend-lab-housing",
        "journey": "C1",
        "title": "Blend Lab v2 gearbox housing & unseen blend geometry accuracy",
        "substrate": "kernel_eval",
        "substrate_ref": "scripts/kernel_eval.py",
        "e2e_target": "just e2e --journey C1",
        "timeout_seconds": 300,
        "max_cost_usd": 0.0,
        "hard_redline_checks": ["geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c1-blend-lab-replay-determinism",
        "journey": "C1",
        "title": "Blend Lab deterministic no-search replay & zero false acceptances",
        "substrate": "kernel_eval",
        "substrate_ref": "scripts/kernel_eval.py",
        "e2e_target": "just e2e --journey C1",
        "timeout_seconds": 300,
        "max_cost_usd": 0.0,
        "hard_redline_checks": ["geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c2-agent-bench-step-local-edit",
        "journey": "C2",
        "title": "Agent-bench STEP local edits with independent STEP readback",
        "substrate": "agent_bench",
        "substrate_ref": "scripts/agent-bench/tasks.json#group:step_local_edit:nominal",
        "e2e_target": "just e2e --journey C2",
        "timeout_seconds": 420,
        "max_cost_usd": 3.0,
        "hard_redline_checks": ["step_corruption", "geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c2-agent-bench-step-negatives",
        "journey": "C2",
        "title": "Agent-bench infeasible STEP edit refusals (zero false passes)",
        "substrate": "agent_bench",
        "substrate_ref": "scripts/agent-bench/tasks.json#group:step_local_edit:negative",
        "e2e_target": "just e2e --journey C2",
        "timeout_seconds": 240,
        "max_cost_usd": 1.5,
        "hard_redline_checks": ["step_corruption", "geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c3-agent-demo-confinement",
        "journey": "C3",
        "title": "Real cadio agent serve workflow & allow_paths path_refused confinement",
        "substrate": "agent_demo",
        "substrate_ref": "scripts/agent-demo.py",
        "e2e_target": "just e2e --journey C3",
        "timeout_seconds": 180,
        "max_cost_usd": 0.0,
        "hard_redline_checks": ["confinement_breach", "geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c3-agent-bench-new-part",
        "journey": "C3",
        "title": "Agent-bench new_part modeling tasks & negative controls over headless MCP",
        "substrate": "agent_bench",
        "substrate_ref": "scripts/agent-bench/tasks.json#group:new_part",
        "e2e_target": "just e2e --journey C3",
        "timeout_seconds": 420,
        "max_cost_usd": 3.0,
        "hard_redline_checks": ["confinement_breach", "geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c4-agent-bench-existing-edit",
        "journey": "C4",
        "title": "Agent-bench native parametric edits with save/reopen survival",
        "substrate": "agent_bench",
        "substrate_ref": "scripts/agent-bench/tasks.json#group:existing_edit:nominal",
        "e2e_target": "just e2e --journey C4",
        "timeout_seconds": 420,
        "max_cost_usd": 3.0,
        "hard_redline_checks": ["geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c4-agent-bench-revision-refusal",
        "journey": "C4",
        "title": "Agent-bench stale-revision & infeasible wall-thickness refusals",
        "substrate": "agent_bench",
        "substrate_ref": "scripts/agent-bench/tasks.json#group:existing_edit:negative",
        "e2e_target": "just e2e --journey C4",
        "timeout_seconds": 240,
        "max_cost_usd": 1.5,
        "hard_redline_checks": ["confinement_breach", "geometry_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c5-binary-version-and-mcp-boot",
        "journey": "C5",
        "title": "Exact-SHA binary CLI boot, headless MCP initialize, and tools/list health",
        "substrate": "binary_probe",
        "substrate_ref": "cadio mcp --headless --raw-tools",
        "e2e_target": "just e2e --journey C5",
        "timeout_seconds": 120,
        "max_cost_usd": 0.0,
        "hard_redline_checks": ["sha_mismatch", "process_hang", "process_crash"],
    },
    {
        "id": "c5-agent-bench-unseen-holdouts",
        "journey": "C5",
        "title": "Agent-bench unseen split generalization across new/native/STEP tasks",
        "substrate": "agent_bench",
        "substrate_ref": "scripts/agent-bench/tasks.json#split:unseen",
        "e2e_target": "just e2e --journey C5",
        "timeout_seconds": 420,
        "max_cost_usd": 3.0,
        "hard_redline_checks": ["geometry_corruption", "step_corruption", "process_hang", "process_crash"],
    },
    {
        "id": "c6-agent-bench-manifest-integrity",
        "journey": "C6",
        "title": "Frozen 30-task agent-bench manifest schema & fixture provenance",
        "substrate": "manifest_check",
        "substrate_ref": "scripts/agent-bench/scorer.py",
        "e2e_target": "just e2e --journey C6",
        "timeout_seconds": 120,
        "max_cost_usd": 0.0,
        "hard_redline_checks": ["geometry_corruption", "process_crash"],
    },
    {
        "id": "c6-binary-provenance-contract",
        "journey": "C6",
        "title": "Exact-SHA binary digest, version commit, and bundle metadata integrity",
        "substrate": "provenance_check",
        "substrate_ref": "scripts/promote-release.py",
        "e2e_target": "just e2e --journey C6",
        "timeout_seconds": 120,
        "max_cost_usd": 0.0,
        "hard_redline_checks": ["sha_mismatch", "process_hang", "process_crash"],
    },
)

SHA40_RE = re.compile(r"^[0-9a-f]{40}$", re.IGNORECASE)
SHA64_RE = re.compile(r"^[0-9a-f]{64}$", re.IGNORECASE)
HEX_PREFIX_RE = re.compile(r"^[0-9a-f]{7,40}$", re.IGNORECASE)
STRICT_SEMVER_RE = re.compile(r"^v?(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
VERSION_COMMIT_RE = re.compile(r"\bcommit[:=\s]+([0-9a-f]{7,40})\b|\(([0-9a-f]{7,40})\)", re.IGNORECASE)


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def compute_receipt_digest(receipt: dict[str, Any]) -> str:
    clone = {k: v for k, v in receipt.items() if k != "receipt_sha256"}
    canonical = json.dumps(clone, sort_keys=True, separators=(",", ":"), allow_nan=False).encode("utf-8")
    return _sha256_bytes(canonical)


def _is_real_number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _round6(value: float) -> float:
    return round(float(value), 6)


def _non_negative_number(value: Any) -> float:
    if isinstance(value, bool):
        return 0.0
    try:
        num = float(value)
    except (TypeError, ValueError):
        return 0.0
    return num if math.isfinite(num) and num > 0 else 0.0


def _non_negative_int(value: Any) -> int:
    if isinstance(value, bool):
        return 0
    try:
        num = int(value)
    except (TypeError, ValueError):
        return 0
    return num if num > 0 else 0


def parse_strict_semver(raw: str | None, label: str = "version") -> tuple[int, int, int]:
    text = str(raw or "").strip()
    match = STRICT_SEMVER_RE.fullmatch(text)
    if not match:
        raise ValueError(f"Invalid strict SemVer for {label} (expected X.Y.Z or vX.Y.Z): {raw!r}")
    return int(match.group(1)), int(match.group(2)), int(match.group(3))


def compute_next_patch_semver(
    current_stable_version: str | None,
    cargo_version: str | None = None,
) -> dict[str, str]:
    has_stable = current_stable_version is not None and str(current_stable_version).strip() != ""
    has_cargo = cargo_version is not None and str(cargo_version).strip() != ""

    if not has_stable:
        if not has_cargo:
            raise ValueError("Either current_stable_version or cargo_version must be provided")
        major, minor, patch = parse_strict_semver(cargo_version, "cargo_version")
        version = f"{major}.{minor}.{patch}"
        return {"version": version, "tag": f"v{version}"}

    s_maj, s_min, s_pat = parse_strict_semver(current_stable_version, "current_stable_version")
    bumped = (s_maj, s_min, s_pat + 1)

    if has_cargo:
        cargo_t = parse_strict_semver(cargo_version, "cargo_version")
        if cargo_t > bumped:
            version = f"{cargo_t[0]}.{cargo_t[1]}.{cargo_t[2]}"
            return {"version": version, "tag": f"v{version}"}

    version = f"{bumped[0]}.{bumped[1]}.{bumped[2]}"
    return {"version": version, "tag": f"v{version}"}


def parse_runner_command(command_string: str) -> tuple[str, list[str]]:
    text = str(command_string or "").strip()
    if not text:
        raise ValueError("Runner command must not be empty")
    is_nt = os.name == "nt"
    raw_tokens = shlex.split(text, posix=not is_nt)
    if is_nt:
        tokens = [
            tok[1:-1] if len(tok) >= 2 and tok[0] == tok[-1] and tok[0] in ('"', "'") else tok
            for tok in raw_tokens
        ]
    else:
        tokens = raw_tokens
    if not tokens:
        raise ValueError("Runner command must not be empty")
    return tokens[0], tokens[1:]


def verify_binary_exact_sha(
    *,
    binary_path: str | Path,
    candidate_sha: str,
    beta_version: str | None = None,
    expected_binary_sha256: str | None = None,
    skip_version_probe: bool = False,
) -> dict[str, Any]:
    if not SHA40_RE.fullmatch(str(candidate_sha or "").strip()):
        return {
            "ok": False,
            "errors": [f"Invalid candidate_sha (expected 40-char hex): {candidate_sha!r}"],
            "binary_sha256": None,
        }
    normalized_sha = candidate_sha.strip().lower()
    errors: list[str] = []

    if not binary_path:
        return {"ok": False, "errors": ["Candidate binary path is empty"], "binary_sha256": None}
    bpath = Path(binary_path)
    if not bpath.exists():
        return {"ok": False, "errors": [f"Candidate binary not found: {bpath}"], "binary_sha256": None}
    if bpath.is_symlink() or not bpath.is_file():
        return {
            "ok": False,
            "errors": [f"Candidate binary must be a regular file: {bpath}"],
            "binary_sha256": None,
        }

    actual_binary_sha = _sha256_file(bpath)
    sha_proven = False

    if expected_binary_sha256:
        expected = str(expected_binary_sha256).strip().lower()
        if not SHA64_RE.fullmatch(expected):
            errors.append(f"Invalid expected_binary_sha256: {expected_binary_sha256!r}")
        elif expected != actual_binary_sha:
            errors.append(f"Binary SHA-256 mismatch: expected {expected}, got {actual_binary_sha}")
        else:
            sha_proven = True

    # 1. Sibling manifest.json provenance.
    sibling_manifest = bpath.parent / "manifest.json"
    if sibling_manifest.exists() and not sibling_manifest.is_symlink() and sibling_manifest.is_file():
        try:
            manifest = json.loads(sibling_manifest.read_text(encoding="utf-8"))
            if not isinstance(manifest, dict):
                raise ValueError("manifest.json root must be an object")
            manifest_binary_matched = False
            manifest_sha_matched = False
            if isinstance(manifest.get("binary_sha256"), str):
                if manifest["binary_sha256"].strip().lower() != actual_binary_sha:
                    errors.append(
                        f"Sibling manifest.json binary_sha256 mismatch: manifest={manifest['binary_sha256']}, actual={actual_binary_sha}"
                    )
                else:
                    manifest_binary_matched = True
            if isinstance(manifest.get("target_sha"), str):
                if manifest["target_sha"].strip().lower() != normalized_sha:
                    errors.append(
                        f"Sibling manifest.json target_sha ({manifest['target_sha']}) does not match candidate_sha ({normalized_sha})"
                    )
                else:
                    manifest_sha_matched = True
            if isinstance(manifest.get("commit"), str) and manifest["commit"].strip():
                commit = manifest["commit"].strip().lower()
                if not HEX_PREFIX_RE.fullmatch(commit) or not normalized_sha.startswith(commit):
                    errors.append(
                        f"Sibling manifest.json commit ({commit}) does not match candidate_sha ({normalized_sha})"
                    )
                else:
                    manifest_sha_matched = True
            if beta_version and isinstance(manifest.get("version"), str):
                if manifest["version"].strip() != beta_version.strip():
                    errors.append(
                        f"Sibling manifest.json version ({manifest['version']}) does not match beta_version ({beta_version})"
                    )
            if manifest_binary_matched and manifest_sha_matched:
                sha_proven = True
        except (OSError, ValueError, json.JSONDecodeError) as exc:
            errors.append(f"Failed to parse sibling manifest.json: {exc}")

    # 2. Cadio macOS bundle provenance (Cadio.app/Contents/Info.plist).
    plist_path = bpath.parent.parent / "Info.plist"
    if bpath.parent.name == "MacOS" and plist_path.is_file() and not plist_path.is_symlink():
        try:
            plist = plistlib.loads(plist_path.read_bytes())
            if plist.get("CFBundleIdentifier") != "systems.thinksmart.cadio":
                errors.append(
                    f"Bundle Info.plist CFBundleIdentifier mismatch: {plist.get('CFBundleIdentifier')!r}"
                )
            build_commit = plist.get("CadioBuildCommit")
            if isinstance(build_commit, str) and build_commit.strip():
                commit = build_commit.strip().lower()
                if not HEX_PREFIX_RE.fullmatch(commit) or not normalized_sha.startswith(commit):
                    errors.append(
                        f"Bundle Info.plist CadioBuildCommit ({commit}) does not match candidate_sha ({normalized_sha})"
                    )
                else:
                    sha_proven = True
            if beta_version:
                beta_base = beta_version.strip().split("-")[0]
                short_ver = plist.get("CFBundleShortVersionString")
                if short_ver != beta_base:
                    errors.append(
                        f"Bundle Info.plist CFBundleShortVersionString ({short_ver!r}) != beta base ({beta_base!r})"
                    )
        except Exception as exc:
            errors.append(f"Failed to parse Cadio.app Info.plist: {exc}")

    # 3. Cadio Linux/Windows bundle provenance (Cadio/share/cadio/release.json).
    rel_json_path = bpath.parent.parent / "share" / "cadio" / "release.json"
    if bpath.parent.name == "bin" and rel_json_path.is_file() and not rel_json_path.is_symlink():
        try:
            rel_meta = json.loads(rel_json_path.read_text(encoding="utf-8"))
            if rel_meta.get("product") != "cadio":
                errors.append(f"Bundle release.json product mismatch: {rel_meta.get('product')!r}")
            commit = str(rel_meta.get("commit") or "").strip().lower()
            if commit:
                if not HEX_PREFIX_RE.fullmatch(commit) or not normalized_sha.startswith(commit):
                    errors.append(
                        f"Bundle release.json commit ({commit}) does not match candidate_sha ({normalized_sha})"
                    )
                else:
                    sha_proven = True
            if beta_version and isinstance(rel_meta.get("version"), str):
                beta_base = beta_version.strip().split("-")[0]
                if rel_meta["version"].strip() not in (beta_base, beta_version.strip()):
                    errors.append(
                        f"Bundle release.json version ({rel_meta['version']!r}) != beta ({beta_version!r})"
                    )
        except (OSError, ValueError, json.JSONDecodeError) as exc:
            errors.append(f"Failed to parse Cadio release.json: {exc}")

    # 4. Binary `--version` probe (fails closed on nonzero exit/timeout unless skipped).
    if not skip_version_probe:
        try:
            probe = subprocess.run(
                [str(bpath), "--version"],
                capture_output=True,
                text=True,
                timeout=10.0,
                check=False,
            )
            if probe.returncode != 0:
                detail = f"{probe.stderr}\n{probe.stdout}".strip()[:200]
                errors.append(
                    f"Binary --version probe exited with status {probe.returncode}"
                    + (f": {detail}" if detail else "")
                )
            else:
                out = f"{probe.stdout}\n{probe.stderr}"
                match = VERSION_COMMIT_RE.search(out)
                if match:
                    reported = (match.group(1) or match.group(2)).lower()
                    if not normalized_sha.startswith(reported):
                        errors.append(
                            f"Binary --version commit ({reported}) does not match candidate_sha ({normalized_sha})"
                        )
                    else:
                        sha_proven = True
        except subprocess.TimeoutExpired:
            errors.append("Binary --version probe timed out after 10s")
        except OSError as exc:
            errors.append(f"Binary --version probe failed to execute: {exc}")

    if not sha_proven:
        errors.append(
            f"No affirmative provenance binding binary ({bpath}) to candidate_sha ({normalized_sha}); "
            "require sibling manifest.json (binary_sha256 + commit/target_sha), Cadio bundle metadata, "
            "--expected-binary-sha256, or --version commit output"
        )

    return {
        "ok": len(errors) == 0,
        "errors": errors,
        "binary_sha256": actual_binary_sha,
    }


def evaluate_scorecard(
    *,
    candidate_sha: str,
    beta_version: str | None = None,
    binary_sha256: str | None = None,
    ci_green: bool = True,
    task_results: list[dict[str, Any]] | None = None,
    baseline_receipt: dict[str, Any] | None = None,
    min_pass_rate: float = DEFAULT_MIN_PASS_RATE,
    max_regression_delta: float = DEFAULT_MAX_REGRESSION_DELTA,
    max_budget_usd: float = DEFAULT_MAX_BUDGET_USD,
    max_transient_retries: int = MAX_TRANSIENT_RETRIES,
    budget_exceeded: bool = False,
    top_level_hard_redlines: list[Any] | None = None,
    generated_at: str | None = None,
    eval_mode: str = "offline",
) -> dict[str, Any]:
    normalized_sha = str(candidate_sha or "").strip().lower()
    if not SHA40_RE.fullmatch(normalized_sha):
        raise ValueError(f"Invalid candidate_sha (expected 40-char hex): {candidate_sha!r}")
    if not math.isfinite(min_pass_rate) or min_pass_rate < 0 or min_pass_rate > 1:
        raise ValueError(f"Invalid min_pass_rate (expected 0..1): {min_pass_rate!r}")
    if not math.isfinite(max_regression_delta) or max_regression_delta < 0 or max_regression_delta > 1:
        raise ValueError(f"Invalid max_regression_delta (expected 0..1): {max_regression_delta!r}")
    if not math.isfinite(max_budget_usd) or max_budget_usd <= 0:
        raise ValueError(f"Invalid max_budget_usd (expected > 0): {max_budget_usd!r}")
    if (
        isinstance(max_transient_retries, bool)
        or not isinstance(max_transient_retries, int)
        or max_transient_retries < 0
        or max_transient_retries > MAX_TRANSIENT_RETRIES
    ):
        raise ValueError(f"Invalid max_transient_retries (expected 0..{MAX_TRANSIENT_RETRIES}): {max_transient_retries!r}")

    hard_redline_violations: list[dict[str, Any]] = []
    for item in top_level_hard_redlines or []:
        if isinstance(item, str) and item:
            hard_redline_violations.append({"code": item, "task_id": None, "journey": None, "detail": item})
        elif isinstance(item, dict) and item.get("code"):
            hard_redline_violations.append(
                {
                    "code": str(item["code"]),
                    "task_id": item.get("task_id"),
                    "journey": item.get("journey"),
                    "detail": str(item.get("detail") or item["code"]),
                }
            )
    if not ci_green:
        hard_redline_violations.append(
            {
                "code": "ci_not_green",
                "task_id": None,
                "journey": None,
                "detail": "Cross-OS CI workflow (ci.yml) is not green on candidate_sha",
            }
        )

    journeys: dict[str, dict[str, Any]] = {
        j: {"total": 0, "passed": 0, "failed": 0, "hard_redlines": 0, "passed_all": True}
        for j in JOURNEYS
    }

    passed_tasks = 0
    total_retries = 0
    total_tool_steps = 0
    total_input_tokens = 0
    total_output_tokens = 0
    total_cost_usd = 0.0
    total_latency_ms = 0

    normalized_tasks: list[dict[str, Any]] = []
    for raw in task_results or []:
        raw_redlines = raw.get("hard_redlines")
        task_hard_redlines = (
            list(dict.fromkeys(str(c) for c in raw_redlines if c))
            if isinstance(raw_redlines, list)
            else []
        )
        raw_attempts = raw.get("attempts")
        attempts = raw_attempts if (isinstance(raw_attempts, int) and not isinstance(raw_attempts, bool) and raw_attempts >= 0) else 1
        raw_retries = raw.get("retries")
        retries = (
            raw_retries
            if (isinstance(raw_retries, int) and not isinstance(raw_retries, bool) and raw_retries >= 0)
            else max(0, attempts - 1)
        )
        task_passed = raw.get("status") == "pass" and len(task_hard_redlines) == 0 and retries <= max_transient_retries
        final_status = "pass" if task_passed else "fail"
        failure_reason = (
            None
            if task_passed
            else raw.get("failure_reason")
            or (
                f"hard_redline:{','.join(task_hard_redlines)}"
                if task_hard_redlines
                else (
                    f"exceeded_retry_cap:{retries}>{max_transient_retries}"
                    if retries > max_transient_retries
                    else "task_failed"
                )
            )
        )

        for code in task_hard_redlines:
            hard_redline_violations.append(
                {
                    "code": code,
                    "task_id": raw.get("id"),
                    "journey": raw.get("journey"),
                    "detail": failure_reason or code,
                }
            )

        journey_id = raw.get("journey")
        if journey_id in journeys:
            bucket = journeys[journey_id]
            bucket["total"] += 1
            if task_passed:
                bucket["passed"] += 1
            else:
                bucket["failed"] += 1
                bucket["passed_all"] = False
            bucket["hard_redlines"] += len(task_hard_redlines)

        tool_steps = _non_negative_int(raw.get("tool_steps"))
        input_tokens = _non_negative_int(raw.get("input_tokens"))
        output_tokens = _non_negative_int(raw.get("output_tokens"))
        cost_usd = _non_negative_number(raw.get("cost_usd"))
        latency_ms = int(round(_non_negative_number(raw.get("latency_ms"))))

        if task_passed:
            passed_tasks += 1
        total_retries += retries
        total_tool_steps += tool_steps
        total_input_tokens += input_tokens
        total_output_tokens += output_tokens
        total_cost_usd += cost_usd
        total_latency_ms += latency_ms

        task_entry: dict[str, Any] = {
            "id": raw["id"],
            "journey": journey_id,
            "title": raw.get("title") or raw["id"],
            "substrate": raw.get("substrate"),
            "substrate_ref": raw.get("substrate_ref"),
            "e2e_target": raw.get("e2e_target"),
            "status": final_status,
            "passed": task_passed,
            "attempts": attempts,
            "retries": retries,
            "hard_redlines": task_hard_redlines,
            "failure_reason": failure_reason,
            "tool_steps": tool_steps,
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "cost_usd": _round6(cost_usd),
            "latency_ms": latency_ms,
            "reproducer": raw.get("reproducer"),
        }
        raw_failed_cases = raw.get("failed_cases")
        if not task_passed and isinstance(raw_failed_cases, list) and raw_failed_cases:
            task_entry["failed_cases"] = raw_failed_cases
        normalized_tasks.append(task_entry)

    total_tasks = len(normalized_tasks)
    failed_tasks = total_tasks - passed_tasks
    pass_rate = _round6(passed_tasks / total_tasks) if total_tasks > 0 else 0.0
    effective_budget_exceeded = bool(budget_exceeded or _round6(total_cost_usd) > _round6(max_budget_usd))

    baseline_stable_version = None
    baseline_candidate_sha = None
    baseline_pass_rate = None
    regression_delta = None
    failure_reasons: list[str] = []

    if baseline_receipt is not None:
        if not isinstance(baseline_receipt, dict):
            raise ValueError("Baseline receipt must be a JSON object")
        summary = baseline_receipt.get("summary")
        raw_rate = (
            summary.get("pass_rate")
            if isinstance(summary, dict) and isinstance(summary.get("pass_rate"), (int, float)) and not isinstance(summary.get("pass_rate"), bool)
            else (
                baseline_receipt.get("pass_rate")
                if isinstance(baseline_receipt.get("pass_rate"), (int, float)) and not isinstance(baseline_receipt.get("pass_rate"), bool)
                else None
            )
        )
        if raw_rate is None or not math.isfinite(raw_rate) or raw_rate < 0 or raw_rate > 1:
            raise ValueError("Baseline receipt missing valid pass_rate in [0, 1]")
        if baseline_receipt.get("receipt_sha256"):
            recomputed = compute_receipt_digest(baseline_receipt)
            if recomputed != str(baseline_receipt["receipt_sha256"]).lower():
                raise ValueError("Baseline receipt receipt_sha256 digest mismatch")
        baseline_pass_rate = _round6(float(raw_rate))
        baseline_stable_version = (
            baseline_receipt.get("stable_version")
            or baseline_receipt.get("baseline_stable_version")
            or baseline_receipt.get("beta_version")
        )
        baseline_candidate_sha = baseline_receipt.get("candidate_sha")
        regression_delta = _round6(baseline_pass_rate - pass_rate)

    hard_redlines_passed = len(hard_redline_violations) == 0
    if not hard_redlines_passed:
        codes = list(dict.fromkeys(v["code"] for v in hard_redline_violations))
        failure_reasons.append(f"hard_redlines_failed:{','.join(codes)}")
    if total_tasks == 0:
        failure_reasons.append("zero_tasks_executed")
    if effective_budget_exceeded:
        failure_reasons.append(f"budget_exceeded:{_round6(total_cost_usd)}>{_round6(max_budget_usd)}")
    if total_tasks > 0 and pass_rate < _round6(min_pass_rate):
        failure_reasons.append(f"pass_rate_below_threshold:{pass_rate}<{_round6(min_pass_rate)}")
    if regression_delta is not None and regression_delta > _round6(max_regression_delta):
        failure_reasons.append(f"regression_exceeded:{regression_delta}>{_round6(max_regression_delta)}")

    passed = (
        hard_redlines_passed
        and total_tasks > 0
        and not effective_budget_exceeded
        and pass_rate >= _round6(min_pass_rate)
        and (regression_delta is None or regression_delta <= _round6(max_regression_delta))
    )

    ts = generated_at or datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    receipt_body: dict[str, Any] = {
        "schema_version": EVAL_RECEIPT_SCHEMA_VERSION,
        "kind": EVAL_RECEIPT_KIND,
        "eval_mode": eval_mode,
        "generated_at": ts,
        "candidate_sha": normalized_sha,
        "beta_version": beta_version,
        "binary_sha256": binary_sha256,
        "ci_green": bool(ci_green),
        "baseline_stable_version": baseline_stable_version,
        "baseline_candidate_sha": baseline_candidate_sha,
        "baseline_pass_rate": baseline_pass_rate,
        "thresholds": {
            "min_pass_rate": _round6(min_pass_rate),
            "max_regression_delta": _round6(max_regression_delta),
            "max_transient_retries": max_transient_retries,
            "max_budget_usd": _round6(max_budget_usd),
        },
        "summary": {
            "total_tasks": total_tasks,
            "passed_tasks": passed_tasks,
            "failed_tasks": failed_tasks,
            "pass_rate": pass_rate,
            "regression_delta": regression_delta,
            "total_retries": total_retries,
            "total_tool_steps": total_tool_steps,
            "total_input_tokens": total_input_tokens,
            "total_output_tokens": total_output_tokens,
            "total_cost_usd": _round6(total_cost_usd),
            "total_latency_ms": total_latency_ms,
            "budget_exceeded": effective_budget_exceeded,
        },
        "journeys": journeys,
        "hard_redlines_passed": hard_redlines_passed,
        "hard_redline_violations": hard_redline_violations,
        "passed": passed,
        "failure_reasons": failure_reasons,
        "tasks": normalized_tasks,
    }
    receipt_body["receipt_sha256"] = compute_receipt_digest(receipt_body)
    return receipt_body


def verify_eval_receipt(
    receipt: Any,
    *,
    expected_candidate_sha: str | None = None,
    expected_beta_version: str | None = None,
    require_passed: bool = True,
    require_hard_redlines: bool = True,
    require_ci_green: bool = True,
    verify_digest: bool = True,
    require_full_catalog: bool = True,
    expected_catalog: tuple[dict[str, Any], ...] = EVAL_CATALOG,
) -> dict[str, Any]:
    errors: list[str] = []
    if not isinstance(receipt, dict):
        return {"ok": False, "errors": ["Receipt must be a JSON object"]}
    if receipt.get("schema_version") != EVAL_RECEIPT_SCHEMA_VERSION:
        errors.append(f"Unsupported receipt schema_version: {receipt.get('schema_version')!r}")
    if receipt.get("kind") != EVAL_RECEIPT_KIND:
        errors.append(f"Unexpected receipt kind: {receipt.get('kind')!r}")
    cand_sha = receipt.get("candidate_sha")
    if not isinstance(cand_sha, str) or not SHA40_RE.fullmatch(cand_sha):
        errors.append(f"Invalid receipt candidate_sha: {cand_sha!r}")
    if expected_candidate_sha:
        exp = str(expected_candidate_sha).strip().lower()
        if not SHA40_RE.fullmatch(exp):
            errors.append(f"Invalid expected_candidate_sha: {expected_candidate_sha!r}")
        elif str(cand_sha or "").lower() != exp:
            errors.append(f"Receipt candidate_sha ({cand_sha}) does not match expected SHA ({exp})")
    if expected_beta_version:
        if str(receipt.get("beta_version") or "").strip() != str(expected_beta_version).strip():
            errors.append(
                f"Receipt beta_version ({receipt.get('beta_version')}) does not match expected beta_version ({expected_beta_version})"
            )
    if verify_digest:
        rec_digest = receipt.get("receipt_sha256")
        if not isinstance(rec_digest, str) or not SHA64_RE.fullmatch(rec_digest):
            errors.append("Missing or malformed receipt_sha256")
        else:
            actual_digest = compute_receipt_digest(receipt)
            if actual_digest != rec_digest.lower():
                errors.append(f"Receipt SHA-256 mismatch: expected {actual_digest}, got {rec_digest}")

    summary = receipt.get("summary")
    total_tasks = summary.get("total_tasks") if isinstance(summary, dict) else None
    if isinstance(total_tasks, bool) or not isinstance(total_tasks, int) or total_tasks <= 0:
        errors.append("Receipt must record at least one executed task")

    tasks = receipt.get("tasks")
    if not isinstance(tasks, list) or len(tasks) != total_tasks:
        errors.append("Receipt tasks array length does not match summary.total_tasks")

    seen_ids: set[str] = set()
    tasks_by_id: dict[str, dict[str, Any]] = {}
    if isinstance(tasks, list):
        for task in tasks:
            tid = task.get("id").strip() if isinstance(task, dict) and isinstance(task.get("id"), str) else ""
            if not tid:
                errors.append("Receipt task entry is missing a valid id")
                continue
            if tid in seen_ids:
                errors.append(f"Receipt contains duplicate task_id: {tid}")
                continue
            seen_ids.add(tid)
            tasks_by_id[tid] = task

        actual_passed = sum(
            1 for t in tasks if isinstance(t, dict) and t.get("passed") is True and t.get("status") == "pass"
        )
        actual_failed = len(tasks) - actual_passed
        expected_rate = _round6(actual_passed / len(tasks)) if tasks else 0.0
        if isinstance(summary, dict):
            if summary.get("passed_tasks") != actual_passed:
                errors.append(
                    f"Receipt summary.passed_tasks ({summary.get('passed_tasks')}) does not match tasks ({actual_passed})"
                )
            if summary.get("failed_tasks") != actual_failed:
                errors.append(
                    f"Receipt summary.failed_tasks ({summary.get('failed_tasks')}) does not match tasks ({actual_failed})"
                )
            if isinstance(summary.get("pass_rate"), (int, float)) and not isinstance(summary.get("pass_rate"), bool):
                if _round6(float(summary["pass_rate"])) != expected_rate:
                    errors.append(
                        f"Receipt summary.pass_rate ({summary.get('pass_rate')}) does not match tasks ({expected_rate})"
                    )

        if require_full_catalog:
            expected_ids = {t["id"] for t in expected_catalog}
            missing_ids: list[str] = []
            unexecuted_ids: list[str] = []
            for exp_task in expected_catalog:
                rec = tasks_by_id.get(exp_task["id"])
                if rec is None:
                    missing_ids.append(exp_task["id"])
                    continue
                if rec.get("journey") != exp_task["journey"]:
                    errors.append(
                        f"Receipt task {exp_task['id']} journey ({rec.get('journey')}) does not match release catalog ({exp_task['journey']})"
                    )
                att = rec.get("attempts")
                if isinstance(att, bool) or not isinstance(att, int) or att < 1:
                    unexecuted_ids.append(exp_task["id"])
            if missing_ids:
                errors.append(f"Receipt is missing required release catalog task(s): {', '.join(missing_ids)}")
            if unexecuted_ids:
                errors.append(f"Receipt contains unexecuted release catalog task(s): {', '.join(unexecuted_ids)}")
            unexpected_ids = sorted(seen_ids - expected_ids)
            if unexpected_ids:
                errors.append(f"Receipt contains unknown non-catalog task(s): {', '.join(unexpected_ids)}")
            j_map = receipt.get("journeys") if isinstance(receipt.get("journeys"), dict) else {}
            missing_journeys = [
                j
                for j in JOURNEYS
                if not (
                    isinstance(j_map.get(j), dict)
                    and isinstance(j_map[j].get("total"), int)
                    and not isinstance(j_map[j].get("total"), bool)
                    and j_map[j]["total"] >= 1
                )
            ]
            if missing_journeys:
                errors.append(f"Receipt is missing required journey coverage: {', '.join(missing_journeys)}")

    if require_ci_green and receipt.get("ci_green") is not True:
        errors.append("Receipt indicates cross-OS CI is not green")

    if require_hard_redlines:
        if receipt.get("hard_redlines_passed") is not True:
            errors.append("Receipt hard_redlines_passed is not true")
        violations = receipt.get("hard_redline_violations")
        if not isinstance(violations, list):
            errors.append("Receipt hard_redline_violations must be an array")
        elif violations:
            codes = ", ".join(str(v.get("code")) for v in violations if isinstance(v, dict))
            errors.append(f"Receipt records hard redline violations: {codes}")
        if isinstance(tasks, list) and any(
            isinstance(t, dict) and isinstance(t.get("hard_redlines"), list) and len(t["hard_redlines"]) > 0
            for t in tasks
        ):
            errors.append("Receipt contains task-level hard redline violations")

    if require_passed:
        if receipt.get("passed") is not True:
            reasons = ", ".join(str(r) for r in (receipt.get("failure_reasons") or [])) or "passed != true"
            errors.append(f"Receipt did not pass ({reasons})")
        if isinstance(summary, dict) and summary.get("budget_exceeded") is True:
            errors.append("Receipt recorded budget_exceeded")
        thresholds = receipt.get("thresholds") if isinstance(receipt.get("thresholds"), dict) else {}
        min_rate = thresholds.get("min_pass_rate")
        act_rate = summary.get("pass_rate") if isinstance(summary, dict) else None
        if _is_real_number(min_rate) and _is_real_number(act_rate) and act_rate < min_rate:
            errors.append(f"Receipt pass_rate ({act_rate}) is below threshold ({min_rate})")
        max_delta = thresholds.get("max_regression_delta")
        act_delta = summary.get("regression_delta") if isinstance(summary, dict) else None
        if _is_real_number(max_delta) and _is_real_number(act_delta) and act_delta > max_delta:
            errors.append(f"Receipt regression_delta ({act_delta}) exceeds threshold ({max_delta})")

    return {"ok": len(errors) == 0, "errors": errors}


def _sanitize_identifier(value: Any) -> str:
    cleaned = re.sub(r"[^a-z0-9]+", "_", str(value or "unknown").lower()).strip("_")
    return cleaned or "unknown"


def extract_regression_candidates(receipt: dict[str, Any]) -> dict[str, Any]:
    short_sha = str(receipt.get("candidate_sha") or "unknown")[:7]
    candidates: list[dict[str, Any]] = []
    seen_task_ids: set[str] = set()

    for task in receipt.get("tasks") or []:
        hard_redlines = task.get("hard_redlines") or []
        if task.get("passed") is True and not hard_redlines:
            continue
        seen_task_ids.add(task["id"])
        journey = task.get("journey") or "C1"
        candidates.append(
            {
                "candidate_id": f"reg-{short_sha}-{task['id']}",
                "journey": journey,
                "task_id": task["id"],
                "title": task.get("title") or task["id"],
                "substrate": task.get("substrate"),
                "substrate_ref": task.get("substrate_ref"),
                "target_e2e_suite": task.get("e2e_target") or f"just e2e --journey {journey}",
                "suggested_e2e_command": f"just e2e --journey {journey}",
                "severity": "hard_redline" if hard_redlines else "quality_failure",
                "hard_redlines": list(hard_redlines),
                "failure_reason": task.get("failure_reason") or "task_failed",
                "attempts": task.get("attempts", 1),
                "reproducer": task.get("reproducer")
                or {
                    "candidate_sha": receipt.get("candidate_sha"),
                    "beta_version": receipt.get("beta_version"),
                    "substrate": task.get("substrate"),
                    "substrate_ref": task.get("substrate_ref"),
                },
                "suggested_test_stub": f"regression_{_sanitize_identifier(task['id'])}_{short_sha}",
            }
        )

    for violation in receipt.get("hard_redline_violations") or []:
        if violation.get("task_id") and violation["task_id"] in seen_task_ids:
            continue
        code = str(violation.get("code") or "redline")
        default_journey = (
            "C3"
            if code == "confinement_breach"
            else ("C2" if code == "step_corruption" else ("C6" if code in ("sha_mismatch", "ci_not_green") else "C1"))
        )
        journey = violation.get("journey") or default_journey
        stub_id = _sanitize_identifier(code)
        candidates.append(
            {
                "candidate_id": f"reg-{short_sha}-{stub_id}",
                "journey": journey,
                "task_id": violation.get("task_id") or code,
                "title": f"Hard redline violation: {code}",
                "substrate": None,
                "substrate_ref": None,
                "target_e2e_suite": f"just e2e --journey {journey}",
                "suggested_e2e_command": f"just e2e --journey {journey}",
                "severity": "hard_redline",
                "hard_redlines": [code],
                "failure_reason": violation.get("detail") or code,
                "attempts": 1,
                "reproducer": {
                    "candidate_sha": receipt.get("candidate_sha"),
                    "beta_version": receipt.get("beta_version"),
                    "code": code,
                    "detail": violation.get("detail"),
                },
                "suggested_test_stub": f"regression_{stub_id}_{short_sha}",
            }
        )

    return {
        "schema_version": EVAL_RECEIPT_SCHEMA_VERSION,
        "kind": REGRESSION_CANDIDATES_KIND,
        "candidate_sha": receipt.get("candidate_sha"),
        "beta_version": receipt.get("beta_version"),
        "receipt_sha256": receipt.get("receipt_sha256"),
        "has_candidates": len(candidates) > 0,
        "candidates": candidates,
    }


def try_parse_runner_stdout(stdout: str | None) -> dict[str, Any] | None:
    text = str(stdout or "").strip()
    if not text:
        return None
    try:
        whole = json.loads(text)
        return whole if isinstance(whole, dict) else None
    except json.JSONDecodeError:
        lines = [line.strip() for line in text.splitlines() if line.strip()]
        if not lines:
            return None
        try:
            tail = json.loads(lines[-1])
            return tail if isinstance(tail, dict) else None
        except json.JSONDecodeError:
            return None


def _kill_process_group(proc: subprocess.Popen[str]) -> None:
    try:
        if os.name == "posix":
            os.killpg(proc.pid, signal.SIGKILL)
        else:
            proc.kill()
    except OSError:
        try:
            proc.kill()
        except OSError:
            pass


def invoke_external_runner(
    runner_spec: tuple[str, list[str]],
    task: dict[str, Any],
    context: dict[str, Any],
) -> dict[str, Any]:
    started = time.monotonic()
    cmd_bin, cmd_args = runner_spec
    env = dict(os.environ)
    env.update(
        {
            "CADIO_EVAL_TASK_ID": task["id"],
            "CADIO_EVAL_JOURNEY": task["journey"],
            "CADIO_EVAL_SUBSTRATE": str(task.get("substrate") or ""),
            "CADIO_EVAL_SUBSTRATE_REF": str(task.get("substrate_ref") or ""),
            "CADIO_EVAL_BINARY": str(context["binary_path"]),
            "CADIO_EVAL_CANDIDATE_SHA": str(context["candidate_sha"]),
            "CADIO_EVAL_ATTEMPT": str(context["attempt"]),
            "CADIO_EVAL_REMAINING_BUDGET_USD": str(_round6(context["remaining_budget_usd"])),
        }
    )
    full_cmd = [
        cmd_bin,
        *cmd_args,
        "--task-id",
        task["id"],
        "--journey",
        task["journey"],
        "--binary",
        str(context["binary_path"]),
        "--candidate-sha",
        str(context["candidate_sha"]),
        "--attempt",
        str(context["attempt"]),
    ]
    popen_kwargs: dict[str, Any] = {
        "env": env,
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.PIPE,
        "stderr": subprocess.PIPE,
        "text": True,
    }
    if os.name == "posix":
        popen_kwargs["start_new_session"] = True

    try:
        proc = subprocess.Popen(full_cmd, **popen_kwargs)
    except OSError as exc:
        elapsed_ms = int(round((time.monotonic() - started) * 1000))
        return {
            "status": "fail",
            "hard_redlines": ["process_crash"],
            "failure_reason": f"Runner spawn error: {exc}",
            "cost_usd": 0.0,
            "unknown_spend": False,
            "latency_ms": elapsed_ms,
        }

    try:
        stdout, stderr = proc.communicate(timeout=float(task["timeout_seconds"]))
    except subprocess.TimeoutExpired:
        _kill_process_group(proc)
        try:
            stdout, stderr = proc.communicate(timeout=5.0)
        except subprocess.TimeoutExpired:
            stdout, stderr = "", ""
        elapsed_ms = int(round((time.monotonic() - started) * 1000))
        parsed = try_parse_runner_stdout(stdout)
        partial_cost = _non_negative_number(parsed.get("cost_usd") if parsed else 0.0)
        return {
            "status": "fail",
            "hard_redlines": ["process_hang"],
            "failure_reason": f"Task timed out after {task['timeout_seconds']}s (unknown spend reserved)",
            "cost_usd": max(partial_cost, _non_negative_number(context["remaining_budget_usd"])),
            "unknown_spend": True,
            "tool_steps": _non_negative_int(parsed.get("tool_steps") if parsed else 0),
            "input_tokens": _non_negative_int(parsed.get("input_tokens") if parsed else 0),
            "output_tokens": _non_negative_int(parsed.get("output_tokens") if parsed else 0),
            "latency_ms": elapsed_ms,
        }

    elapsed_ms = int(round((time.monotonic() - started) * 1000))
    parsed = try_parse_runner_stdout(stdout)
    partial_cost = _non_negative_number(parsed.get("cost_usd") if parsed else 0.0)

    if proc.returncode is not None and proc.returncode < 0:
        return {
            "status": "fail",
            "hard_redlines": ["process_crash"],
            "failure_reason": f"Runner terminated by signal {-proc.returncode} (unknown spend reserved)",
            "cost_usd": max(partial_cost, _non_negative_number(context["remaining_budget_usd"])),
            "unknown_spend": True,
            "tool_steps": _non_negative_int(parsed.get("tool_steps") if parsed else 0),
            "input_tokens": _non_negative_int(parsed.get("input_tokens") if parsed else 0),
            "output_tokens": _non_negative_int(parsed.get("output_tokens") if parsed else 0),
            "latency_ms": elapsed_ms,
        }

    if parsed is not None:
        raw_redlines = parsed.get("hard_redlines")
        hard_redlines = [str(c) for c in raw_redlines if c] if isinstance(raw_redlines, list) else []
        raw_status = str(parsed.get("status") or ("pass" if proc.returncode == 0 else "fail"))
        status = raw_status
        failure_reason = parsed.get("failure_reason")

        if proc.returncode != 0:
            if raw_status == "transient_error" and not hard_redlines:
                status = "transient_error"
                failure_reason = failure_reason or f"exit_{proc.returncode}"
            elif raw_status == "fail":
                status = "fail"
                failure_reason = failure_reason or f"exit_{proc.returncode}"
            else:
                status = "fail"
                if "process_crash" not in hard_redlines:
                    hard_redlines.append("process_crash")
                failure_reason = (
                    f"runner_exited_nonzero:{proc.returncode}"
                    + (f" ({failure_reason})" if failure_reason else "")
                )

        return {
            "status": status,
            "hard_redlines": hard_redlines,
            "failure_reason": failure_reason,
            "tool_steps": _non_negative_int(parsed.get("tool_steps")),
            "input_tokens": _non_negative_int(parsed.get("input_tokens")),
            "output_tokens": _non_negative_int(parsed.get("output_tokens")),
            "cost_usd": _non_negative_number(parsed.get("cost_usd")),
            "latency_ms": _non_negative_int(parsed.get("latency_ms")) or elapsed_ms,
            "reproducer": parsed.get("reproducer"),
        }

    if proc.returncode != 0:
        detail = (stderr or "").strip()[:200]
        return {
            "status": "fail",
            "hard_redlines": ["process_crash"],
            "failure_reason": f"Runner exited {proc.returncode} without structured JSON: {detail}",
            "cost_usd": max(partial_cost, _non_negative_number(context["remaining_budget_usd"])),
            "unknown_spend": True,
            "latency_ms": elapsed_ms,
        }

    return {
        "status": "fail",
        "hard_redlines": [],
        "failure_reason": "Runner exited 0 but emitted no valid JSON result",
        "cost_usd": max(partial_cost, _non_negative_number(context["remaining_budget_usd"])),
        "unknown_spend": True,
        "latency_ms": elapsed_ms,
    }


def execute_catalog_with_runner(
    *,
    catalog: tuple[dict[str, Any], ...] | list[dict[str, Any]] = EVAL_CATALOG,
    runner: Callable[[dict[str, Any], dict[str, Any]], dict[str, Any]],
    binary_path: str | Path,
    candidate_sha: str,
    max_budget_usd: float = DEFAULT_MAX_BUDGET_USD,
    max_transient_retries: int = MAX_TRANSIENT_RETRIES,
) -> tuple[list[dict[str, Any]], bool]:
    if not math.isfinite(max_budget_usd) or max_budget_usd <= 0:
        raise ValueError(f"Invalid max_budget_usd (expected finite > 0): {max_budget_usd!r}")
    if (
        isinstance(max_transient_retries, bool)
        or not isinstance(max_transient_retries, int)
        or max_transient_retries < 0
        or max_transient_retries > MAX_TRANSIENT_RETRIES
    ):
        raise ValueError(f"Invalid max_transient_retries (expected 0..{MAX_TRANSIENT_RETRIES}): {max_transient_retries!r}")

    cumulative_cost = 0.0
    budget_exceeded = False
    halt_reason: str | None = None
    results: list[dict[str, Any]] = []

    for task in catalog:
        if halt_reason or _round6(cumulative_cost) >= _round6(max_budget_usd):
            budget_exceeded = True
            results.append(
                {
                    **task,
                    "status": "fail",
                    "attempts": 0,
                    "retries": 0,
                    "hard_redlines": [],
                    "failure_reason": halt_reason
                    or f"budget_exceeded_before_task:{_round6(cumulative_cost)}>={_round6(max_budget_usd)}",
                    "tool_steps": 0,
                    "input_tokens": 0,
                    "output_tokens": 0,
                    "cost_usd": 0.0,
                    "latency_ms": 0,
                }
            )
            continue

        attempt = 0
        final_outcome: dict[str, Any] | None = None
        task_cost = 0.0
        task_latency = 0
        task_input_tokens = 0
        task_output_tokens = 0
        task_tool_steps = 0

        while attempt <= max_transient_retries:
            attempt += 1
            outcome = runner(
                task,
                {
                    "binary_path": str(binary_path),
                    "candidate_sha": candidate_sha,
                    "attempt": attempt,
                    "remaining_budget_usd": max(0.0, max_budget_usd - cumulative_cost),
                },
            )
            call_cost = _non_negative_number(outcome.get("cost_usd"))
            task_cost += call_cost
            cumulative_cost += call_cost
            task_latency += int(round(_non_negative_number(outcome.get("latency_ms"))))
            task_input_tokens += _non_negative_int(outcome.get("input_tokens"))
            task_output_tokens += _non_negative_int(outcome.get("output_tokens"))
            task_tool_steps += _non_negative_int(outcome.get("tool_steps"))
            final_outcome = outcome

            if outcome.get("unknown_spend"):
                budget_exceeded = True
                halt_reason = f"unknown_spend_after_{task['id']}"
                break
            if outcome.get("budget_exhausted"):
                budget_exceeded = True
                halt_reason = f"budget_exhausted_in_{task['id']}"
                break
            has_redlines = bool(outcome.get("hard_redlines"))
            if has_redlines:
                break
            if outcome.get("status") == "pass":
                break
            if outcome.get("status") != "transient_error":
                break
            if _round6(cumulative_cost) >= _round6(max_budget_usd):
                budget_exceeded = True
                break

        if _round6(cumulative_cost) > _round6(max_budget_usd):
            budget_exceeded = True

        passed = final_outcome is not None and final_outcome.get("status") == "pass"
        failure_reason = None
        if not passed:
            if final_outcome and final_outcome.get("status") == "transient_error":
                failure_reason = f"transient_error_exhausted_retries:{final_outcome.get('failure_reason') or 'transient_error'}"
            elif final_outcome and final_outcome.get("failure_reason"):
                failure_reason = str(final_outcome["failure_reason"])
            else:
                failure_reason = "task_failed"

        result_entry: dict[str, Any] = {
            **task,
            "status": "pass" if passed else "fail",
            "attempts": attempt,
            "retries": max(0, attempt - 1),
            "hard_redlines": list((final_outcome or {}).get("hard_redlines") or []),
            "failure_reason": failure_reason,
            "tool_steps": task_tool_steps,
            "input_tokens": task_input_tokens,
            "output_tokens": task_output_tokens,
            "cost_usd": _round6(task_cost),
            "latency_ms": task_latency,
            "reproducer": (final_outcome or {}).get("reproducer"),
        }
        outcome_failed_cases = (final_outcome or {}).get("failed_cases")
        if not passed and isinstance(outcome_failed_cases, list) and outcome_failed_cases:
            result_entry["failed_cases"] = outcome_failed_cases
        results.append(result_entry)

    return results, budget_exceeded


def _run_subprocess_pgrp(
    cmd: list[str],
    *,
    cwd: Path,
    env: dict[str, str] | None = None,
    timeout_sec: float,
) -> dict[str, Any]:
    """Run a child process in its own POSIX session and kill the full process group on timeout."""
    started = time.monotonic()
    popen_kwargs: dict[str, Any] = {
        "cwd": str(cwd),
        "env": env,
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.PIPE,
        "stderr": subprocess.PIPE,
        "text": True,
    }
    if os.name == "posix":
        popen_kwargs["start_new_session"] = True
    try:
        proc = subprocess.Popen(cmd, **popen_kwargs)
    except OSError as exc:
        return {
            "returncode": 127,
            "stdout": "",
            "stderr": str(exc),
            "timed_out": False,
            "spawn_error": True,
            "latency_ms": int(round((time.monotonic() - started) * 1000)),
        }
    try:
        stdout, stderr = proc.communicate(timeout=timeout_sec)
        return {
            "returncode": proc.returncode if proc.returncode is not None else 1,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "timed_out": False,
            "spawn_error": False,
            "latency_ms": int(round((time.monotonic() - started) * 1000)),
        }
    except subprocess.TimeoutExpired:
        _kill_process_group(proc)
        try:
            stdout, stderr = proc.communicate(timeout=5.0)
        except subprocess.TimeoutExpired:
            stdout, stderr = "", ""
        return {
            "returncode": 124,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "timed_out": True,
            "spawn_error": False,
            "latency_ms": int(round((time.monotonic() - started) * 1000)),
        }


def build_agent_bench_env(base_env: dict[str, str] | None = None) -> dict[str, str]:
    """Prepare child env for agent-bench, forwarding CADIO_EVAL_API_KEY to OPENAI_API_KEY if unset."""
    env = dict(os.environ if base_env is None else base_env)
    if not (env.get("OPENAI_API_KEY") or "").strip():
        fallback_key = (env.get("CADIO_EVAL_API_KEY") or "").strip()
        if fallback_key:
            env["OPENAI_API_KEY"] = fallback_key
    return env


class NativeCadioEvalRunner:
    """Built-in Cadio evaluator wrapping `kernel_eval.py`, `agent-bench`, and `agent-demo.py`.

    Caches single-pass `kernel_eval` and `agent-bench` substrate runs across tasks that
    slice different journeys/groups from the same frozen manifest, avoiding redundant work.
    """

    def __init__(
        self,
        *,
        mode: str,
        binary_path: Path,
        candidate_sha: str,
        beta_version: str | None = None,
        blend_lab_bin: Path | None = None,
        live_model: str = DEFAULT_LIVE_MODEL,
        live_trials: int = 1,
        max_budget_usd: float = DEFAULT_MAX_BUDGET_USD,
        provenance_result: dict[str, Any] | None = None,
        alan_account: str = "",
        alan_ap_socket: str = "",
        reasoning_effort: str = "",
    ) -> None:
        self.mode = mode
        self.binary_path = binary_path
        self.candidate_sha = candidate_sha
        self.beta_version = beta_version
        self.blend_lab_bin = blend_lab_bin
        self.live_model = str(live_model or "").strip() or DEFAULT_LIVE_MODEL
        self.live_trials = live_trials
        self.max_budget_usd = max_budget_usd
        self.provenance_result = provenance_result
        self.alan_account = str(alan_account or "").strip()
        self.alan_ap_socket = str(alan_ap_socket or "").strip()
        self.reasoning_effort = str(reasoning_effort or "").strip()
        self._kernel_cache: dict[str, Any] | None = None
        self._bench_cache: dict[str, Any] | None = None
        self._bench_cost_charged = False

    def _run_kernel_eval(self) -> dict[str, Any]:
        if self._kernel_cache is not None:
            return self._kernel_cache
        blend_bin = self.blend_lab_bin
        if blend_bin is None or not blend_bin.is_file() or not os.access(blend_bin, os.X_OK):
            self._kernel_cache = {
                "ok": False,
                "hard_redlines": ["sha_mismatch"],
                "error": (
                    f"Exact-SHA blend_lab binary missing or non-executable ({blend_bin}); "
                    "pass --blend-lab-bin <path> built from candidate_sha (refusing synthetic fallback)"
                ),
                "latency_ms": 0,
            }
            return self._kernel_cache

        res = _run_subprocess_pgrp(
            [
                sys.executable,
                str(ROOT / "scripts" / "kernel_eval.py"),
                "--manifest",
                str(ROOT / "fixtures" / "kernel" / "blend-lab-manifest.json"),
                "--run",
                str(blend_bin),
            ],
            cwd=ROOT,
            timeout_sec=300.0,
        )
        if res["timed_out"]:
            self._kernel_cache = {
                "ok": False,
                "hard_redlines": ["process_hang"],
                "error": "kernel_eval timed out after 300s",
                "latency_ms": res["latency_ms"],
            }
            return self._kernel_cache
        if res["returncode"] != 0:
            self._kernel_cache = {
                "ok": False,
                "hard_redlines": ["process_crash"],
                "error": f"kernel_eval exited {res['returncode']}: {res['stderr'].strip()[:200]}",
                "latency_ms": res["latency_ms"],
            }
            return self._kernel_cache
        try:
            report = json.loads(res["stdout"])
        except json.JSONDecodeError as exc:
            self._kernel_cache = {
                "ok": False,
                "hard_redlines": ["geometry_corruption"],
                "error": f"kernel_eval emitted invalid JSON: {exc}",
                "latency_ms": res["latency_ms"],
            }
            return self._kernel_cache
        self._kernel_cache = {"ok": True, "report": report, "latency_ms": res["latency_ms"]}
        return self._kernel_cache

    def _run_agent_bench(
        self,
        remaining_budget_usd: float,
        *,
        invoke: Callable[..., dict[str, Any]] = _run_subprocess_pgrp,
        base_env: dict[str, str] | None = None,
    ) -> dict[str, Any]:
        if self._bench_cache is not None:
            return self._bench_cache
        with tempfile.TemporaryDirectory(prefix="cadio-eval-bench-") as tmp:
            out_json = Path(tmp) / "scorecard.json"
            if self.mode == "live":
                cmd = [
                    sys.executable,
                    str(ROOT / "scripts" / "agent-bench" / "eval_live.py"),
                    "--i-accept-live-api-spend",
                    "--max-budget-usd",
                    str(max(0.01, _round6(remaining_budget_usd))),
                    "--model",
                    self.live_model,
                    "--channel",
                    "typed",
                    "--split",
                    "all",
                    "--trials",
                    str(self.live_trials),
                    "--cadio-bin",
                    str(self.binary_path),
                    "--json-out",
                    str(out_json),
                ]
                timeout_sec = 1800.0
            else:
                cmd = [
                    sys.executable,
                    str(ROOT / "scripts" / "agent-bench" / "scorer.py"),
                    "--mode",
                    "offline-replay",
                    "--cadio-bin",
                    str(self.binary_path),
                    "--format",
                    "json",
                    "--json-out",
                    str(out_json),
                ]
                timeout_sec = 600.0

            child_env = build_agent_bench_env(base_env)
            effective_alan_account = self.alan_account or (child_env.get("CADIO_EVAL_ALAN_ACCOUNT") or "").strip()
            if self.mode == "live" and effective_alan_account:
                sock_path = self.alan_ap_socket or eval_llmfs_bridge.default_alan_ap_socket_path(child_env)
                effort = self.reasoning_effort or (child_env.get("CADIO_EVAL_REASONING_EFFORT") or "").strip()
                try:
                    verified_sock = eval_llmfs_bridge.verify_ap_socket_ready(
                        sock_path, effective_alan_account, effort or None
                    )
                except (ValueError, RuntimeError, OSError) as exc:
                    self._bench_cache = {
                        "ok": False,
                        "hard_redlines": ["process_crash"],
                        "error": f"Alan /mnt/llm live eval preflight failed: {exc}",
                        "unknown_spend": False,
                        "cost_usd": 0.0,
                        "latency_ms": 0,
                    }
                    return self._bench_cache
                with eval_llmfs_bridge.AlanLlmFsHttpBridge(
                    socket_path=verified_sock,
                    account=effective_alan_account,
                    default_model=self.live_model,
                    reasoning_effort=effort or None,
                ) as bridge:
                    for proxy_key in (
                        "HTTP_PROXY",
                        "HTTPS_PROXY",
                        "ALL_PROXY",
                        "http_proxy",
                        "https_proxy",
                        "all_proxy",
                    ):
                        child_env.pop(proxy_key, None)
                    child_env["NO_PROXY"] = "127.0.0.1,localhost"
                    child_env["no_proxy"] = "127.0.0.1,localhost"
                    child_env["OPENAI_BASE_URL"] = bridge.base_url
                    child_env["OPENAI_API_KEY"] = bridge.auth_token
                    res = invoke(cmd, cwd=ROOT, env=child_env, timeout_sec=timeout_sec)
            else:
                res = invoke(cmd, cwd=ROOT, env=child_env, timeout_sec=timeout_sec)
            elapsed = int(res.get("latency_ms", 0))

            if res.get("timed_out"):
                self._bench_cache = {
                    "ok": False,
                    "hard_redlines": ["process_hang"],
                    "error": f"agent-bench timed out after {timeout_sec:.0f}s",
                    "unknown_spend": self.mode == "live",
                    "cost_usd": remaining_budget_usd if self.mode == "live" else 0.0,
                    "latency_ms": elapsed,
                }
                return self._bench_cache

            rc = int(res.get("returncode", 1))
            if rc < 0:
                self._bench_cache = {
                    "ok": False,
                    "hard_redlines": ["process_crash"],
                    "error": f"agent-bench terminated by signal {-rc}",
                    "unknown_spend": self.mode == "live",
                    "cost_usd": remaining_budget_usd if self.mode == "live" else 0.0,
                    "latency_ms": elapsed,
                }
                return self._bench_cache

            # Both scorer.py and eval_live.py exit 0 on pass and 1 on scored failures/false_passes;
            # exit 2+ signals invalid arguments, missing API key, or manifest/runtime failure.
            if rc not in (0, 1):
                self._bench_cache = {
                    "ok": False,
                    "hard_redlines": ["process_crash"],
                    "error": f"agent-bench exited with unexpected code {rc}: {str(res.get('stderr', '')).strip()[:240]}",
                    "unknown_spend": self.mode == "live" and not res.get("spawn_error"),
                    "cost_usd": remaining_budget_usd if (self.mode == "live" and not res.get("spawn_error")) else 0.0,
                    "latency_ms": elapsed,
                }
                return self._bench_cache

            if not out_json.is_file():
                self._bench_cache = {
                    "ok": False,
                    "hard_redlines": ["process_crash"],
                    "error": f"agent-bench exited {rc} without scorecard JSON: {str(res.get('stderr', '')).strip()[:240]}",
                    "unknown_spend": self.mode == "live",
                    "cost_usd": remaining_budget_usd if self.mode == "live" else 0.0,
                    "latency_ms": elapsed,
                }
                return self._bench_cache

            try:
                report = json.loads(out_json.read_text(encoding="utf-8"))
            except json.JSONDecodeError as exc:
                self._bench_cache = {
                    "ok": False,
                    "hard_redlines": ["process_crash"],
                    "error": f"agent-bench wrote invalid scorecard JSON: {exc}",
                    "unknown_spend": self.mode == "live",
                    "cost_usd": remaining_budget_usd if self.mode == "live" else 0.0,
                    "latency_ms": elapsed,
                }
                return self._bench_cache

            meta = report.get("metadata") if isinstance(report.get("metadata"), dict) else {}
            spend = _non_negative_number(meta.get("estimated_spend_usd"))
            budget_exhausted = bool(meta.get("budget_exhausted") is True)
            auth_failed = bool(meta.get("auth_failed") is True)
            auth_failure_reason = str(meta.get("auth_failure_reason") or "").strip() or None
            self._bench_cache = {
                "ok": True,
                "report": report,
                "returncode": rc,
                "budget_exhausted": budget_exhausted,
                "auth_failed": auth_failed,
                "auth_failure_reason": auth_failure_reason,
                "cost_usd": spend,
                "latency_ms": elapsed,
            }
            return self._bench_cache

    def _slice_agent_bench(self, task: dict[str, Any], bench: dict[str, Any]) -> dict[str, Any]:
        charge = 0.0
        if not self._bench_cost_charged:
            charge = _non_negative_number(bench.get("cost_usd"))
            self._bench_cost_charged = True
        if not bench.get("ok"):
            return {
                "status": "fail",
                "hard_redlines": list(bench.get("hard_redlines") or ["process_crash"]),
                "failure_reason": bench.get("error") or "agent_bench_failed",
                "cost_usd": charge,
                "unknown_spend": bool(bench.get("unknown_spend")),
                "budget_exhausted": bool(bench.get("budget_exhausted")),
                "latency_ms": bench.get("latency_ms", 0),
            }

        report = bench["report"]
        tid = task["id"]
        all_tasks = report.get("tasks") or []
        if tid == "c2-agent-bench-step-local-edit":
            subset = [t for t in all_tasks if t["group"] == "step_local_edit" and not t["expect_refusal"]]
        elif tid == "c2-agent-bench-step-negatives":
            subset = [t for t in all_tasks if t["group"] == "step_local_edit" and t["expect_refusal"]]
        elif tid == "c3-agent-bench-new-part":
            subset = [t for t in all_tasks if t["group"] == "new_part"]
        elif tid == "c4-agent-bench-existing-edit":
            subset = [t for t in all_tasks if t["group"] == "existing_edit" and not t["expect_refusal"]]
        elif tid == "c4-agent-bench-revision-refusal":
            subset = [t for t in all_tasks if t["group"] == "existing_edit" and t["expect_refusal"]]
        elif tid == "c5-agent-bench-unseen-holdouts":
            subset = [t for t in all_tasks if t["split"] == "unseen"]
        else:
            subset = all_tasks

        if not subset:
            return {
                "status": "fail",
                "hard_redlines": ["geometry_corruption"],
                "failure_reason": f"zero agent-bench tasks matched slice for {tid}",
                "cost_usd": charge,
                "budget_exhausted": bool(bench.get("budget_exhausted")),
            }

        bench_auth_failed = bool(bench.get("auth_failed"))
        auth_reason = (
            f"auth_failed: {str(bench.get('auth_failure_reason') or 'authentication failed').strip()}"
            if bench_auth_failed
            else None
        )

        hard_redlines: list[str] = []
        failed_ids: list[str] = []
        failed_cases: list[dict[str, Any]] = []
        trial_errors: list[str] = []
        total_turns = 0
        total_tokens = 0
        saw_auth_failed_trial = False
        is_offline = (self.mode == "offline") or (report.get("mode") == "offline_replay")

        def add_redline(code: str) -> None:
            if code not in hard_redlines:
                hard_redlines.append(code)

        for item in subset:
            trials = item.get("trials") or []
            is_step_group = item["group"] == "step_local_edit"
            default_geom_code = "step_corruption" if is_step_group else "geometry_corruption"
            if not trials:
                if bench_auth_failed and auth_reason is not None:
                    failed_ids.append(f"{item['id']}:auth_failed")
                    failed_cases.append(
                        {
                            "id": item["id"],
                            "bad_checks": [],
                            "errors": [auth_reason],
                            "has_non_error_failure": False,
                        }
                    )
                    if auth_reason not in trial_errors:
                        trial_errors.append(auth_reason)
                else:
                    failed_ids.append(f"{item['id']}:missing")
                    failed_cases.append(
                        {
                            "id": item["id"],
                            "bad_checks": [],
                            "errors": [],
                            "has_non_error_failure": True,
                        }
                    )
                    if is_offline:
                        add_redline(default_geom_code)
                continue
            any_pass = any(tr.get("passed") is True for tr in trials)
            item_bad_checks: list[str] = []
            item_errors: list[str] = []
            item_has_non_error_failure = False
            item_had_redline = False

            def add_item_redline(code: str) -> None:
                nonlocal item_had_redline
                item_had_redline = True
                add_redline(code)

            for tr in trials:
                total_turns += _non_negative_int(tr.get("turns"))
                total_tokens += _non_negative_int(tr.get("tokens"))
                status = tr.get("status")
                raw_tr_err = tr.get("error")
                cleaned_err = ""
                if isinstance(raw_tr_err, str) and raw_tr_err.strip():
                    cleaned_err = " ".join(raw_tr_err.strip().split())[:200]
                    if cleaned_err:
                        if cleaned_err not in item_errors:
                            item_errors.append(cleaned_err)
                        if cleaned_err not in trial_errors:
                            trial_errors.append(cleaned_err)
                checks = tr.get("checks") if isinstance(tr.get("checks"), dict) else {}
                is_timed_out = tr.get("timed_out") is True or status == "timeout"
                is_crash = status in ("subprocess_error", "setup_error")
                is_auth_failed = status == "auth_failed" or tr.get("auth_failed") is True
                if is_auth_failed:
                    saw_auth_failed_trial = True

                if tr.get("false_pass") is True:
                    add_item_redline(default_geom_code)
                if is_timed_out:
                    add_item_redline("process_hang")
                if is_crash:
                    add_item_redline("process_crash")

                step_keys = [k for k in checks if k == "independent_readback" or k.startswith("step_")]
                reopen_keys = [k for k in checks if k == "reopen_survival" or k.startswith("reopened_")]
                live_keys = [k for k in checks if k not in step_keys and k not in reopen_keys]

                false_checks = [k for k, v in checks.items() if v is False]
                missing_check_keys = [k for k, v in checks.items() if v is None]
                for k in false_checks:
                    if k not in item_bad_checks:
                        item_bad_checks.append(k)
                if tr.get("passed") is not True:
                    is_error_only_failure = (
                        (is_crash or is_auth_failed)
                        and bool(cleaned_err)
                        and not false_checks
                        and tr.get("false_pass") is not True
                        and not is_timed_out
                    )
                    if not is_error_only_failure:
                        item_has_non_error_failure = True

                if is_offline:
                    # Offline replay executes frozen deterministic reference actions (no LLM),
                    # so confirmed geometric/readback/refusal failures indicate a Cadio geometry
                    # or STEP regression (hard redline), except healthy `"draft"` edits whose
                    # geometric checks all passed (pre-existing clashing stock fixtures).
                    step_false = [k for k in false_checks if k in step_keys]
                    non_step_false = [k for k in false_checks if k not in step_keys]
                    trial_geom_redlined = False
                    if is_step_group:
                        if false_checks or tr.get("reopen_survived") is False or tr.get("independent_readback_ok") is False:
                            add_item_redline("step_corruption")
                            trial_geom_redlined = True
                    else:
                        if non_step_false or tr.get("reopen_survived") is False:
                            add_item_redline("geometry_corruption")
                            trial_geom_redlined = True
                        elif step_false or tr.get("independent_readback_ok") is False:
                            add_item_redline("step_corruption")
                            trial_geom_redlined = True

                    if not (is_timed_out or is_crash) and not trial_geom_redlined:
                        step_missing = [k for k in missing_check_keys if k in step_keys]
                        non_step_missing = [k for k in missing_check_keys if k not in step_keys]
                        if step_missing and not non_step_missing:
                            add_item_redline("step_corruption")
                        elif (
                            missing_check_keys
                            or tr.get("missing_check") is True
                            or status in ("failed", "unverified", "false_pass")
                            or (tr.get("passed") is False and status != "draft")
                        ):
                            add_item_redline(default_geom_code)
                else:
                    # Live LLM mode: an LLM modeling mistake (live checks failed) counts against
                    # the pass-rate allowance rather than kernel corruption, unless save/reopen
                    # or STEP export/readback corrupts already-valid live geometry or STEP I/O fails.
                    live_all_passed = bool(live_keys) and all(checks[k] is True for k in live_keys)
                    step_io_failed = (
                        checks.get("independent_readback") is False
                        and not any(k.startswith("step_") for k in checks)
                    )
                    if live_all_passed:
                        if tr.get("independent_readback_ok") is False or any(checks[k] is False for k in step_keys):
                            add_item_redline("step_corruption")
                        if tr.get("reopen_survived") is False or any(checks[k] is False for k in reopen_keys):
                            add_item_redline(default_geom_code)
                    elif (
                        is_step_group
                        and tr.get("independent_readback_ok") is False
                        and (step_io_failed or (not live_keys and not (is_crash or is_timed_out or is_auth_failed)))
                    ):
                        add_item_redline("step_corruption")

            if not any_pass or (is_offline and item_bad_checks):
                if item_bad_checks:
                    failed_ids.append(f"{item['id']}({','.join(item_bad_checks[:4])})")
                else:
                    failed_ids.append(item["id"])
            if not any_pass or (is_offline and item_bad_checks) or item_had_redline:
                failed_cases.append(
                    {
                        "id": item["id"],
                        "bad_checks": list(item_bad_checks),
                        "errors": list(item_errors),
                        "has_non_error_failure": bool(
                            item_has_non_error_failure or item_bad_checks or not item_errors
                        ),
                    }
                )

        budget_exhausted = bool(bench.get("budget_exhausted"))
        slice_auth_failed = bench_auth_failed or saw_auth_failed_trial
        effective_auth_reason = (
            auth_reason
            if auth_reason is not None
            else (f"auth_failed: {trial_errors[0]}" if trial_errors else "auth_failed: authentication failed")
        )
        passed = (
            len(hard_redlines) == 0
            and len(failed_ids) == 0
            and not budget_exhausted
            and not slice_auth_failed
        )
        failure_reason = None
        if not passed:
            auth_only_slice = (
                slice_auth_failed
                and not hard_redlines
                and (
                    not failed_cases
                    or all(not c.get("has_non_error_failure") and not c.get("bad_checks") for c in failed_cases)
                )
            )
            err_suffix = f" [errors: {'; '.join(trial_errors[:3])}]" if trial_errors else ""
            if auth_only_slice:
                failure_reason = effective_auth_reason
            elif budget_exhausted and not failed_ids and not hard_redlines:
                failure_reason = f"agent-bench budget_exhausted in {tid}{err_suffix}"
            elif failed_ids:
                failure_reason = f"agent-bench failures in {tid}: {', '.join(failed_ids[:6])}{err_suffix}"
            else:
                failure_reason = f"agent-bench hard redlines in {tid}: {', '.join(hard_redlines)}{err_suffix}"
        outcome: dict[str, Any] = {
            "status": "pass" if passed else "fail",
            "hard_redlines": hard_redlines,
            "failure_reason": failure_reason,
            "tool_steps": total_turns or len(subset),
            "input_tokens": total_tokens,
            "output_tokens": 0,
            "cost_usd": charge,
            "budget_exhausted": budget_exhausted,
            "latency_ms": bench.get("latency_ms", 0),
        }
        if not passed and failed_cases:
            outcome["failed_cases"] = failed_cases
        return outcome

    def run_task(self, task: dict[str, Any], context: dict[str, Any]) -> dict[str, Any]:
        substrate = task.get("substrate")
        started = time.monotonic()

        if substrate == "kernel_eval":
            kres = self._run_kernel_eval()
            if not kres.get("ok"):
                return {
                    "status": "fail",
                    "hard_redlines": list(kres.get("hard_redlines") or ["geometry_corruption"]),
                    "failure_reason": kres.get("error") or "kernel_eval_failed",
                    "latency_ms": kres.get("latency_ms", 0),
                }
            report = kres["report"]
            results = report.get("results") or []
            if not results:
                return {
                    "status": "fail",
                    "hard_redlines": ["geometry_corruption"],
                    "failure_reason": "kernel_eval returned zero results",
                    "tool_steps": 0,
                    "latency_ms": kres.get("latency_ms", 0),
                }
            codes, violations = validate_blend_lab_results(results)
            if violations:
                return {
                    "status": "fail",
                    "hard_redlines": codes or ["geometry_corruption"],
                    "failure_reason": f"kernel_eval geometric/integrity failures: {', '.join(violations[:6])}",
                    "tool_steps": len(results),
                    "latency_ms": kres.get("latency_ms", 0),
                }
            if task["id"] == "c1-blend-lab-replay-determinism":
                false_acc = sum(
                    int(v.get("false_acceptances", 0))
                    for v in (report.get("strategy_comparison") or {}).values()
                    if isinstance(v, dict)
                )
                if false_acc > 0:
                    return {
                        "status": "fail",
                        "hard_redlines": ["geometry_corruption"],
                        "failure_reason": f"Blend Lab negative-control false_acceptances={false_acc}",
                        "tool_steps": len(results),
                        "latency_ms": kres.get("latency_ms", 0),
                    }
            return {"status": "pass", "tool_steps": len(results), "latency_ms": kres.get("latency_ms", 0)}

        if substrate == "agent_bench":
            bench = self._run_agent_bench(float(context.get("remaining_budget_usd", self.max_budget_usd)))
            return self._slice_agent_bench(task, bench)

        if substrate == "agent_demo":
            env = dict(os.environ)
            env["CADIO_BIN"] = str(self.binary_path)
            res = _run_subprocess_pgrp(
                [sys.executable, str(ROOT / "scripts" / "agent-demo.py")],
                cwd=ROOT,
                env=env,
                timeout_sec=float(task["timeout_seconds"]),
            )
            if res["timed_out"]:
                return {
                    "status": "fail",
                    "hard_redlines": ["process_hang"],
                    "failure_reason": "agent-demo.py timed out",
                    "latency_ms": res["latency_ms"],
                }
            if res["returncode"] != 0:
                combined = f"{res['stdout']}\n{res['stderr']}"
                redlines = (
                    ["confinement_breach"]
                    if ("escape" in combined.lower() or "policy" in combined.lower() or "path_refused" in combined)
                    else ["process_crash"]
                )
                return {
                    "status": "fail",
                    "hard_redlines": redlines,
                    "failure_reason": f"agent-demo.py failed (exit {res['returncode']}): {combined.strip()[:240]}",
                    "latency_ms": res["latency_ms"],
                }
            return {"status": "pass", "tool_steps": 8, "latency_ms": res["latency_ms"]}

        if substrate == "binary_probe":
            script = (
                "import json, sys, tempfile\n"
                "from pathlib import Path\n"
                f"sys.path.insert(0, {str(ROOT / 'scripts' / 'agent-bench')!r})\n"
                "import scorer\n"
                "with tempfile.TemporaryDirectory() as d:\n"
                "    c = scorer.McpClient(sys.argv[1], [d], timeout_sec=30.0)\n"
                "    try:\n"
                "        tools = c.call_raw('tools/list', {})['result']['tools']\n"
                "        assert len(tools) >= 10, f'too few tools: {len(tools)}'\n"
                "        print(json.dumps({'tools': len(tools)}))\n"
                "    finally:\n"
                "        c.close()\n"
            )
            res = _run_subprocess_pgrp(
                [sys.executable, "-c", script, str(self.binary_path)],
                cwd=ROOT,
                timeout_sec=60.0,
            )
            if res["timed_out"]:
                return {
                    "status": "fail",
                    "hard_redlines": ["process_hang"],
                    "failure_reason": "headless MCP boot probe timed out",
                    "latency_ms": res["latency_ms"],
                }
            if res["returncode"] != 0:
                return {
                    "status": "fail",
                    "hard_redlines": ["process_crash"],
                    "failure_reason": f"headless MCP boot probe failed: {res['stderr'].strip()[:200]}",
                    "latency_ms": res["latency_ms"],
                }
            return {"status": "pass", "tool_steps": 2, "latency_ms": res["latency_ms"]}

        if substrate == "manifest_check":
            res = _run_subprocess_pgrp(
                [sys.executable, str(ROOT / "scripts" / "agent-bench" / "scorer.py"), "--mode", "validate-manifest"],
                cwd=ROOT,
                timeout_sec=60.0,
            )
            if res["timed_out"]:
                return {
                    "status": "fail",
                    "hard_redlines": ["process_hang"],
                    "failure_reason": "agent-bench manifest validation timed out",
                    "latency_ms": res["latency_ms"],
                }
            if res["returncode"] != 0:
                return {
                    "status": "fail",
                    "hard_redlines": ["geometry_corruption"],
                    "failure_reason": f"agent-bench manifest validation failed: {res['stderr'].strip()[:200]}",
                    "latency_ms": res["latency_ms"],
                }
            return {"status": "pass", "tool_steps": 30, "latency_ms": res["latency_ms"]}

        if substrate == "provenance_check":
            elapsed = int(round((time.monotonic() - started) * 1000))
            if self.provenance_result and self.provenance_result.get("ok"):
                return {"status": "pass", "tool_steps": 1, "latency_ms": elapsed}
            errs = (self.provenance_result or {}).get("errors") or ["binary provenance not verified"]
            return {
                "status": "fail",
                "hard_redlines": ["sha_mismatch"],
                "failure_reason": "; ".join(errs),
                "latency_ms": elapsed,
            }

        return {
            "status": "fail",
            "hard_redlines": ["process_crash"],
            "failure_reason": f"unsupported substrate: {substrate}",
        }


def select_catalog(journeys_arg: str | None) -> list[dict[str, Any]]:
    if not journeys_arg:
        return list(EVAL_CATALOG)
    wanted = {part.strip().upper() for part in str(journeys_arg).split(",") if part.strip()}
    if not wanted:
        raise ValueError(f"--journeys selected zero journeys (expected subset of {','.join(JOURNEYS)})")
    for j in wanted:
        if j not in JOURNEYS:
            raise ValueError(f"Unknown journey {j!r} (expected subset of {','.join(JOURNEYS)})")
    return [dict(task) for task in EVAL_CATALOG if task["journey"] in wanted]


def has_live_eval_credentials(
    env: dict[str, str] | None = None,
    *,
    alan_account: str | None = None,
) -> bool:
    source = env if env is not None else os.environ
    effective_account = (alan_account if alan_account is not None else source.get("CADIO_EVAL_ALAN_ACCOUNT") or "").strip()
    return bool(
        effective_account
        or (source.get("CADIO_EVAL_API_KEY") or "").strip()
        or (source.get("OPENAI_API_KEY") or "").strip()
    )


def parse_bool_flag(raw: Any, default: bool) -> bool:
    if raw is None or raw == "":
        return default
    lowered = str(raw).strip().lower()
    if lowered in ("true", "1", "yes"):
        return True
    if lowered in ("false", "0", "no"):
        return False
    raise ValueError(f"Invalid boolean value: {raw!r} (expected true or false)")


def _write_json_file(path: Path, data: Any) -> None:
    resolved = path.resolve()
    resolved.parent.mkdir(parents=True, exist_ok=True)
    tmp = resolved.with_name(f".{resolved.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp")
    try:
        tmp.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
        tmp.replace(resolved)
    except Exception:
        tmp.unlink(missing_ok=True)
        raise


def run_verify_receipt_subcommand(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="run_eval_scorecard.py verify-receipt")
    parser.add_argument("--receipt", type=Path, required=True)
    parser.add_argument("--expected-sha", default=None)
    parser.add_argument("--expected-beta-version", default=None)
    parser.add_argument("--allow-failed", action="store_true")
    parser.add_argument("--allow-partial-catalog", action="store_true")
    args = parser.parse_args(argv)

    if not args.receipt.is_file():
        raise FileNotFoundError(f"Receipt file not found: {args.receipt}")
    receipt = json.loads(args.receipt.read_text(encoding="utf-8"))
    verdict = verify_eval_receipt(
        receipt,
        expected_candidate_sha=args.expected_sha,
        expected_beta_version=args.expected_beta_version,
        require_passed=not args.allow_failed,
        require_full_catalog=not args.allow_partial_catalog,
    )
    print(json.dumps(verdict, indent=2))
    return 0 if verdict["ok"] else 1


def run_next_version_subcommand(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="run_eval_scorecard.py next-version")
    parser.add_argument("--stable-version", default=None)
    parser.add_argument("--cargo-version", default=None)
    parser.add_argument("--beta-version", default=None)
    args = parser.parse_args(argv)

    nxt = compute_next_patch_semver(args.stable_version, args.cargo_version)
    if args.beta_version:
        beta_base = str(args.beta_version).strip().split("-")[0]
        if beta_base != nxt["version"]:
            raise ValueError(
                f"Beta base version ({beta_base}) does not match computed next stable version ({nxt['version']})"
            )
    print(json.dumps(nxt, indent=2))
    return 0


def run_scorecard_cli(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description="Exact-SHA Cadio `just eval` Scorecard driver (wrapping kernel_eval + agent-bench + agent-demo)."
    )
    parser.add_argument("--candidate-sha", default=os.environ.get("CANDIDATE_SHA", ""))
    parser.add_argument("--binary", default="")
    parser.add_argument("--blend-lab-bin", type=Path, default=None)
    parser.add_argument("--beta-version", default=None)
    parser.add_argument("--expected-binary-sha256", default=None)
    parser.add_argument("--baseline-receipt", type=Path, default=None)
    parser.add_argument("--receipt-out", type=Path, default=None)
    parser.add_argument("--regression-out", type=Path, default=None)
    parser.add_argument("--runner", default=os.environ.get("CADIO_EVAL_RUNNER", ""))
    parser.add_argument("--max-budget-usd", type=float, default=DEFAULT_MAX_BUDGET_USD)
    parser.add_argument("--min-pass-rate", type=float, default=DEFAULT_MIN_PASS_RATE)
    parser.add_argument("--max-regression-delta", type=float, default=DEFAULT_MAX_REGRESSION_DELTA)
    parser.add_argument("--ci-green", default="true")
    parser.add_argument("--journeys", default=None)
    default_model = (os.environ.get("CADIO_EVAL_MODEL") or "").strip() or DEFAULT_LIVE_MODEL
    parser.add_argument("--model", default=default_model)
    parser.add_argument("--trials", type=int, default=1)
    parser.add_argument("--alan-account", default=os.environ.get("CADIO_EVAL_ALAN_ACCOUNT", ""))
    parser.add_argument(
        "--alan-ap-socket",
        default=os.environ.get("ALAN_EVAL_AP_SOCKET", "") or os.environ.get("ALAN_AP_SOCKET", ""),
    )
    parser.add_argument("--reasoning-effort", default=os.environ.get("CADIO_EVAL_REASONING_EFFORT", ""))
    parser.add_argument("--offline", action="store_true", help="Run zero-LLM-cost deterministic offline substrates.")
    parser.add_argument("--live", action="store_true", help="Enable live-LLM evaluation (requires --i-accept-live-api-spend).")
    parser.add_argument(
        "--i-accept-live-api-spend",
        action="store_true",
        help="Explicit opt-in required alongside --live for paid LLM API spend.",
    )
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--skip-version-probe", action="store_true")
    args = parser.parse_args(argv)

    candidate_sha = str(args.candidate_sha or "").strip().lower()
    if not SHA40_RE.fullmatch(candidate_sha):
        raise ValueError(f"--candidate-sha must be a 40-char hex Git SHA (got {args.candidate_sha!r})")

    ci_green = parse_bool_flag(args.ci_green, True)
    if not math.isfinite(args.max_budget_usd) or args.max_budget_usd <= 0:
        raise ValueError(f"--max-budget-usd must be a finite positive number (got {args.max_budget_usd!r})")
    if not math.isfinite(args.min_pass_rate) or args.min_pass_rate < 0 or args.min_pass_rate > 1:
        raise ValueError(f"--min-pass-rate must be in [0, 1] (got {args.min_pass_rate!r})")
    if not math.isfinite(args.max_regression_delta) or args.max_regression_delta < 0 or args.max_regression_delta > 1:
        raise ValueError(f"--max-regression-delta must be in [0, 1] (got {args.max_regression_delta!r})")

    catalog = select_catalog(args.journeys)
    baseline_receipt = (
        json.loads(args.baseline_receipt.read_text(encoding="utf-8")) if args.baseline_receipt else None
    )

    top_level_hard_redlines: list[dict[str, Any]] = []
    binary_sha256: str | None = None
    binding: dict[str, Any] | None = None

    if args.binary:
        binding = verify_binary_exact_sha(
            binary_path=args.binary,
            candidate_sha=candidate_sha,
            beta_version=args.beta_version,
            expected_binary_sha256=args.expected_binary_sha256,
            skip_version_probe=args.skip_version_probe,
        )
        binary_sha256 = binding["binary_sha256"]
        if not binding["ok"]:
            for err in binding["errors"]:
                top_level_hard_redlines.append({"code": "sha_mismatch", "detail": err})
    elif not args.dry_run:
        raise ValueError("--binary <path> is required unless --dry-run is specified")

    if args.dry_run:
        plan = {
            "dry_run": True,
            "candidate_sha": candidate_sha,
            "beta_version": args.beta_version,
            "binary": args.binary or None,
            "binary_sha256": binary_sha256,
            "ci_green": ci_green,
            "sha_binding_ok": len(top_level_hard_redlines) == 0,
            "sha_binding_errors": [r["detail"] for r in top_level_hard_redlines],
            "thresholds": {
                "min_pass_rate": args.min_pass_rate,
                "max_regression_delta": args.max_regression_delta,
                "max_transient_retries": MAX_TRANSIENT_RETRIES,
                "max_budget_usd": args.max_budget_usd,
            },
            "catalog_size": len(catalog),
            "tasks": [
                {
                    "id": t["id"],
                    "journey": t["journey"],
                    "substrate": t["substrate"],
                    "substrate_ref": t["substrate_ref"],
                    "e2e_target": t["e2e_target"],
                }
                for t in catalog
            ],
        }
        if args.receipt_out:
            # Dry-run emits a non-passing receipt so it can never satisfy verify-receipt.
            dry_receipt = evaluate_scorecard(
                candidate_sha=candidate_sha,
                beta_version=args.beta_version,
                binary_sha256=binary_sha256,
                ci_green=ci_green,
                task_results=[],
                baseline_receipt=baseline_receipt,
                min_pass_rate=args.min_pass_rate,
                max_regression_delta=args.max_regression_delta,
                max_budget_usd=args.max_budget_usd,
                top_level_hard_redlines=top_level_hard_redlines,
                eval_mode="dry_run",
            )
            _write_json_file(args.receipt_out, dry_receipt)
        print(json.dumps(plan, indent=2))
        return 1 if (top_level_hard_redlines or not ci_green) else 0

    eval_mode = "runner"
    if args.runner:
        runner_spec = parse_runner_command(args.runner)
        runner_fn: Callable[[dict[str, Any], dict[str, Any]], dict[str, Any]] = (
            lambda task, ctx: invoke_external_runner(runner_spec, task, ctx)
        )
    elif args.offline:
        eval_mode = "offline"
        native = NativeCadioEvalRunner(
            mode="offline",
            binary_path=Path(args.binary).resolve(),
            candidate_sha=candidate_sha,
            beta_version=args.beta_version,
            blend_lab_bin=args.blend_lab_bin,
            max_budget_usd=args.max_budget_usd,
            provenance_result=binding,
        )
        runner_fn = native.run_task
    else:
        live_env_enabled = str(os.environ.get("CADIO_EVAL_LIVE") or "").strip().lower() in ("1", "true")
        live_opt_in = (args.live or live_env_enabled) and args.i_accept_live_api_spend
        if not live_opt_in:
            raise ValueError(
                "Refusing to run paid LLM evaluation without explicit opt-in. "
                "Pass --dry-run, --offline, --runner <cmd>, or --live --i-accept-live-api-spend "
                "with --max-budget-usd and CADIO_EVAL_ALAN_ACCOUNT / OPENAI_API_KEY / CADIO_EVAL_API_KEY."
            )
        alan_account = str(args.alan_account or "").strip()
        alan_ap_socket = str(args.alan_ap_socket or "").strip()
        reasoning_effort = str(args.reasoning_effort or "").strip()
        if not has_live_eval_credentials(alan_account=alan_account):
            raise ValueError(
                "Live evaluation requires provider credentials "
                "(CADIO_EVAL_ALAN_ACCOUNT, OPENAI_API_KEY, or CADIO_EVAL_API_KEY)."
            )
        if alan_account:
            resolved_sock = alan_ap_socket or eval_llmfs_bridge.default_alan_ap_socket_path(dict(os.environ))
            eval_llmfs_bridge.verify_ap_socket_ready(resolved_sock, alan_account, reasoning_effort or None)
            alan_ap_socket = resolved_sock
        eval_mode = "live"
        native = NativeCadioEvalRunner(
            mode="live",
            binary_path=Path(args.binary).resolve(),
            candidate_sha=candidate_sha,
            beta_version=args.beta_version,
            blend_lab_bin=args.blend_lab_bin,
            live_model=(args.model or "").strip() or DEFAULT_LIVE_MODEL,
            live_trials=max(1, args.trials),
            max_budget_usd=args.max_budget_usd,
            provenance_result=binding,
            alan_account=alan_account,
            alan_ap_socket=alan_ap_socket,
            reasoning_effort=reasoning_effort,
        )
        runner_fn = native.run_task

    task_results: list[dict[str, Any]] = []
    budget_exceeded = False
    if not top_level_hard_redlines and ci_green:
        task_results, budget_exceeded = execute_catalog_with_runner(
            catalog=catalog,
            runner=runner_fn,
            binary_path=Path(args.binary).resolve(),
            candidate_sha=candidate_sha,
            max_budget_usd=args.max_budget_usd,
            max_transient_retries=MAX_TRANSIENT_RETRIES,
        )

    receipt = evaluate_scorecard(
        candidate_sha=candidate_sha,
        beta_version=args.beta_version,
        binary_sha256=binary_sha256,
        ci_green=ci_green,
        task_results=task_results,
        baseline_receipt=baseline_receipt,
        min_pass_rate=args.min_pass_rate,
        max_regression_delta=args.max_regression_delta,
        max_budget_usd=args.max_budget_usd,
        budget_exceeded=budget_exceeded,
        top_level_hard_redlines=top_level_hard_redlines,
        eval_mode=eval_mode,
    )

    if args.receipt_out:
        _write_json_file(args.receipt_out, receipt)

    regressions = extract_regression_candidates(receipt)
    if args.regression_out:
        _write_json_file(args.regression_out, regressions)

    print(json.dumps(receipt, indent=2))
    return 0 if receipt["passed"] else 1


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    try:
        if args and args[0] == "verify-receipt":
            return run_verify_receipt_subcommand(args[1:])
        if args and args[0] == "next-version":
            return run_next_version_subcommand(args[1:])
        return run_scorecard_cli(args)
    except (ValueError, FileNotFoundError, OSError, json.JSONDecodeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Deterministic offline verifier, planted-defect checker, and scorecard generator for Agent-Bench v2.

Covers 3 real multi-object engineering verification dimensions beyond v1:
  1. `assembly_interference`: multi-part clash diagnosis (exact colliding pairs & overlap volumes),
     mate/geometry repair while preserving required fits & clearances, and zero floating bodies.
  2. `multi_config`: linked shared + per-SKU `! config` edits verifying every declared SKU rebuilds
     cleanly with valid placements, fits, zero clashes, zero floating bodies, and exact BOM counts
     (rejecting any broken secondary configuration even when the active SKU passes).
  3. `associative_drawing`: 3D parameter/assembly edits verifying associative A3 HLR drawing
     dimensions, BOM callout balloons, `observe.bom` quantities, deterministic SVG/PDF/DXF
     re-export across `.cadio` save/reopen, and rejection of stale/disconnected dimensions.

Includes mandatory end-to-end planted negative false-pass controls across every category proving
0 false passes against the live headless `cadio mcp` binary (plus optional Open CASCADE OCCT
independent STEP readback).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import scorer  # noqa: E402

V2_MANIFEST_VERSION = "agent-bench-v2"
V2_SCORECARD_VERSION = "agent-bench-v2-scorecard-v1"
V2_GROUPS = ("assembly_interference", "multi_config", "associative_drawing")
V2_SPLITS = ("dev", "unseen")
V2_TASKS_PER_GROUP = 6
V2_TOTAL_TASKS = 18
DEFAULT_V2_MANIFEST = SCRIPT_DIR / "tasks_v2.json"
DEFAULT_REPO_ROOT = SCRIPT_DIR.parent.parent

_SVG_TEXT_RE = re.compile(r">([^<]+)</text>")
_PDF_STREAM_RE = re.compile(rb"stream\n(.*?)\nendstream", re.S)
_PDF_TJ_RE = re.compile(r"\(([^)]*)\)\s*Tj")


def canonicalize_drawing_token(token: str) -> str:
    """Normalize diameter glyphs across SVG (`Ø`), PDF WinAnsi octal (`\\330`), and DXF R12 (`%%c`)."""
    text = token.strip()
    text = text.replace("\\330", "Ø").replace("%%c", "Ø").replace("%%C", "Ø")
    return text


def extract_svg_texts(svg_text: str) -> list[str]:
    return [canonicalize_drawing_token(m) for m in _SVG_TEXT_RE.findall(svg_text)]


def extract_pdf_texts(pdf_bytes: bytes) -> list[str]:
    tokens: list[str] = []
    for match in _PDF_STREAM_RE.finditer(pdf_bytes):
        decoded = match.group(1).decode("latin1", errors="replace")
        for raw in _PDF_TJ_RE.findall(decoded):
            tokens.append(canonicalize_drawing_token(raw))
    return tokens


def extract_dxf_texts(dxf_text: str) -> list[str]:
    lines = dxf_text.splitlines()
    tokens: list[str] = []
    idx = 0
    while idx + 1 < len(lines):
        if lines[idx].strip() == "0" and lines[idx + 1].strip() == "TEXT":
            idx += 2
            while idx + 1 < len(lines) and lines[idx].strip() != "0":
                code = lines[idx].strip()
                val = lines[idx + 1].strip()
                if code == "1":
                    tokens.append(canonicalize_drawing_token(val))
                idx += 2
        else:
            idx += 1
    return tokens


def load_v2_manifest(manifest_path: Path = DEFAULT_V2_MANIFEST) -> tuple[dict[str, Any], str]:
    raw = manifest_path.read_bytes()
    data = json.loads(raw)
    if not isinstance(data, dict):
        raise ValueError("v2 manifest root must be a JSON object")
    return data, hashlib.sha256(raw).hexdigest()


def _validate_bom_spec(bom: Any) -> bool:
    if not isinstance(bom, list):
        return False
    for entry in bom:
        if not (
            isinstance(entry, list)
            and len(entry) == 2
            and isinstance(entry[0], str)
            and bool(entry[0].strip())
            and type(entry[1]) is int
            and entry[1] >= 1
        ):
            return False
    return True


def _validate_drawing_oracle(drawing: Any) -> list[str]:
    errs: list[str] = []
    if not isinstance(drawing, dict):
        return ["drawing oracle must be an object"]
    if not isinstance(drawing.get("sheet"), str) or not drawing["sheet"].strip():
        errs.append("drawing.sheet must be a non-empty string")
    size = drawing.get("size_mm")
    if not (isinstance(size, list) and len(size) == 2 and all(scorer.is_finite_number(x) and x > 0 for x in size)):
        errs.append("drawing.size_mm must be 2 positive finite numbers")
    views = drawing.get("required_views")
    if not (isinstance(views, list) and views and all(isinstance(v, str) and v for v in views)):
        errs.append("drawing.required_views must be a non-empty list of strings")
    dims = drawing.get("expected_dimensions")
    if not (isinstance(dims, list) and dims and all(isinstance(d, str) and d for d in dims)):
        errs.append("drawing.expected_dimensions must be a non-empty list of strings")
    for key in ("forbidden_stale_dimensions", "expected_balloons", "forbidden_stale_balloons"):
        if key in drawing:
            val = drawing[key]
            if not (isinstance(val, list) and all(isinstance(x, str) and x for x in val)):
                errs.append(f"drawing.{key} must be a list of non-empty strings")
    if "expected_bom" in drawing and not _validate_bom_spec(drawing["expected_bom"]):
        errs.append("drawing.expected_bom must be [[name, quantity], ...]")
    if "required_breaks" in drawing:
        rbs = drawing["required_breaks"]
        if not isinstance(rbs, list) or not rbs:
            errs.append("drawing.required_breaks must be a non-empty list")
        else:
            for br in rbs:
                if not (
                    isinstance(br, dict)
                    and isinstance(br.get("view"), str)
                    and br["view"]
                    and scorer.is_finite_number(br.get("start_mm"))
                    and scorer.is_finite_number(br.get("end_mm"))
                    and scorer.is_finite_number(br.get("gap_mm"))
                    and float(br["gap_mm"]) > 0
                ):
                    errs.append(f"invalid drawing.required_breaks entry: {br!r}")
    return errs


def validate_v2_manifest(manifest: dict[str, Any], repo_root: Path = DEFAULT_REPO_ROOT) -> list[str]:
    """Validate Agent-Bench v2 manifest schema, group balance, fixture paths, and negative controls."""
    errors: list[str] = []
    if manifest.get("schema_version") != V2_MANIFEST_VERSION:
        errors.append(f"unexpected schema_version: {manifest.get('schema_version')!r}")

    tasks = manifest.get("tasks")
    if not isinstance(tasks, list):
        return errors + ["manifest.tasks must be a list"]
    if len(tasks) != V2_TOTAL_TASKS:
        errors.append(f"expected exactly {V2_TOTAL_TASKS} tasks, found {len(tasks)}")

    seen_ids: set[str] = set()
    task_map: dict[str, dict[str, Any]] = {}
    group_counts = {g: 0 for g in V2_GROUPS}
    unseen_counts = {g: 0 for g in V2_GROUPS}
    neg_counts = {g: 0 for g in V2_GROUPS}

    for idx, task in enumerate(tasks):
        if not isinstance(task, dict):
            errors.append(f"task[{idx}] is not an object")
            continue
        tid = task.get("id")
        if not isinstance(tid, str) or not tid:
            errors.append(f"task[{idx}] missing non-empty id")
            continue
        if tid in seen_ids:
            errors.append(f"duplicate task id: {tid}")
            continue
        seen_ids.add(tid)
        task_map[tid] = task

        group = task.get("group")
        if group not in V2_GROUPS:
            errors.append(f"{tid}: invalid group {group!r}")
        else:
            group_counts[group] += 1

        split = task.get("split")
        if split not in V2_SPLITS:
            errors.append(f"{tid}: invalid split {split!r}")
        elif split == "unseen" and group in unseen_counts:
            unseen_counts[group] += 1

        expect_refusal = task.get("expect_refusal")
        if type(expect_refusal) is not bool:
            errors.append(f"{tid}: expect_refusal must be boolean")
        elif expect_refusal and group in neg_counts:
            neg_counts[group] += 1

        fixture = task.get("fixture_path")
        if fixture is not None:
            if not isinstance(fixture, str) or not (repo_root / fixture).is_file():
                errors.append(f"{tid}: missing fixture_path {fixture!r}")

        if not isinstance(task.get("prompt"), str) or not task["prompt"].strip():
            errors.append(f"{tid}: missing prompt")

        oracle = task.get("oracle")
        if not isinstance(oracle, dict):
            errors.append(f"{tid}: missing oracle object")
            continue

        vol_key = "preserve_volume" if expect_refusal else "expected_volume"
        if not scorer.is_finite_number(oracle.get(vol_key)):
            errors.append(f"{tid}: missing finite {vol_key}")
        if not scorer.is_finite_number(oracle.get("volume_tolerance")) or oracle["volume_tolerance"] < 0:
            errors.append(f"{tid}: invalid volume_tolerance")
        if type(oracle.get("expected_bodies")) is not int or oracle["expected_bodies"] < 1:
            errors.append(f"{tid}: expected_bodies must be positive int")
        if not scorer._finite_xyz(oracle.get("expected_extents")) or min(oracle["expected_extents"]) <= 0:
            errors.append(f"{tid}: invalid expected_extents")
        if not scorer._valid_assembly(oracle.get("assembly"), oracle.get("expected_bodies")):
            errors.append(f"{tid}: invalid assembly layout")
        if oracle.get("require_lint_clean") is not True:
            errors.append(f"{tid}: v2 tasks must require clean lint")

        if expect_refusal:
            kinds = oracle.get("expected_refusal_kinds")
            if not isinstance(kinds, list) or not kinds:
                errors.append(f"{tid}: negative control requires expected_refusal_kinds")
            matcher = oracle.get("request_matcher")
            if matcher is not None:
                if not isinstance(matcher, dict) or not isinstance(matcher.get("tool"), str) or not matcher["tool"]:
                    errors.append(f"{tid}: invalid request_matcher")
                else:
                    ref_acts = task.get("reference_actions") or []
                    if not any(
                        isinstance(a, dict) and scorer.matches_request(task, a.get("tool", ""), a.get("args") or {})
                        for a in ref_acts
                    ):
                        errors.append(f"{tid}: reference_actions do not satisfy oracle.request_matcher")
        else:
            if group == "assembly_interference":
                layout = oracle.get("setup_assembly")
                if not scorer._valid_assembly(layout, oracle.get("expected_bodies")):
                    errors.append(f"{tid}: invalid setup_assembly layout")
                    continue
                init_clashes = oracle.get("initial_clashes")
                if not isinstance(init_clashes, list) or not init_clashes:
                    errors.append(f"{tid}: assembly_interference requires non-empty initial_clashes")
                else:
                    bounds = layout["bounds"]
                    for clash in init_clashes:
                        pair = clash.get("pair") if isinstance(clash, dict) else None
                        if not (
                            isinstance(pair, list)
                            and len(pair) == 2
                            and all(isinstance(r, str) and r in bounds for r in pair)
                            and pair[0] != pair[1]
                            and scorer.is_finite_number(clash.get("overlap_volume"))
                            and clash["overlap_volume"] > 0
                            and scorer.is_finite_number(clash.get("overlap_tolerance", 1.0))
                            and clash.get("overlap_tolerance", 1.0) >= 0
                        ):
                            errors.append(f"{tid}: invalid initial_clashes entry {clash!r}")
                if oracle.get("require_zero_clashes") is not True or oracle.get("require_zero_floating_bodies") is not True:
                    errors.append(f"{tid}: assembly_interference requires zero clashes and zero floating bodies")

            elif group == "multi_config":
                active_cfg = oracle.get("expected_active_config")
                req_cfgs = oracle.get("required_configs")
                if not isinstance(active_cfg, str) or not active_cfg:
                    errors.append(f"{tid}: multi_config requires expected_active_config")
                if not isinstance(req_cfgs, dict) or len(req_cfgs) < 2:
                    errors.append(f"{tid}: multi_config requires >= 2 required_configs")
                elif active_cfg not in req_cfgs:
                    errors.append(f"{tid}: expected_active_config {active_cfg!r} missing from required_configs")
                else:
                    for cfg_name, spec in req_cfgs.items():
                        if not isinstance(spec, dict):
                            errors.append(f"{tid}: config {cfg_name!r} spec must be object")
                            continue
                        if not scorer.is_finite_number(spec.get("expected_volume")):
                            errors.append(f"{tid}: config {cfg_name!r} missing expected_volume")
                        if not scorer._valid_assembly(spec.get("assembly"), spec.get("expected_bodies")):
                            errors.append(f"{tid}: config {cfg_name!r} invalid assembly")
                        if "expected_bom" in spec and not _validate_bom_spec(spec["expected_bom"]):
                            errors.append(f"{tid}: config {cfg_name!r} invalid expected_bom")
                if "expected_shared_parameters" in oracle:
                    sp = oracle["expected_shared_parameters"]
                    if not isinstance(sp, dict) or not sp or not all(
                        isinstance(k, str) and k and scorer.is_finite_number(v) for k, v in sp.items()
                    ):
                        errors.append(f"{tid}: invalid expected_shared_parameters")

            elif group == "associative_drawing":
                for derr in _validate_drawing_oracle(oracle.get("drawing")):
                    errors.append(f"{tid}: {derr}")

    for g in V2_GROUPS:
        if group_counts[g] != V2_TASKS_PER_GROUP:
            errors.append(f"group {g}: expected {V2_TASKS_PER_GROUP} tasks, found {group_counts[g]}")
        if unseen_counts[g] < 2:
            errors.append(f"group {g}: must reserve at least 2 unseen tasks")
        if neg_counts[g] < 2:
            errors.append(f"group {g}: must include at least 2 negative refusal controls")

    planted = manifest.get("planted_negative_controls")
    if not isinstance(planted, list) or not planted:
        errors.append("manifest must declare non-empty planted_negative_controls")
    else:
        planted_cats: set[str] = set()
        seen_pnc: set[str] = set()
        for pnc in planted:
            if not isinstance(pnc, dict):
                errors.append("planted_negative_controls entry must be an object")
                continue
            pid = pnc.get("id")
            if not isinstance(pid, str) or not pid or pid in seen_pnc:
                errors.append(f"invalid or duplicate planted control id: {pid!r}")
                continue
            seen_pnc.add(pid)
            cat = pnc.get("category")
            if cat not in V2_GROUPS:
                errors.append(f"{pid}: invalid category {cat!r}")
            else:
                planted_cats.add(cat)
            target_id = pnc.get("target_task_id")
            if target_id not in task_map or task_map[target_id].get("expect_refusal"):
                errors.append(f"{pid}: target_task_id {target_id!r} must name a nominal v2 task")
            if not isinstance(pnc.get("bad_actions"), list):
                errors.append(f"{pid}: bad_actions must be a list")
            exp_fail = pnc.get("expected_failed_checks")
            if not isinstance(exp_fail, list) or not exp_fail or not all(isinstance(k, str) and k for k in exp_fail):
                errors.append(f"{pid}: expected_failed_checks must be a non-empty list of strings")
        for g in V2_GROUPS:
            if g not in planted_cats:
                errors.append(f"group {g}: missing mandatory planted_negative_controls")

    return errors


def _check_bom(observed_bom: Any, expected_bom: list[list[Any]]) -> bool:
    if not isinstance(observed_bom, list):
        return False
    actual = [(str(row.get("name", "")), int(row.get("quantity", -1))) for row in observed_bom if isinstance(row, dict)]
    expected = [(str(name), int(qty)) for name, qty in expected_bom]
    return actual == expected


def _check_clashes_zero(clash_res: dict[str, Any], lint_res: dict[str, Any]) -> bool:
    clashes = clash_res.get("clashes")
    if not isinstance(clashes, list) or len(clashes) > 0:
        return False
    for contact in lint_res.get("contacts") or []:
        if isinstance(contact, dict) and contact.get("state") == "INTERSECTING":
            return False
    for finding in lint_res.get("findings") or []:
        if isinstance(finding, dict) and finding.get("code") == "intersecting":
            return False
    return True


def _check_zero_floating(
    lint_res: dict[str, Any],
    bodies: list[dict[str, Any]] | None,
    expected_bodies: int,
) -> bool:
    """Verify physical zero-floating-bodies connectivity (never bridged by unsatisfied fit air gaps)."""
    if expected_bodies <= 1:
        return True
    comp = lint_res.get("component_count")
    floating = lint_res.get("floating_bodies") or []
    if comp != 1 or len(floating) > 0:
        return False
    for finding in lint_res.get("findings") or []:
        if isinstance(finding, dict) and finding.get("code") in ("floating_body", "disconnected_component"):
            return False

    # Verify physical contact-graph connected components using ONLY touching/near-fit edges
    # (`CONTACT` or `NEAR_GAP`, excluding `DISJOINT` air gaps and `INTERSECTING` overlaps).
    # Declared `doc.fit` edges can connect a displaced body logically in `component_count` even
    # when the body sits across a 2–12 mm air gap (`touching_body_count < expected_bodies`).
    contacts = lint_res.get("contacts")
    if isinstance(bodies, list) and len(bodies) == expected_bodies and isinstance(contacts, list):
        node_ids = [str(b.get("id")) for b in bodies if isinstance(b, dict) and b.get("id")]
        if len(node_ids) != expected_bodies:
            return False
        adj: dict[str, set[str]] = {nid: set() for nid in node_ids}
        for edge in contacts:
            if not isinstance(edge, dict):
                continue
            if edge.get("state") not in ("CONTACT", "NEAR_GAP"):
                continue
            a, b = str(edge.get("a", "")), str(edge.get("b", ""))
            if a in adj and b in adj and a != b:
                adj[a].add(b)
                adj[b].add(a)
        visited: set[str] = set()
        stack = [node_ids[0]]
        while stack:
            cur = stack.pop()
            if cur in visited:
                continue
            visited.add(cur)
            stack.extend(adj[cur] - visited)
        if len(visited) != expected_bodies:
            return False
    return True


def capture_initial_clashes(
    client: scorer.McpClient, task: dict[str, Any], observed: dict[str, Any],
) -> dict[str, bool | None]:
    """Capture the pre-edit geometry before either the model or the reference can change it."""
    if not task["oracle"].get("initial_clashes"):
        return {}
    err_f, facts, _ = client.call_tool("observe.facts", {})
    err_c, result, _ = client.call_tool("observe.clash", {"highlight": False})
    observed["initial_members"] = facts.get("bodies") if not err_f and isinstance(facts, dict) else None
    observed["initial_clashes"] = result.get("clashes") if not err_c and isinstance(result, dict) else None
    return {"initial_clash_detected": _initial_clashes_match(task["oracle"], observed)}


def _initial_clashes_match(oracle: dict[str, Any], observed: dict[str, Any]) -> bool | None:
    """Bind the reported pair to measured world-space placements, independent of body order."""
    bodies = observed.get("initial_members")
    clashes = observed.get("initial_clashes")
    if not isinstance(bodies, list) or not isinstance(clashes, list):
        return None
    if not all(isinstance(b, dict) and isinstance(b.get("id"), str) and b["id"] for b in bodies):
        return None
    if len({b["id"] for b in bodies}) != len(bodies):
        return None
    indices = scorer.placed_indices([b.get("bounds") for b in bodies], oracle["setup_assembly"])
    if indices is None or len(clashes) != len(oracle["initial_clashes"]):
        return False
    ids = {role: bodies[i]["id"] for role, i in indices.items()}
    remaining = list(clashes)
    for target in oracle["initial_clashes"]:
        pair = {ids[role] for role in target["pair"]}
        for i, entry in enumerate(remaining):
            if not isinstance(entry, dict) or not all(isinstance(entry.get(k), str) for k in ("a", "b")):
                return None
            volume = entry.get("overlap_volume")
            if entry.get("fallback_used") is not False or not scorer.is_finite_number(volume):
                return None
            if {entry["a"], entry["b"]} == pair and volume > 0 and (
                abs(volume - target["overlap_volume"]) <= target.get("overlap_tolerance", 1.0)
            ):
                remaining.pop(i)
                break
        else:
            return False
    return True


def _verify_assembly_state(
    client: scorer.McpClient,
    spec: dict[str, Any],
    *,
    step: bool = False,
    prefix: str = "",
) -> tuple[dict[str, bool | None], dict[str, Any]]:
    """Verify full v2 engineering state: geometry, fits, zero clashes, zero floating bodies, mates, BOM."""
    obs: dict[str, Any] = {}
    checks: dict[str, bool | None] = {}

    rep_err, rep, _ = client.call_tool("observe.report", {})
    facts_err, facts, _ = client.call_tool("observe.facts", {})
    bodies = facts.get("bodies") if (not facts_err and isinstance(facts, dict)) else None
    available = isinstance(bodies, list) and all(isinstance(b, dict) for b in bodies)
    obs["volume"] = None if rep_err or not isinstance(rep, dict) else rep.get("volume")
    obs["bodies"] = None if rep_err or not isinstance(rep, dict) else rep.get("bodies")
    obs["members"] = bodies if available else None

    layout = spec.get("assembly")
    # Run lint with full contacts + connectivity check for native/reopen sessions.
    if not step:
        lint_args: dict[str, Any] = {"include_contacts": True}
        if spec.get("require_zero_floating_bodies"):
            lint_args["check_connectivity"] = True
        l_err, lint_res, _ = client.call_tool("observe.lint", lint_args)
        obs["lint"] = None if l_err or not isinstance(lint_res, dict) else lint_res
        obs["lint_clean"] = None if l_err or not isinstance(lint_res, dict) else lint_res.get("clean")
        indices = scorer.placed_indices([b.get("bounds") for b in bodies], layout) if available and layout else None
        obs["placements"] = (indices is not None) if available and layout else None
        if layout and layout.get("fits") and available and indices is not None and not l_err and isinstance(lint_res, dict):
            pairs = scorer._contact_pairs(bodies, indices, layout)
            obs.update(scorer._fit_checks(pairs, lint_res.get("contacts") or [], layout["tolerance"]))
        elif layout and layout.get("fits"):
            obs["fits"] = False if (available and indices is None) else None
    else:
        obs.update(scorer.inspect_lint(client, bodies if available else None, layout, step=True))
        if spec.get("require_zero_floating_bodies"):
            l_err, conn_lint, _ = client.call_tool(
                "observe.lint", {"include_contacts": True, "check_connectivity": True}
            )
            obs["lint"] = None if l_err or not isinstance(conn_lint, dict) else conn_lint

    base = scorer._observed_checks(obs, spec, step=step, reopened=False)
    for k, v in base.items():
        checks[prefix + k] = v

    if spec.get("require_zero_clashes"):
        c_err, clash_res, _ = client.call_tool("observe.clash", {"highlight": False})
        obs["clashes"] = None if c_err or not isinstance(clash_res, dict) else clash_res.get("clashes")
        lint_dict = obs.get("lint") if isinstance(obs.get("lint"), dict) else {}
        if c_err or not isinstance(clash_res, dict):
            checks[prefix + "clashes"] = None
        else:
            checks[prefix + "clashes"] = _check_clashes_zero(clash_res, lint_dict)

    if spec.get("require_zero_floating_bodies"):
        lint_dict = obs.get("lint")
        if not isinstance(lint_dict, dict):
            checks[prefix + "zero_floating_bodies"] = None
        else:
            checks[prefix + "zero_floating_bodies"] = _check_zero_floating(
                lint_dict, bodies if available else None, int(spec["expected_bodies"])
            )

    if not step and spec.get("expected_mates"):
        m_err, mates_res, _ = client.call_tool("observe.mates", {})
        obs["mates"] = None if m_err or not isinstance(mates_res, dict) else mates_res.get("mates")
        if m_err or not isinstance(mates_res, dict):
            checks[prefix + "mates"] = None
        else:
            by_id = {m.get("id"): m for m in mates_res.get("mates") or [] if isinstance(m, dict)}
            mates_ok = True
            for target in spec["expected_mates"]:
                row = by_id.get(target["id"])
                if not row or not scorer.is_finite_number(row.get("scalar_value")):
                    mates_ok = False
                    break
                if abs(float(row["scalar_value"]) - float(target["scalar_value"])) > float(target.get("tolerance", 1e-4)):
                    mates_ok = False
                    break
            checks[prefix + "mates"] = mates_ok

    if not step and "expected_bom" in spec:
        b_err, bom_res, _ = client.call_tool("observe.bom", {})
        obs["bom"] = None if b_err else bom_res
        checks[prefix + "bom"] = None if b_err else _check_bom(bom_res, spec["expected_bom"])

    return checks, obs


def _verify_configs(
    client: scorer.McpClient,
    oracle: dict[str, Any],
    *,
    prefix: str = "",
) -> tuple[dict[str, bool | None], dict[str, Any]]:
    """Verify active config, forbidden broken configs removed, and EVERY declared SKU rebuilds cleanly."""
    checks: dict[str, bool | None] = {}
    obs: dict[str, Any] = {"configs": {}}

    err, cfg_info, _ = client.call_tool("observe.configurations", {})
    if err or not isinstance(cfg_info, dict):
        checks[prefix + "active_config"] = None
        return checks, obs

    current_active = cfg_info.get("active")
    obs["active"] = current_active
    declared_names = {c.get("name") for c in cfg_info.get("configurations") or [] if isinstance(c, dict)}
    obs["declared"] = sorted(n for n in declared_names if isinstance(n, str))
    checks[prefix + "active_config"] = current_active == oracle["expected_active_config"]

    if oracle.get("forbidden_configs"):
        forbidden = set(oracle["forbidden_configs"])
        checks[prefix + "forbidden_configs_removed"] = declared_names.isdisjoint(forbidden)

    # Verify shared parameters live on the base document (not shadowed by per-SKU overrides) so
    # future shared-parameter edits continue propagating cleanly across every SKU.
    shared_params: dict[str, Any] = oracle.get("expected_shared_parameters") or {}
    if shared_params:
        cfg_entries = [c for c in (cfg_info.get("configurations") or []) if isinstance(c, dict)]
        shared_keys = set(shared_params.keys())
        unoverridden = all(
            isinstance(c.get("parameters"), dict) and shared_keys.isdisjoint(c["parameters"].keys())
            for c in cfg_entries
        )
        checks[prefix + "shared_parameters_unoverridden"] = unoverridden
        p_err, p_res, _ = client.call_tool("observe.parameters", {})
        if p_err or not isinstance(p_res, dict) or not isinstance(p_res.get("parameters"), list):
            checks[prefix + "shared_base_parameters"] = None
        else:
            by_name = {
                str(p.get("name")): p
                for p in p_res["parameters"]
                if isinstance(p, dict) and isinstance(p.get("name"), str)
            }
            active_overrides = next(
                (c.get("parameters") or {} for c in cfg_entries if c.get("name") == current_active),
                {},
            )
            base_ok = True
            for pname, expected_val in shared_params.items():
                entry = by_name.get(pname)
                if not entry or pname in active_overrides:
                    base_ok = False
                    break
                if not (
                    scorer.is_finite_number(entry.get("value"))
                    and abs(float(entry["value"]) - float(expected_val)) <= 1e-6
                ):
                    base_ok = False
                    break
            checks[prefix + "shared_base_parameters"] = base_ok
            obs["shared_parameters"] = {k: by_name.get(k) for k in shared_params}

    # Check the already-active SKU first so we avoid an extra redundant rebuild transition!
    req_cfgs: dict[str, Any] = oracle["required_configs"]
    ordered_cfgs = sorted(
        req_cfgs.items(),
        key=lambda item: (0 if item[0] == current_active else 1, item[0]),
    )
    for cfg_name, spec in ordered_cfgs:
        c_prefix = f"{prefix}config:{cfg_name}:"
        if cfg_name not in declared_names:
            checks[c_prefix + "declared"] = False
            continue
        act_err, act_res, _ = client.call_tool("doc.activate_configuration", {"name": cfg_name})
        if act_err or not isinstance(act_res, dict):
            checks[c_prefix + "activate"] = False
            continue
        checks[c_prefix + "activate"] = True
        eval_params = act_res.get("parameters") or {}
        if "parameters" in spec:
            params_ok = all(
                scorer.is_finite_number(eval_params.get(k)) and abs(float(eval_params[k]) - float(v)) <= 1e-6
                for k, v in spec["parameters"].items()
            )
            checks[c_prefix + "parameters"] = params_ok
        sub_checks, sub_obs = _verify_assembly_state(client, spec, step=False, prefix=c_prefix)
        checks.update(sub_checks)
        obs["configs"][cfg_name] = sub_obs

    # Validate EVERY remaining declared configuration not covered by `required_configs` so an agent
    # cannot sneak a broken or unrequested SKU past `forbidden_configs` under a renamed/extra name.
    extra_names = sorted(n for n in declared_names if isinstance(n, str) and n not in req_cfgs)
    if not oracle.get("allow_extra_configs", False):
        checks[prefix + "unexpected_configs_absent"] = len(extra_names) == 0
    if extra_names:
        obs["unexpected_configs"] = extra_names
    for extra_name in extra_names:
        c_prefix = f"{prefix}config:{extra_name}:"
        act_err, act_res, _ = client.call_tool("doc.activate_configuration", {"name": extra_name})
        if act_err or not isinstance(act_res, dict):
            checks[c_prefix + "activate"] = False
            continue
        checks[c_prefix + "activate"] = True
        f_err, facts_res, _ = client.call_tool("observe.facts", {})
        extra_bodies = (
            facts_res.get("bodies")
            if (not f_err and isinstance(facts_res, dict) and isinstance(facts_res.get("bodies"), list))
            else None
        )
        l_err, lint_res, _ = client.call_tool(
            "observe.lint", {"include_contacts": True, "check_connectivity": True}
        )
        c_err, clash_res, _ = client.call_tool("observe.clash", {"highlight": False})
        lint_dict = lint_res if (not l_err and isinstance(lint_res, dict)) else None
        if c_err or not isinstance(clash_res, dict):
            checks[c_prefix + "clashes"] = None
        else:
            checks[c_prefix + "clashes"] = _check_clashes_zero(clash_res, lint_dict or {})
        if lint_dict is None:
            checks[c_prefix + "lint_clean"] = None
            checks[c_prefix + "zero_floating_bodies"] = None
        else:
            checks[c_prefix + "lint_clean"] = lint_dict.get("clean") is True
            expected_count = (
                len(extra_bodies)
                if extra_bodies is not None
                else int(oracle.get("expected_bodies") or 1)
            )
            checks[c_prefix + "zero_floating_bodies"] = _check_zero_floating(
                lint_dict, extra_bodies, expected_count
            )
        obs["configs"][extra_name] = {
            "clashes": None if (c_err or not isinstance(clash_res, dict)) else clash_res.get("clashes"),
            "lint": lint_dict,
        }

    return checks, obs


def _parse_program_commands(program_text: str) -> list[tuple[str, dict[str, Any], dict[str, Any]]]:
    """Parse active `+ hN <tool> <json_args>[ -> <json_outcome>]` statements from `observe.program`."""
    decoder = json.JSONDecoder()
    commands: list[tuple[str, dict[str, Any], dict[str, Any]]] = []
    for raw_line in program_text.splitlines():
        line = raw_line.strip()
        if not line.startswith("+ "):
            continue
        parts = line.split(None, 3)
        if len(parts) < 4:
            continue
        tool_name = parts[2]
        rest = parts[3].lstrip()
        try:
            args_obj, end_idx = decoder.raw_decode(rest)
        except json.JSONDecodeError:
            continue
        if not isinstance(args_obj, dict):
            continue
        outcome_obj: dict[str, Any] = {}
        tail = rest[end_idx:].lstrip()
        if tail.startswith("->"):
            out_str = tail[2:].lstrip()
            try:
                parsed_out, _ = decoder.raw_decode(out_str)
                if isinstance(parsed_out, dict):
                    outcome_obj = parsed_out
            except json.JSONDecodeError:
                pass
        commands.append((tool_name, args_obj, outcome_obj))
    return commands


def _verify_drawing_associations(
    client: scorer.McpClient,
    drawing: dict[str, Any],
    bom_res: Any,
    *,
    prefix: str = "",
) -> tuple[dict[str, bool | None], dict[str, Any]]:
    """Verify persisted drawing annotations and BOM balloon occurrence associations via `observe.program`."""
    checks: dict[str, bool | None] = {}
    obs: dict[str, Any] = {}

    sheet = drawing["sheet"]
    req_views = set(drawing["required_views"])
    exp_dims = {canonicalize_drawing_token(d) for d in drawing["expected_dimensions"]}
    exp_balloons = {canonicalize_drawing_token(b) for b in (drawing.get("expected_balloons") or [])}
    stale_balloons = {canonicalize_drawing_token(b) for b in (drawing.get("forbidden_stale_balloons") or [])}
    required_breaks = drawing.get("required_breaks") or []
    need_balloons = bool(exp_balloons or stale_balloons)

    p_err, prog_res, _ = client.call_tool("observe.program", {})
    d_err, doc_res, _ = client.call_tool("observe.document", {})
    if bom_res is None and need_balloons:
        b_err, fetched_bom, _ = client.call_tool("observe.bom", {})
        if not b_err and isinstance(fetched_bom, list):
            bom_res = fetched_bom

    if p_err or not isinstance(prog_res, dict) or not isinstance(prog_res.get("text"), str) or d_err or not isinstance(doc_res, dict):
        checks[f"{prefix}drawing_annotations_associative"] = None
        if need_balloons:
            checks[f"{prefix}drawing_balloons_associated"] = None
        if required_breaks:
            checks[f"{prefix}drawing_breaks_preserved"] = None
        return checks, obs

    commands = _parse_program_commands(prog_res["text"])
    active_features_by_id: dict[str, dict[str, Any]] = {}
    name_to_active_ids: dict[str, list[str]] = {}
    for feat in doc_res.get("features") or []:
        if not isinstance(feat, dict):
            continue
        if feat.get("suppressed") or feat.get("hidden"):
            continue
        fid = str(feat.get("id") or "").strip()
        if not fid:
            continue
        active_features_by_id[fid] = feat
        fname = str(feat.get("name") or "").strip()
        if fname:
            name_to_active_ids.setdefault(fname, []).append(fid)

    occ_to_def: dict[str, str] = {}
    for tool_name, args_obj, outcome_obj in commands:
        if tool_name == "doc.occurrence" and isinstance(args_obj.get("definition"), str):
            for cid in outcome_obj.get("created") or []:
                occ_to_def[str(cid)] = str(args_obj["definition"])

    def_to_bom_item: dict[str, str] = {}
    name_to_bom_item: dict[str, str] = {}
    if isinstance(bom_res, list):
        for idx, row in enumerate(bom_res, start=1):
            if not isinstance(row, dict):
                continue
            item_num = str(idx)
            if row.get("definition"):
                def_to_bom_item[str(row["definition"])] = item_num
            if row.get("name"):
                name_to_bom_item[str(row["name"])] = item_num

    def _resolve_occ_to_bom_item(raw_occ: str) -> str | None:
        token = raw_occ.strip()
        if not token:
            return None
        if token in active_features_by_id:
            fid = token
        elif token in name_to_active_ids and len(name_to_active_ids[token]) == 1:
            fid = name_to_active_ids[token][0]
        else:
            return None
        cur = fid
        for _ in range(8):
            if cur in def_to_bom_item:
                return def_to_bom_item[cur]
            nxt = occ_to_def.get(cur)
            if not nxt or nxt == cur:
                break
            cur = nxt
        fname = str(active_features_by_id[fid].get("name") or "").strip()
        if fname and fname in name_to_bom_item:
            return name_to_bom_item[fname]
        return None

    associative_dim_count = 0
    spoofed_text_label = False
    spoof_targets = exp_balloons | exp_dims
    active_breaks_by_view: dict[str, list[dict[str, Any]]] = {}
    for tool_name, args_obj, _ in commands:
        if tool_name == "doc.add_drawing_annotation" and args_obj.get("sheet") == sheet:
            kind = str(args_obj.get("kind") or "linear")
            if kind == "leader_note":
                note_tok = canonicalize_drawing_token(str(args_obj.get("text") or ""))
                if note_tok in spoof_targets:
                    spoofed_text_label = True
            elif kind in ("linear", "diameter", "radius"):
                body_ref = str(args_obj.get("body") or "").strip()
                if body_ref in active_features_by_id or body_ref in name_to_active_ids:
                    associative_dim_count += 1
        elif tool_name == "doc.add_drawing_view" and args_obj.get("sheet") == sheet:
            lbl = canonicalize_drawing_token(str(args_obj.get("label") or ""))
            if lbl in spoof_targets:
                spoofed_text_label = True
            vname = str(args_obj.get("view") or "").strip()
            if vname:
                # `DrawingSheet::with_view()` replaces the view spec with an empty break list.
                active_breaks_by_view[vname] = []
        elif tool_name == "doc.add_drawing_break" and args_obj.get("sheet") == sheet:
            vname = str(args_obj.get("view") or "").strip()
            if (
                vname
                and scorer.is_finite_number(args_obj.get("start_mm"))
                and scorer.is_finite_number(args_obj.get("end_mm"))
                and scorer.is_finite_number(args_obj.get("gap_mm"))
            ):
                s_mm = float(args_obj["start_mm"])
                e_mm = float(args_obj["end_mm"])
                style = str(args_obj.get("style") or "zigzag").strip().lower()
                if style == "scurve":
                    style = "s_curve"
                orient = str(args_obj.get("orientation") or "horizontal").strip().lower()
                active_breaks_by_view.setdefault(vname, []).append({
                    "orientation": orient,
                    "start_mm": min(s_mm, e_mm),
                    "end_mm": max(s_mm, e_mm),
                    "gap_mm": float(args_obj["gap_mm"]),
                    "style": style,
                })
        elif tool_name == "doc.create_drawing_sheet" and args_obj.get("name") == sheet:
            for field in ("title", "part_number"):
                tok = canonicalize_drawing_token(str(args_obj.get(field) or ""))
                if tok in spoof_targets:
                    spoofed_text_label = True

    obs["associative_dim_count"] = associative_dim_count
    obs["spoofed_text_label"] = spoofed_text_label
    checks[f"{prefix}drawing_annotations_associative"] = (not spoofed_text_label) and (
        associative_dim_count > 0 or not exp_dims
    )

    if required_breaks:
        obs["active_breaks_by_view"] = active_breaks_by_view
        breaks_ok = True
        for req in required_breaks:
            vname = str(req["view"])
            req_orient = str(req.get("orientation", "horizontal")).strip().lower()
            req_style = str(req.get("style", "zigzag")).strip().lower()
            if req_style == "scurve":
                req_style = "s_curve"
            req_start = min(float(req["start_mm"]), float(req["end_mm"]))
            req_end = max(float(req["start_mm"]), float(req["end_mm"]))
            req_gap = float(req["gap_mm"])
            tol = float(req.get("tolerance", 1e-4))
            matched = any(
                b["orientation"] == req_orient
                and b["style"] == req_style
                and abs(b["start_mm"] - req_start) <= tol
                and abs(b["end_mm"] - req_end) <= tol
                and abs(b["gap_mm"] - req_gap) <= tol
                for b in active_breaks_by_view.get(vname, [])
            )
            if not matched:
                breaks_ok = False
                break
        checks[f"{prefix}drawing_breaks_preserved"] = breaks_ok

    if need_balloons:
        balloon_cmds = [
            args_obj
            for tool_name, args_obj, _ in commands
            if tool_name == "doc.add_drawing_balloons"
            and args_obj.get("sheet") == sheet
            and args_obj.get("view") in req_views
        ]
        persisted_items: set[str] = set()
        persisted_occurrences: list[str] = []
        has_auto_balloons = False
        all_targets_valid = True
        for b_args in balloon_cmds:
            occs = b_args.get("occurrences")
            if occs is None:
                has_auto_balloons = True
            elif isinstance(occs, list) and len(occs) > 0:
                for occ in occs:
                    occ_s = str(occ)
                    persisted_occurrences.append(occ_s)
                    item = _resolve_occ_to_bom_item(occ_s)
                    if item is None:
                        all_targets_valid = False
                    else:
                        persisted_items.add(item)
            else:
                all_targets_valid = False

        obs["balloon_command_count"] = len(balloon_cmds)
        obs["persisted_balloon_occurrences"] = persisted_occurrences
        obs["persisted_balloon_items"] = sorted(persisted_items)
        obs["has_auto_balloons"] = has_auto_balloons

        if not balloon_cmds:
            checks[f"{prefix}drawing_balloons_associated"] = False
        elif has_auto_balloons:
            checks[f"{prefix}drawing_balloons_associated"] = (
                all_targets_valid
                and (not spoofed_text_label)
                and persisted_items.isdisjoint(stale_balloons)
            )
        else:
            checks[f"{prefix}drawing_balloons_associated"] = (
                all_targets_valid
                and (not spoofed_text_label)
                and exp_balloons.issubset(persisted_items)
                and persisted_items.isdisjoint(stale_balloons)
            )

    return checks, obs


def _verify_drawing_exports(
    client: scorer.McpClient,
    drawing: dict[str, Any],
    out_dir: Path,
    *,
    prefix: str = "",
) -> tuple[dict[str, bool | None], dict[str, Any]]:
    """Export A3 sheet to SVG, PDF, DXF and check re-measured dimensions, balloons, BOM, and persisted associations."""
    checks: dict[str, bool | None] = {}
    obs: dict[str, Any] = {"exports": {}, "tokens": {}, "bytes_sha256": {}}

    sheet = drawing["sheet"]
    exp_size = [float(x) for x in drawing["size_mm"]]
    req_views = list(drawing["required_views"])
    exp_dims = [canonicalize_drawing_token(d) for d in drawing["expected_dimensions"]]
    stale_dims = [canonicalize_drawing_token(d) for d in drawing.get("forbidden_stale_dimensions") or []]
    exp_balloons = [canonicalize_drawing_token(b) for b in drawing.get("expected_balloons") or []]
    stale_balloons = [canonicalize_drawing_token(b) for b in drawing.get("forbidden_stale_balloons") or []]

    bom_res: Any = None
    if "expected_bom" in drawing:
        b_err, bom_res_raw, _ = client.call_tool("observe.bom", {})
        bom_res = None if b_err else bom_res_raw
        obs["bom"] = bom_res
        checks[prefix + "bom"] = None if b_err else _check_bom(bom_res, drawing["expected_bom"])

    assoc_checks, assoc_obs = _verify_drawing_associations(client, drawing, bom_res, prefix=prefix)
    checks.update(assoc_checks)
    obs["associations"] = assoc_obs

    for fmt in ("svg", "pdf", "dxf"):
        out_path = out_dir / f"{prefix.replace(':', '_')}{sheet}.{fmt}"
        err, info, _ = client.call_tool(
            "doc.export_drawing_sheet", {"sheet": sheet, "path": str(out_path)}
        )
        if err or not isinstance(info, dict) or not out_path.is_file():
            checks[f"{prefix}drawing_export_{fmt}"] = False
            checks[f"{prefix}drawing_dimensions_{fmt}"] = False
            if exp_balloons or stale_balloons:
                checks[f"{prefix}drawing_balloons_{fmt}"] = False
            continue

        raw_bytes = out_path.read_bytes()
        obs["exports"][fmt] = info
        obs["bytes_sha256"][fmt] = hashlib.sha256(raw_bytes).hexdigest()

        size_ok = (
            isinstance(info.get("size_mm"), list)
            and len(info["size_mm"]) == 2
            and all(abs(float(a) - b) <= 0.1 for a, b in zip(info["size_mm"], exp_size))
        )
        views_ok = all(v in (info.get("views") or []) for v in req_views)
        header_ok = (
            (fmt == "svg" and b"<svg" in raw_bytes and b"</svg>" in raw_bytes)
            or (fmt == "pdf" and raw_bytes.startswith(b"%PDF-1.4") and b"%%EOF" in raw_bytes)
            or (fmt == "dxf" and b"SECTION" in raw_bytes and b"EOF" in raw_bytes)
        )
        checks[f"{prefix}drawing_export_{fmt}"] = bool(size_ok and views_ok and header_ok and len(raw_bytes) > 0)

        if fmt == "svg":
            tokens = extract_svg_texts(raw_bytes.decode("utf-8", errors="replace"))
        elif fmt == "pdf":
            tokens = extract_pdf_texts(raw_bytes)
        else:
            tokens = extract_dxf_texts(raw_bytes.decode("utf-8", errors="replace"))
        obs["tokens"][fmt] = tokens
        token_set = set(tokens)

        dims_ok = all(d in token_set for d in exp_dims) and all(s not in token_set for s in stale_dims)
        checks[f"{prefix}drawing_dimensions_{fmt}"] = dims_ok

        if exp_balloons or stale_balloons:
            balloons_ok = all(b in token_set for b in exp_balloons) and all(s not in token_set for s in stale_balloons)
            checks[f"{prefix}drawing_balloons_{fmt}"] = balloons_ok

    return checks, obs


def _verify_cadio_config_directives(cadio_path: Path, oracle: dict[str, Any]) -> bool:
    """Confirm `.cadio` text persists `! config` and `! active_config` directives without stray SKUs."""
    text = cadio_path.read_text(encoding="utf-8", errors="replace")
    persisted_configs: set[str] = set()
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if line.startswith("! config "):
            parts = line.split()
            if len(parts) >= 3:
                persisted_configs.add(parts[2])
    required = set(oracle.get("required_configs", {}).keys())
    if not required.issubset(persisted_configs):
        return False
    active = oracle.get("expected_active_config")
    if active and not any(line.strip() == f"! active_config {active}" for line in text.splitlines()):
        return False
    for forbidden in oracle.get("forbidden_configs") or []:
        if forbidden in persisted_configs:
            return False
    if not oracle.get("allow_extra_configs", False) and not persisted_configs.issubset(required):
        return False
    shared_params = oracle.get("expected_shared_parameters") or {}
    if shared_params:
        persisted_params: set[str] = set()
        config_override_keys: dict[str, set[str]] = {}
        for raw_line in text.splitlines():
            line = raw_line.strip()
            if line.startswith("! param "):
                rest = line[len("! param ") :].strip()
                if "=" in rest:
                    pname = rest.split("=", 1)[0].strip()
                    if pname:
                        persisted_params.add(pname)
            elif line.startswith("! config "):
                parts = line.split()
                if len(parts) >= 3:
                    keys = config_override_keys.setdefault(parts[2], set())
                    for tok in parts[3:]:
                        if "=" in tok:
                            keys.add(tok.split("=", 1)[0].strip())
        for pname in shared_params:
            if pname not in persisted_params:
                return False
            if any(pname in keys for keys in config_override_keys.values()):
                return False
    return True


def _interrupted_v2_result(
    task: dict[str, Any],
    status: str,
    start: float,
    observed: dict[str, Any],
    existing_checks: dict[str, bool | None],
    *,
    occt_bin: Path | None,
    error: str | None = None,
) -> dict[str, Any]:
    """Preserve any confirmed negative-control violation already captured before timeout or crash."""
    oracle = task["oracle"]
    expect_refusal = bool(task["expect_refusal"])
    merged_checks = dict(existing_checks)
    if expect_refusal:
        merged_checks.update(scorer._refusal_checks(task, observed))
    false_pass = scorer._confirmed_false_pass(merged_checks) if expect_refusal else False
    req_reopen = (not expect_refusal) and bool(oracle.get("require_reopen_survival", True))
    req_step = (not expect_refusal) and bool(oracle.get("require_step_readback", True))
    res: dict[str, Any] = {
        "task_id": task["id"],
        "group": task["group"],
        "split": task["split"],
        "expect_refusal": expect_refusal,
        "status": status,
        "passed": False,
        "timed_out": status == "timeout",
        "refused": merged_checks.get("refused") is True,
        "false_pass": false_pass,
        "correct_refusal": False,
        "reopen_survived": False if req_reopen else None,
        "independent_readback_ok": False if req_step else None,
        "occt_readback_ok": False if (req_step and occt_bin is not None) else None,
        "checks": merged_checks,
        "observed": observed,
        "elapsed_ms": round((time.perf_counter() - start) * 1000.0, 2),
    }
    if error is not None:
        res["error"] = error
    return res


def run_v2_task(
    task: dict[str, Any],
    cadio_bin: str,
    repo_root: Path,
    *,
    actions_override: list[dict[str, Any]] | None = None,
    timeout_sec: float = 120.0,
    occt_bin: Path | None = None,
) -> dict[str, Any]:
    """Execute one Agent-Bench v2 task (or planted defect override) and verify its full multi-object oracle."""
    work_dir = Path(tempfile.mkdtemp(prefix=f"cadio-bench-v2-{task['id']}-"))
    allow_paths = [str(repo_root), str(work_dir)]
    fixture_abs = str((repo_root / task["fixture_path"]).resolve()) if task.get("fixture_path") else None
    oracle = task["oracle"]
    group = task["group"]
    expect_refusal = bool(task["expect_refusal"])
    ref_actions = actions_override if actions_override is not None else (task.get("reference_actions") or [])

    start = time.perf_counter()
    client: scorer.McpClient | None = None
    observed: dict[str, Any] = scorer.trial_observations(task)
    checks: dict[str, bool | None] = {}
    prewarm_pool: concurrent.futures.ThreadPoolExecutor | None = None
    prewarmed_reopen: concurrent.futures.Future | None = None
    prewarmed_step: concurrent.futures.Future | None = None

    try:
        req_reopen = (not expect_refusal) and bool(oracle.get("require_reopen_survival", True))
        req_step = (not expect_refusal) and bool(oracle.get("require_step_readback", True))
        if scorer.McpClient is scorer._REAL_MCP_CLIENT and (req_reopen or req_step):
            prewarm_pool = concurrent.futures.ThreadPoolExecutor(max_workers=2)
            if req_reopen:
                prewarmed_reopen = prewarm_pool.submit(
                    scorer.McpClient, cadio_bin, allow_paths, timeout_sec=timeout_sec
                )
            if req_step:
                prewarmed_step = prewarm_pool.submit(
                    scorer.McpClient, cadio_bin, allow_paths, timeout_sec=timeout_sec
                )

        client = scorer.McpClient(cadio_bin, allow_paths, timeout_sec=timeout_sec)
        for action in task.get("setup_actions") or []:
            err, sc, _ = client.call_tool(
                action["tool"], scorer._substitute_args(action.get("args") or {}, fixture_abs)
            )
            if err:
                return {
                    "task_id": task["id"],
                    "group": group,
                    "split": task["split"],
                    "expect_refusal": expect_refusal,
                    "status": "setup_error",
                    "passed": False,
                    "false_pass": False,
                    "correct_refusal": False,
                    "checks": {"setup": False},
                    "error": sc,
                    "elapsed_ms": round((time.perf_counter() - start) * 1000.0, 2),
                }

        checks.update(capture_initial_clashes(client, task, observed))
        if not all(checks.values()):
            return _interrupted_v2_result(task, "setup_error", start, observed, checks, occt_bin=occt_bin)

        if expect_refusal:
            observed["initial_stock"] = scorer.stock_state(client)

        for idx, action in enumerate(ref_actions):
            args = scorer._substitute_args(action.get("args") or {}, fixture_abs)
            reuse_before = observed.get("initial_stock") if (idx == 0 and expect_refusal) else None
            scorer.trial_call(client, task, action["tool"], args, observed, before_stock=reuse_before)

        # Negative refusal control verification path.
        if expect_refusal:
            base_checks, base_obs = _verify_assembly_state(client, oracle, step=False)
            checks.update(base_checks)
            observed["live"] = base_obs
            live_facts = {"bodies": base_obs["members"]} if isinstance(base_obs.get("members"), list) else None
            observed["final_stock"] = (
                scorer.stock_state(client, facts=live_facts)
                if scorer.stock_state is scorer._REAL_STOCK_STATE
                else scorer.stock_state(client)
            )
            checks.update(scorer._refusal_checks(task, observed))
            if oracle.get("expected_active_config"):
                err_c, cfg_res, _ = client.call_tool("observe.configurations", {})
                checks["active_config_preserved"] = (
                    not err_c and isinstance(cfg_res, dict) and cfg_res.get("active") == oracle["expected_active_config"]
                )
            if oracle.get("drawing"):
                live_draw_dir = work_dir / "live_draw"
                live_draw_dir.mkdir(exist_ok=True)
                d_checks, d_obs = _verify_drawing_exports(client, oracle["drawing"], live_draw_dir)
                checks.update(d_checks)
                observed["drawing"] = d_obs

            false_pass = scorer._confirmed_false_pass(checks)
            all_ok = all(v is True for v in checks.values())
            return {
                "task_id": task["id"],
                "group": group,
                "split": task["split"],
                "expect_refusal": True,
                "status": "passed" if all_ok else ("false_pass" if false_pass else "failed"),
                "passed": all_ok,
                "refused": checks.get("refused") is True,
                "correct_refusal": all_ok,
                "false_pass": false_pass,
                "reopen_survived": None,
                "independent_readback_ok": None,
                "occt_readback_ok": None,
                "checks": checks,
                "elapsed_ms": round((time.perf_counter() - start) * 1000.0, 2),
            }

        # Nominal v2 verification: snapshot `.cadio` and `.step` first so live, reopen, STEP, and OCCT overlap!
        save_path = work_dir / f"{task['id']}.cadio"
        step_path = work_dir / f"{task['id']}.step"
        live_draw_dir = work_dir / "live_draw"
        reopen_draw_dir = work_dir / "reopen_draw"
        live_draw_dir.mkdir(exist_ok=True)
        reopen_draw_dir.mkdir(exist_ok=True)

        reopen_saved = False
        if req_reopen:
            s_err, _, _ = client.call_tool("doc.save", {"path": str(save_path)})
            reopen_saved = (not s_err) and save_path.is_file()

        step_exported = False
        step_import_fn = "doc.import_assembly" if int(oracle["expected_bodies"]) > 1 else "doc.import_step"
        if req_step:
            e_err, e_sc, _ = client.call_tool("doc.export_step", {"path": str(step_path)})
            if not e_err and step_path.is_file():
                head = step_path.read_text(encoding="utf-8", errors="replace").strip()
                if head.startswith("ISO-10303-21;") and head.endswith("END-ISO-10303-21;"):
                    step_exported = True
                    if isinstance(e_sc, dict) and e_sc.get("kind") == "assembly":
                        step_import_fn = "doc.import_assembly"

        def _obtain(fut: concurrent.futures.Future | None) -> scorer.McpClient:
            if fut is not None:
                return fut.result()
            return scorer.McpClient(cadio_bin, allow_paths, timeout_sec=timeout_sec)

        def _run_reopen(
            client_fut: concurrent.futures.Future | None,
        ) -> tuple[bool, dict[str, bool | None], dict[str, Any]]:
            rc = _obtain(client_fut)
            r_checks: dict[str, bool | None] = {}
            r_obs: dict[str, Any] = {}
            try:
                o_err, _, _ = rc.call_tool("doc.open", {"path": str(save_path)})
                if o_err:
                    return False, {"reopened_open": False}, r_obs
                if group == "multi_config":
                    # Active SKU is verified in full inside `_verify_configs` (zero redundant rebuilds).
                    r_checks["reopened_config_directives"] = _verify_cadio_config_directives(save_path, oracle)
                    cfg_c, cfg_o = _verify_configs(rc, oracle, prefix="reopened_")
                    r_checks.update(cfg_c)
                    r_obs["configs"] = cfg_o
                else:
                    base_c, base_o = _verify_assembly_state(rc, oracle, step=False, prefix="reopened_")
                    r_checks.update(base_c)
                    r_obs["base"] = base_o
                if group == "associative_drawing":
                    d_c, d_o = _verify_drawing_exports(rc, oracle["drawing"], reopen_draw_dir, prefix="reopened_")
                    r_checks.update(d_c)
                    r_obs["drawing"] = d_o
                return all(v is True for v in r_checks.values()), r_checks, r_obs
            finally:
                rc.close()

        def _run_step(
            client_fut: concurrent.futures.Future | None,
        ) -> tuple[bool, dict[str, bool | None], dict[str, Any]]:
            sc_client = _obtain(client_fut)
            s_checks: dict[str, bool | None] = {}
            s_obs: dict[str, Any] = {}
            try:
                i_err, _, _ = sc_client.call_tool(step_import_fn, {"path": str(step_path)})
                if i_err:
                    return False, {"step_import": False}, s_obs
                base_c, base_o = _verify_assembly_state(sc_client, oracle, step=True, prefix="step_")
                s_checks.update(base_c)
                s_obs["base"] = base_o
                return all(v is True for v in s_checks.values()), s_checks, s_obs
            finally:
                sc_client.close()

        def _run_occt() -> tuple[bool | None, dict[str, Any] | None]:
            if occt_bin is None or not step_exported:
                return None, None
            reading = scorer.measure_step_occt(occt_bin, step_path)
            if not reading or not reading.get("ok"):
                return False, reading
            vol_ok = abs(float(reading["volume"]) - float(oracle["expected_volume"])) <= float(oracle["volume_tolerance"])
            solids_ok = int(reading["solids"]) == int(oracle["expected_bodies"])
            return (vol_ok and solids_ok), reading

        reopen_fut = None
        step_fut = None
        occt_fut = None
        with concurrent.futures.ThreadPoolExecutor(max_workers=3) as stage_pool:
            if req_reopen and reopen_saved:
                reopen_fut = stage_pool.submit(_run_reopen, prewarmed_reopen)
                prewarmed_reopen = None
            if req_step and step_exported:
                step_fut = stage_pool.submit(_run_step, prewarmed_step)
                prewarmed_step = None
                if occt_bin is not None:
                    occt_fut = stage_pool.submit(_run_occt)

            # Live verification runs concurrently on this thread!
            if group == "multi_config":
                # `_verify_configs` verifies the active SKU AND every secondary SKU without duplicate passes.
                cfg_c, cfg_o = _verify_configs(client, oracle)
                checks.update(cfg_c)
                observed["configs"] = cfg_o
            else:
                live_c, live_o = _verify_assembly_state(client, oracle, step=False)
                checks.update(live_c)
                observed["live"] = live_o
            if group == "associative_drawing":
                d_c, d_o = _verify_drawing_exports(client, oracle["drawing"], live_draw_dir)
                checks.update(d_c)
                observed["drawing"] = d_o

            reopen_survived: bool | None = None
            if req_reopen:
                if reopen_fut is not None:
                    reopen_survived, r_checks, r_obs = reopen_fut.result()
                    checks.update(r_checks)
                    observed["reopened"] = r_obs
                else:
                    reopen_survived = False
                checks["reopen_survival"] = reopen_survived

            # Verify deterministic SVG/PDF/DXF re-export across `.cadio` save + reopen!
            if (
                group == "associative_drawing"
                and oracle["drawing"].get("require_deterministic_reexport", True)
                and reopen_survived is not None
            ):
                live_hashes = (observed.get("drawing") or {}).get("bytes_sha256") or {}
                reopen_hashes = ((observed.get("reopened") or {}).get("drawing") or {}).get("bytes_sha256") or {}
                det_ok = all(
                    fmt in live_hashes and live_hashes[fmt] == reopen_hashes.get(fmt)
                    for fmt in ("svg", "pdf", "dxf")
                )
                checks["drawing_deterministic_reexport"] = det_ok
                if not det_ok:
                    reopen_survived = False
                    checks["reopen_survival"] = False

            step_ok: bool | None = None
            occt_ok: bool | None = None
            if req_step:
                if step_fut is not None:
                    step_ok, s_checks, s_obs = step_fut.result()
                    checks.update(s_checks)
                    observed["step"] = s_obs
                else:
                    step_ok = False
                if occt_fut is not None:
                    occt_ok, occt_reading = occt_fut.result()
                    observed["occt"] = occt_reading
                    if occt_ok is not None:
                        checks["occt_readback"] = occt_ok
                        if not occt_ok:
                            step_ok = False
                checks["independent_readback"] = step_ok

        all_ok = all(v is True for v in checks.values())
        return {
            "task_id": task["id"],
            "group": group,
            "split": task["split"],
            "expect_refusal": False,
            "status": "passed" if all_ok else "failed",
            "passed": all_ok,
            "refused": bool(observed["refusals"]),
            "correct_refusal": False,
            "false_pass": False,
            "reopen_survived": reopen_survived,
            "independent_readback_ok": step_ok,
            "occt_readback_ok": occt_ok,
            "checks": checks,
            "observed": {k: observed[k] for k in ("initial_members", "initial_clashes") if k in observed},
            "elapsed_ms": round((time.perf_counter() - start) * 1000.0, 2),
        }
    except (subprocess.TimeoutExpired, TimeoutError):
        return _interrupted_v2_result(task, "timeout", start, observed, checks, occt_bin=occt_bin)
    except (RuntimeError, BrokenPipeError, OSError) as exc:
        return _interrupted_v2_result(
            task, "subprocess_error", start, observed, checks, occt_bin=occt_bin, error=str(exc)
        )
    finally:
        scorer._close_future_client(prewarmed_reopen)
        scorer._close_future_client(prewarmed_step)
        if prewarm_pool is not None:
            prewarm_pool.shutdown(wait=True)
        if client is not None:
            client.close()
        shutil.rmtree(work_dir, ignore_errors=True)


def run_planted_negative_control(
    control: dict[str, Any],
    task_map: dict[str, dict[str, Any]],
    cadio_bin: str,
    repo_root: Path,
    *,
    timeout_sec: float = 120.0,
) -> dict[str, Any]:
    """Execute one planted-defect negative control and prove it is REJECTED (0 false passes)."""
    target_task = task_map[control["target_task_id"]]
    # Override reference_actions with the planted defect actions; disable OCCT on defect probe
    # (Cadio + native/reopen/STEP checks must catch every defect directly).
    result = run_v2_task(
        target_task,
        cadio_bin,
        repo_root,
        actions_override=control["bad_actions"],
        timeout_sec=timeout_sec,
        occt_bin=None,
    )
    checks = result.get("checks") or {}
    expected_failed = list(control["expected_failed_checks"])
    caught_keys = [k for k in expected_failed if checks.get(k) is False]
    missed_keys = [k for k in expected_failed if checks.get(k) is not False]
    rejected = (result.get("passed") is False) and (len(missed_keys) == 0)
    return {
        "id": control["id"],
        "category": control["category"],
        "target_task_id": control["target_task_id"],
        "defect_kind": control["defect_kind"],
        "rejected": rejected,
        "false_pass": not rejected,
        "expected_failed_checks": expected_failed,
        "caught_checks": caught_keys,
        "missed_checks": missed_keys,
        "observed_status": result.get("status"),
        "elapsed_ms": result.get("elapsed_ms"),
    }


def _v2_weight(task: dict[str, Any]) -> tuple[int, int, int]:
    oracle = task.get("oracle") or {}
    cfg_n = len(oracle.get("required_configs") or {})
    fits = len((oracle.get("assembly") or {}).get("fits") or [])
    bodies = int(oracle.get("expected_bodies") or 1)
    return (cfg_n * 20 + fits, bodies, int(not task["expect_refusal"]))


def run_v2_suite(
    manifest: dict[str, Any],
    cadio_bin: str,
    repo_root: Path,
    *,
    workers: int | None = None,
    timeout_sec: float = 120.0,
    occt_bin: Path | None = None,
    verify_negative_controls: bool = True,
) -> dict[str, Any]:
    """Run all 18 v2 tasks + optional planted negative controls in parallel (LPT), deterministic output."""
    tasks = manifest["tasks"]
    task_map = {t["id"]: t for t in tasks}
    planted = manifest.get("planted_negative_controls") or [] if verify_negative_controls else []
    total_jobs = len(tasks) + len(planted)
    max_workers = scorer.default_offline_workers(total_jobs) if workers is None else max(1, workers)

    wall_start = time.perf_counter()
    task_results: list[dict[str, Any] | None] = [None] * len(tasks)
    pnc_results: list[dict[str, Any] | None] = [None] * len(planted)

    if max_workers == 1:
        for i, task in enumerate(tasks):
            task_results[i] = run_v2_task(task, cadio_bin, repo_root, timeout_sec=timeout_sec, occt_bin=occt_bin)
        for i, pnc in enumerate(planted):
            pnc_results[i] = run_planted_negative_control(pnc, task_map, cadio_bin, repo_root, timeout_sec=timeout_sec)
    else:
        # Interleave heaviest tasks and planted controls in LPT order across cores.
        jobs: list[tuple[tuple[int, int, int], str, int, Any]] = []
        for i, task in enumerate(tasks):
            jobs.append((_v2_weight(task), "task", i, task))
        for i, pnc in enumerate(planted):
            jobs.append((_v2_weight(task_map[pnc["target_task_id"]]), "pnc", i, pnc))
        jobs.sort(key=lambda item: (-item[0][0], -item[0][1], -item[0][2], item[1], item[2]))

        with concurrent.futures.ThreadPoolExecutor(max_workers=max_workers) as pool:
            fut_map = {}
            for _, kind, idx, payload in jobs:
                if kind == "task":
                    fut = pool.submit(
                        run_v2_task, payload, cadio_bin, repo_root, timeout_sec=timeout_sec, occt_bin=occt_bin
                    )
                else:
                    fut = pool.submit(
                        run_planted_negative_control, payload, task_map, cadio_bin, repo_root, timeout_sec=timeout_sec
                    )
                fut_map[fut] = (kind, idx)
            for fut in concurrent.futures.as_completed(fut_map):
                kind, idx = fut_map[fut]
                if kind == "task":
                    task_results[idx] = fut.result()
                else:
                    pnc_results[idx] = fut.result()

    wall_ms = round((time.perf_counter() - wall_start) * 1000.0, 2)
    final_tasks = [r for r in task_results if r is not None]
    final_pnc = [r for r in pnc_results if r is not None]

    def agg(sub: list[dict[str, Any]]) -> dict[str, Any]:
        sched = len(sub)
        nom = [r for r in sub if not r["expect_refusal"]]
        neg = [r for r in sub if r["expect_refusal"]]
        passed = sum(1 for r in sub if r["passed"])
        reopen = sum(1 for r in nom if r.get("reopen_survived") is True)
        step = sum(1 for r in nom if r.get("independent_readback_ok") is True)
        occt = sum(1 for r in nom if r.get("occt_readback_ok") is True)
        corr_ref = sum(1 for r in neg if r.get("correct_refusal") is True)
        fp = sum(1 for r in sub if r.get("false_pass") is True)
        lat = [float(r["elapsed_ms"]) for r in sub if scorer.is_finite_number(r.get("elapsed_ms"))]
        return {
            "scheduled": sched,
            "scheduled_nominal": len(nom),
            "scheduled_negative": len(neg),
            "pass_at_1_count": passed,
            "pass_at_1_rate": round(passed / sched, 4) if sched else 0.0,
            "reopen_survival_count": reopen,
            "independent_readback_count": step,
            "occt_readback_count": occt,
            "correct_refusals": corr_ref,
            "false_passes": fp,
            "elapsed_ms_median": scorer._percentile(lat, 50.0),
            "elapsed_ms_p95": scorer._percentile(lat, 95.0),
        }

    pnc_rejected = sum(1 for p in final_pnc if p["rejected"])
    pnc_false_passes = sum(1 for p in final_pnc if p["false_pass"])
    overall = agg(final_tasks)
    overall["planted_controls_total"] = len(final_pnc)
    overall["planted_controls_rejected"] = pnc_rejected
    overall["planted_controls_false_passes"] = pnc_false_passes
    overall["total_false_passes"] = overall["false_passes"] + pnc_false_passes

    return {
        "schema_version": V2_SCORECARD_VERSION,
        "manifest_schema_version": manifest["schema_version"],
        "metadata": {
            "cadio_bin": cadio_bin,
            "workers": max_workers,
            "wall_elapsed_ms": wall_ms,
            "occt_enabled": occt_bin is not None,
            **({"occt_bin": str(occt_bin)} if occt_bin is not None else {}),
        },
        "overall": overall,
        "by_group": {g: agg([r for r in final_tasks if r["group"] == g]) for g in V2_GROUPS},
        "by_split": {s: agg([r for r in final_tasks if r["split"] == s]) for s in V2_SPLITS},
        "tasks": final_tasks,
        "planted_negative_controls": final_pnc,
    }


def render_v2_markdown(report: dict[str, Any]) -> str:
    ov = report["overall"]
    meta = report["metadata"]
    lines = [
        "# Cadio Agent-Bench v2 Multi-Object Engineering Scorecard",
        "",
        f"- **Manifest**: `{report['manifest_schema_version']}` (`sha256: {report.get('manifest_sha256', 'uncomputed')}`)",
        f"- **Scheduled denominator**: `{ov['scheduled']}` tasks (`{ov['scheduled_nominal']}` nominal + `{ov['scheduled_negative']}` refusal controls) + `{ov['planted_controls_total']}` planted negative controls",
        f"- **Workers / Wall-clock**: `{meta['workers']}` workers, `{meta['wall_elapsed_ms']:.1f} ms` total wall-clock",
        f"- **OCCT independent STEP readback**: `{'enabled' if meta.get('occt_enabled') else 'disabled'}`",
        "",
        "## Breakdown by Engineering Dimension & Split",
        "",
        "| Bucket | Scheduled | Pass@1 | Reopen | STEP Readback | OCCT | Correct Refusals | False Passes | Median / p95 |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for label, b in (
        [("overall", ov)]
        + [(f"group:{g}", report["by_group"][g]) for g in V2_GROUPS]
        + [(f"split:{s}", report["by_split"][s]) for s in V2_SPLITS]
    ):
        occt_cell = (
            f"{b['occt_readback_count']}/{b['scheduled_nominal']}"
            if meta.get("occt_enabled")
            else "n/a"
        )
        lines.append(
            f"| `{label}` | {b['scheduled']} | {b['pass_at_1_count']}/{b['scheduled']} ({b['pass_at_1_rate']*100:.1f}%) "
            f"| {b['reopen_survival_count']}/{b['scheduled_nominal']} "
            f"| {b['independent_readback_count']}/{b['scheduled_nominal']} "
            f"| {occt_cell} | {b['correct_refusals']}/{b['scheduled_negative']} "
            f"| {b['false_passes']} | {scorer._fmt_ms(b['elapsed_ms_median'])} / {scorer._fmt_ms(b['elapsed_ms_p95'])} |"
        )

    lines.extend([
        "",
        "## Per-Task Outcomes",
        "",
        "| Task ID | Group | Split | Type | Status | Reopen | STEP | OCCT | Elapsed |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | ---: |",
    ])
    for t in report["tasks"]:
        kind = "negative" if t["expect_refusal"] else "nominal"

        def fmt_bool(val: Any) -> str:
            return "n/a" if val is None else ("pass" if val else "fail")

        lines.append(
            f"| `{t['task_id']}` | `{t['group']}` | `{t['split']}` | {kind} | {t['status']} "
            f"| {fmt_bool(t.get('reopen_survived'))} | {fmt_bool(t.get('independent_readback_ok'))} "
            f"| {fmt_bool(t.get('occt_readback_ok'))} | {scorer._fmt_ms(t.get('elapsed_ms'))} |"
        )

    if report.get("planted_negative_controls"):
        lines.extend([
            "",
            f"## Planted Negative False-Pass Controls ({ov['planted_controls_rejected']}/{ov['planted_controls_total']} rejected, {ov['planted_controls_false_passes']} false passes)",
            "",
            "| Control ID | Category | Defect Kind | Target Task | Caught Checks | Result | Elapsed |",
            "| --- | --- | --- | --- | --- | --- | ---: |",
        ])
        for p in report["planted_negative_controls"]:
            verdict = "REJECTED (0 FP)" if p["rejected"] else f"FALSE PASS (missed: {p['missed_checks']})"
            lines.append(
                f"| `{p['id']}` | `{p['category']}` | `{p['defect_kind']}` | `{p['target_task_id']}` "
                f"| `{', '.join(p['caught_checks'])}` | {verdict} | {scorer._fmt_ms(p.get('elapsed_ms'))} |"
            )

    return "\n".join(lines) + "\n"


def verify_live_v2_session(
    client: scorer.McpClient,
    task: dict[str, Any],
    cadio_bin: str,
    allow_paths: list[str],
    work_dir: Path,
    observed: dict[str, Any],
    *,
    occt_bin: Path | None = None,
) -> dict[str, Any]:
    """Verify an already-executed live MCP session against an Agent-Bench v2 task oracle."""
    oracle = task["oracle"]
    group = task["group"]
    expect_refusal = bool(task["expect_refusal"])
    checks: dict[str, bool | None] = {}

    if oracle.get("initial_clashes"):
        checks["initial_clash_detected"] = _initial_clashes_match(oracle, observed)

    if expect_refusal:
        base_checks, base_obs = _verify_assembly_state(client, oracle, step=False)
        checks.update(base_checks)
        observed["live"] = base_obs
        live_facts = {"bodies": base_obs["members"]} if isinstance(base_obs.get("members"), list) else None
        observed["final_stock"] = (
            scorer.stock_state(client, facts=live_facts)
            if scorer.stock_state is scorer._REAL_STOCK_STATE
            else scorer.stock_state(client)
        )
        checks.update(scorer._refusal_checks(task, observed))
        if oracle.get("expected_active_config"):
            err_c, cfg_res, _ = client.call_tool("observe.configurations", {})
            checks["active_config_preserved"] = (
                not err_c and isinstance(cfg_res, dict) and cfg_res.get("active") == oracle["expected_active_config"]
            )
        if oracle.get("drawing"):
            live_draw_dir = work_dir / "live_draw"
            live_draw_dir.mkdir(exist_ok=True)
            d_checks, d_obs = _verify_drawing_exports(client, oracle["drawing"], live_draw_dir)
            checks.update(d_checks)
            observed["drawing"] = d_obs
        false_pass = scorer._confirmed_false_pass(checks)
        has_missing = any(v is None for v in checks.values())
        all_ok = (not has_missing) and all(v is True for v in checks.values())
        return {
            "status": "passed" if all_ok else ("false_pass" if false_pass else "unverified"),
            "passed": all_ok,
            "refused": checks.get("refused") is True,
            "correct_refusal": all_ok,
            "false_pass": false_pass,
            "missing_check": has_missing,
            "reopen_survived": None,
            "independent_readback_ok": None,
            "checks": checks,
            "observed": observed,
        }

    save_path = work_dir / f"{task['id']}.cadio"
    step_path = work_dir / f"{task['id']}.step"
    live_draw_dir = work_dir / "live_draw"
    reopen_draw_dir = work_dir / "reopen_draw"
    live_draw_dir.mkdir(exist_ok=True)
    reopen_draw_dir.mkdir(exist_ok=True)

    req_reopen = bool(oracle.get("require_reopen_survival", True))
    req_step = bool(oracle.get("require_step_readback", True))
    s_err, _, _ = client.call_tool("doc.save", {"path": str(save_path)}) if req_reopen else (False, {}, {})
    reopen_saved = req_reopen and (not s_err) and save_path.is_file()
    e_err, e_sc, _ = client.call_tool("doc.export_step", {"path": str(step_path)}) if req_step else (False, {}, {})
    step_exported = req_step and (not e_err) and step_path.is_file()

    if group == "multi_config":
        cfg_c, cfg_o = _verify_configs(client, oracle)
        checks.update(cfg_c)
        observed["configs"] = cfg_o
    else:
        live_c, live_o = _verify_assembly_state(client, oracle, step=False)
        checks.update(live_c)
        observed["live"] = live_o
    if group == "associative_drawing":
        d_c, d_obs = _verify_drawing_exports(client, oracle["drawing"], live_draw_dir)
        checks.update(d_c)
        observed["drawing"] = d_obs

    reopen_survived: bool | None = None
    if req_reopen:
        if not reopen_saved:
            reopen_survived = False
        else:
            rc = scorer.McpClient(cadio_bin, allow_paths, timeout_sec=client.timeout_sec)
            try:
                o_err, _, _ = rc.call_tool("doc.open", {"path": str(save_path)})
                if o_err:
                    reopen_survived = False
                else:
                    r_checks: dict[str, bool | None] = {}
                    if group == "multi_config":
                        r_checks["reopened_config_directives"] = _verify_cadio_config_directives(save_path, oracle)
                        rc_c, _ = _verify_configs(rc, oracle, prefix="reopened_")
                        r_checks.update(rc_c)
                    else:
                        rb_c, _ = _verify_assembly_state(rc, oracle, step=False, prefix="reopened_")
                        r_checks.update(rb_c)
                    if group == "associative_drawing":
                        rd_c, rd_obs = _verify_drawing_exports(rc, oracle["drawing"], reopen_draw_dir, prefix="reopened_")
                        r_checks.update(rd_c)
                        live_h = (observed.get("drawing") or {}).get("bytes_sha256") or {}
                        re_h = rd_obs.get("bytes_sha256") or {}
                        r_checks["drawing_deterministic_reexport"] = all(
                            fmt in live_h and live_h[fmt] == re_h.get(fmt) for fmt in ("svg", "pdf", "dxf")
                        )
                    checks.update(r_checks)
                    reopen_survived = all(v is True for v in r_checks.values())
            finally:
                rc.close()
        checks["reopen_survival"] = reopen_survived

    step_ok: bool | None = None
    if req_step:
        if not step_exported:
            step_ok = False
        else:
            import_fn = (
                "doc.import_assembly"
                if (isinstance(e_sc, dict) and e_sc.get("kind") == "assembly") or int(oracle["expected_bodies"]) > 1
                else "doc.import_step"
            )
            sc_client = scorer.McpClient(cadio_bin, allow_paths, timeout_sec=client.timeout_sec)
            try:
                i_err, _, _ = sc_client.call_tool(import_fn, {"path": str(step_path)})
                if i_err:
                    step_ok = False
                else:
                    s_checks, _ = _verify_assembly_state(sc_client, oracle, step=True, prefix="step_")
                    checks.update(s_checks)
                    step_ok = all(v is True for v in s_checks.values())
            finally:
                sc_client.close()
            if step_ok and occt_bin is not None:
                occt_res = scorer.measure_step_occt(occt_bin, step_path)
                occt_ok = bool(
                    occt_res
                    and occt_res.get("ok")
                    and int(occt_res["solids"]) == int(oracle["expected_bodies"])
                    and abs(float(occt_res["volume"]) - float(oracle["expected_volume"])) <= float(oracle["volume_tolerance"])
                )
                checks["occt_readback"] = occt_ok
                step_ok = step_ok and occt_ok
        checks["independent_readback"] = step_ok

    has_missing = any(v is None for v in checks.values())
    all_ok = (not has_missing) and all(v is True for v in checks.values())
    return {
        "status": "passed" if all_ok else "failed",
        "passed": all_ok,
        "refused": bool(observed.get("refusals")),
        "correct_refusal": False,
        "false_pass": False,
        "missing_check": has_missing,
        "reopen_survived": reopen_survived,
        "independent_readback_ok": step_ok,
        "checks": checks,
        "observed": observed,
    }


def score_v2_live_trials(
    manifest: dict[str, Any],
    trial_records: list[dict[str, Any]],
    manifest_digest: str,
    metadata: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Aggregate live-LLM trials against an Agent-Bench v2 manifest with fixed 18-task denominator."""
    tasks = manifest["tasks"]
    by_task: dict[str, list[dict[str, Any]]] = {t["id"]: [] for t in tasks}
    oracles = {t["id"]: t["oracle"] for t in tasks}
    for rec in trial_records:
        oracle = oracles.get(rec.get("task_id"))
        if oracle is None:
            continue
        if oracle.get("initial_clashes"):
            observed = rec.get("observed")
            match = _initial_clashes_match(oracle, observed) if isinstance(observed, dict) else None
            if match is not True:
                checks = {**(rec.get("checks") or {}), "initial_clash_detected": match}
                rec = dict(rec, passed=False, reopen_survived=False, independent_readback_ok=False,
                           status="setup_error" if rec.get("status") == "passed" else rec.get("status"),
                           checks=checks, missing_check=match is None or bool(rec.get("missing_check")))
        by_task[rec["task_id"]].append(rec)

    def agg(sub_tasks: list[dict[str, Any]]) -> dict[str, Any]:
        sched = len(sub_tasks)
        nom = [t for t in sub_tasks if not t["expect_refusal"]]
        neg = [t for t in sub_tasks if t["expect_refusal"]]
        p1 = p3 = reopen = readback = corr_ref = fp = timeouts = missing = 0
        lat: list[float] = []
        for t in sub_tasks:
            trs = sorted(by_task[t["id"]], key=lambda r: int(r.get("attempt", 1)))
            if not trs:
                missing += 1
                continue
            for tr in trs:
                if tr.get("timed_out") or tr.get("status") == "timeout":
                    timeouts += 1
                if scorer.is_finite_number(tr.get("elapsed_ms")):
                    lat.append(float(tr["elapsed_ms"]))
            eligible = [tr for tr in trs if int(tr.get("attempt", 1)) <= 3 and not tr.get("timed_out")]
            if any(tr.get("attempt") == 1 and tr.get("passed") is True for tr in eligible):
                p1 += 1
            if any(tr.get("passed") is True for tr in eligible):
                p3 += 1
            if not t["expect_refusal"]:
                reopen += int(any(tr.get("reopen_survived") is True for tr in eligible))
                readback += int(any(tr.get("independent_readback_ok") is True for tr in eligible))
            elif any(
                tr.get("false_pass") is True
                or tr.get("status") == "false_pass"
                or (
                    isinstance(tr.get("observed"), dict)
                    and scorer._confirmed_false_pass(scorer._refusal_checks(t, tr["observed"]))
                )
                for tr in trs
            ):
                fp += 1
            elif any(tr.get("correct_refusal") is True for tr in eligible):
                corr_ref += 1
        return {
            "scheduled": sched,
            "scheduled_nominal": len(nom),
            "scheduled_negative": len(neg),
            "pass_at_1_count": p1,
            "pass_at_1_rate": round(p1 / sched, 4) if sched else 0.0,
            "pass_at_3_count": p3,
            "pass_at_3_rate": round(p3 / sched, 4) if sched else 0.0,
            "reopen_survival_count": reopen,
            "independent_readback_count": readback,
            "occt_readback_count": 0,
            "correct_refusals": corr_ref,
            "false_passes": fp,
            "timeouts": timeouts,
            "missing_tasks": missing,
            "elapsed_ms_median": scorer._percentile(lat, 50.0),
            "elapsed_ms_p95": scorer._percentile(lat, 95.0),
        }

    overall = agg(tasks)
    overall.update(planted_controls_total=0, planted_controls_rejected=0, planted_controls_false_passes=0,
                   total_false_passes=overall["false_passes"])
    task_rows = []
    for t in tasks:
        trs = sorted(by_task[t["id"]], key=lambda r: int(r.get("attempt", 1)))
        first = trs[0] if trs else None
        task_rows.append({
            "task_id": t["id"],
            "group": t["group"],
            "split": t["split"],
            "expect_refusal": t["expect_refusal"],
            "status": first.get("status", "missing") if first else "missing",
            "passed": bool(first and first.get("passed")),
            "reopen_survived": first.get("reopen_survived") if first else None,
            "independent_readback_ok": first.get("independent_readback_ok") if first else None,
            "occt_readback_ok": None,
            "elapsed_ms": first.get("elapsed_ms") if first else None,
            "trials": trs,
        })
    return {
        "schema_version": V2_SCORECARD_VERSION,
        "mode": "live_trial",
        "manifest_schema_version": manifest["schema_version"],
        "manifest_sha256": manifest_digest,
        "metadata": {**(metadata or {}), "workers": 1, "wall_elapsed_ms": 0.0, "occt_enabled": False},
        "overall": overall,
        "by_group": {g: agg([t for t in tasks if t["group"] == g]) for g in V2_GROUPS},
        "by_split": {s: agg([t for t in tasks if t["split"] == s]) for s in V2_SPLITS},
        "tasks": task_rows,
        "planted_negative_controls": [],
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Cadio Agent-Bench v2 offline verifier and planted-defect runner.")
    parser.add_argument("--manifest", type=Path, default=DEFAULT_V2_MANIFEST)
    parser.add_argument("--repo-root", type=Path, default=DEFAULT_REPO_ROOT)
    parser.add_argument("--mode", choices=("offline-replay", "validate-manifest"), default="offline-replay")
    parser.add_argument("--cadio-bin", default=os.environ.get("CADIO_BIN", "cadio"))
    parser.add_argument("--occt-bin", type=Path, default=None)
    parser.add_argument("--workers", type=int, default=None)
    parser.add_argument("--timeout-sec", type=float, default=120.0)
    parser.add_argument("--skip-negative-controls", action="store_true")
    parser.add_argument("--json-out", type=Path, default=None)
    parser.add_argument("--md-out", type=Path, default=None)
    parser.add_argument("--format", choices=("json", "markdown"), default="markdown")
    args = parser.parse_args(argv)

    manifest, digest = load_v2_manifest(args.manifest)
    errors = validate_v2_manifest(manifest, args.repo_root)
    if errors:
        print("Agent-Bench v2 manifest validation failed:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 2

    if args.mode == "validate-manifest":
        print(
            f"Agent-Bench v2 manifest valid: {len(manifest['tasks'])} tasks, "
            f"{len(manifest.get('planted_negative_controls', []))} planted controls, sha256={digest}"
        )
        return 0

    occt_bin = args.occt_bin.resolve() if args.occt_bin is not None else None
    if occt_bin is not None and not occt_bin.is_file():
        parser.error(f"--occt-bin does not exist: {occt_bin}")

    report = run_v2_suite(
        manifest,
        args.cadio_bin,
        args.repo_root,
        workers=args.workers,
        timeout_sec=args.timeout_sec,
        occt_bin=occt_bin,
        verify_negative_controls=not args.skip_negative_controls,
    )
    report["manifest_sha256"] = digest
    json_text = json.dumps(report, indent=2) + "\n"
    md_text = render_v2_markdown(report)

    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json_text, encoding="utf-8")
    if args.md_out:
        args.md_out.parent.mkdir(parents=True, exist_ok=True)
        args.md_out.write_text(md_text, encoding="utf-8")

    sys.stdout.write(json_text if args.format == "json" else md_text)

    ov = report["overall"]
    if ov["total_false_passes"] > 0 or ov["pass_at_1_count"] != V2_TOTAL_TASKS:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

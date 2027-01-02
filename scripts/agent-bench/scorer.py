#!/usr/bin/env python3
"""Deterministic offline verifier and scorecard generator for the 30-task Cadio Agent Benchmark.

Supports two modes:
  1. `offline-replay` (default, zero LLM API calls, zero network): replays each frozen task's
     deterministic reference session against `cadio mcp --headless --raw-tools`, verifies
     closed-form volume, bounding-box extents, bore diameter/center/axis placements from
     `observe.facts`, `observe.lint`, save/reopen survival, independent STEP readback, and
     negative-control refusals.
  2. `score-trials`: recounts a scorecard from the same frozen manifest, retaining
     the full 30-task denominator for each channel represented.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import itertools
import json
import math
import os
import selectors
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

SCORECARD_VERSION = "agent-bench-scorecard-v4"
REQUIRED_GROUPS = ("new_part", "existing_edit", "step_local_edit")
REQUIRED_CHANNELS = ("gui", "typed", "mixed")
REQUIRED_SPLITS = ("dev", "unseen")
TASKS_PER_GROUP = 10
TOTAL_TASKS = 30
DEFAULT_MANIFEST = Path(__file__).resolve().parent / "tasks.json"
DEFAULT_REPO_ROOT = Path(__file__).resolve().parents[2]


def is_finite_number(value: Any) -> bool:
    return type(value) in (int, float) and math.isfinite(value)


def _finite_xyz(value: Any) -> bool:
    return isinstance(value, list) and len(value) == 3 and all(map(is_finite_number, value))


def _unit_xyz(value: Any) -> bool:
    return _finite_xyz(value) and abs(math.hypot(*value) - 1) <= 1e-6


def _valid_cylinder(cylinder: Any) -> bool:
    return (isinstance(cylinder, dict) and is_finite_number(cylinder.get("diameter"))
            and cylinder["diameter"] > 0 and _finite_xyz(cylinder.get("center"))
            and _unit_xyz(cylinder.get("axis")))


def _valid_wall(wall: Any) -> bool:
    return (isinstance(wall, dict) and _finite_xyz(wall.get("centroid")) and _unit_xyz(wall.get("normal"))
            and ("area" not in wall or (is_finite_number(wall["area"]) and wall["area"] > 0)))


def file_sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_manifest(manifest_path: Path = DEFAULT_MANIFEST) -> tuple[dict[str, Any], str]:
    source = manifest_path.read_bytes()
    data = json.loads(source)
    if not isinstance(data, dict):
        raise ValueError("manifest root must be a JSON object")
    return data, hashlib.sha256(source).hexdigest()


def validate_manifest(manifest: dict[str, Any], repo_root: Path = DEFAULT_REPO_ROOT) -> list[str]:
    """Return a list of validation errors (empty list means valid)."""
    errors: list[str] = []
    if manifest.get("schema_version") != "agent-bench-v1":
        errors.append(f"unexpected schema_version: {manifest.get('schema_version')!r}")

    tasks = manifest.get("tasks")
    if not isinstance(tasks, list):
        return errors + ["manifest.tasks must be a list"]

    if len(tasks) != TOTAL_TASKS:
        errors.append(f"expected exactly {TOTAL_TASKS} tasks, found {len(tasks)}")

    seen_ids: set[str] = set()
    group_counts: dict[str, int] = {g: 0 for g in REQUIRED_GROUPS}
    unseen_counts: dict[str, int] = {g: 0 for g in REQUIRED_GROUPS}
    negative_counts: dict[str, int] = {g: 0 for g in REQUIRED_GROUPS}

    for idx, task in enumerate(tasks):
        if not isinstance(task, dict):
            errors.append(f"task[{idx}] is not an object")
            continue
        tid = task.get("id")
        if not isinstance(tid, str) or not tid:
            errors.append(f"task[{idx}] missing non-empty id")
        elif tid in seen_ids:
            errors.append(f"duplicate task id: {tid}")
        else:
            seen_ids.add(tid)

        group = task.get("group")
        if group not in REQUIRED_GROUPS:
            errors.append(f"{tid}: invalid group {group!r}")
        else:
            group_counts[group] += 1

        split = task.get("split")
        if split not in REQUIRED_SPLITS:
            errors.append(f"{tid}: invalid split {split!r}")
        elif split == "unseen" and group in unseen_counts:
            unseen_counts[group] += 1

        expect_refusal = task.get("expect_refusal")
        if type(expect_refusal) is not bool:
            errors.append(f"{tid}: expect_refusal must be boolean")
        elif expect_refusal and group in negative_counts:
            negative_counts[group] += 1

        fixture = task.get("fixture_path")
        if group in ("existing_edit", "step_local_edit"):
            if not isinstance(fixture, str) or not fixture:
                errors.append(f"{tid}: group {group} requires fixture_path")
            elif not (repo_root / fixture).is_file():
                errors.append(f"{tid}: fixture_path does not exist: {fixture}")
        elif fixture is not None:
            if not isinstance(fixture, str) or not (repo_root / fixture).is_file():
                errors.append(f"{tid}: invalid fixture_path: {fixture!r}")

        if not isinstance(task.get("prompt"), str) or not task["prompt"].strip():
            errors.append(f"{tid}: missing prompt")

        oracle = task.get("oracle")
        if not isinstance(oracle, dict):
            errors.append(f"{tid}: missing oracle object")
        else:
            layout = oracle.get("assembly")
            valid_layout = _valid_assembly(layout, oracle.get("expected_bodies"))
            if group == "existing_edit" and not expect_refusal:
                if (not valid_layout or not _valid_edit(oracle.get("parameter_edit"), layout)
                        or oracle.get("require_reopen_survival") is not True):
                    errors.append(f"{tid}: require a reversible parameter edit and reopen")
            elif "parameter_edit" in oracle:
                errors.append(f"{tid}: parameter edits require a nominal native edit")
            if type(oracle.get("require_lint_clean")) is not bool or (expect_refusal and not oracle["require_lint_clean"]):
                errors.append(f"{tid}: declare the lint requirement and require clean stock for refusals")
            if not valid_layout:
                errors.append(f"{tid}: invalid assembly placements or fit requirements")
            for key in ("expected_bores", "expected_bosses", "expected_walls"):
                if key not in oracle:
                    continue
                targets = oracle[key]
                valid = _valid_wall if key == "expected_walls" else _valid_cylinder
                if not isinstance(targets, list) or not targets or not all(map(valid, targets)):
                    errors.append(f"{tid}: {key} requires valid feature measurements")
                elif key in ("expected_bores", "expected_bosses") and any(
                    not is_finite_number(t.get("height")) or t["height"] <= 0
                    for t in targets if key == "expected_bores" or "height" in t
                ):
                    errors.append(f"{tid}: {key} requires positive wall heights")
                elif oracle.get("expected_bodies") == 1:
                    if any("role" in t for t in targets):
                        errors.append(f"{tid}: {key} needs a single body or named assembly members")
                elif not valid_layout or any(
                    not isinstance(t.get("role"), str) or t["role"] not in layout["bounds"] for t in targets
                ):
                    errors.append(f"{tid}: {key} must identify a placed assembly role")
            if expect_refusal:
                kinds = oracle.get("expected_refusal_kinds")
                if not isinstance(kinds, list) or not kinds:
                    errors.append(f"{tid}: negative control requires expected_refusal_kinds")
            volume = "preserve_volume" if expect_refusal else "expected_volume"
            if not is_finite_number(oracle.get(volume)):
                errors.append(f"{tid}: requires finite {volume}")
            if not is_finite_number(oracle.get("volume_tolerance")) or oracle["volume_tolerance"] < 0:
                errors.append(f"{tid}: requires finite nonnegative volume_tolerance")
            if type(oracle.get("expected_bodies")) is not int or oracle["expected_bodies"] < 1:
                errors.append(f"{tid}: requires a positive integer expected_bodies")
            extents = oracle.get("expected_extents")
            if not _finite_xyz(extents) or min(extents) <= 0:
                errors.append(f"{tid}: requires 3 positive finite expected_extents")

    for g in REQUIRED_GROUPS:
        if group_counts[g] != TASKS_PER_GROUP:
            errors.append(f"group {g}: expected {TASKS_PER_GROUP} tasks, found {group_counts[g]}")
        if unseen_counts[g] < 1:
            errors.append(f"group {g}: must reserve at least 1 unseen variant")
        if negative_counts[g] < 1:
            errors.append(f"group {g}: must include at least 1 negative/infeasible control")

    return errors


class McpClient:
    """Line-delimited JSON-RPC 2.0 client for `cadio mcp --headless --raw-tools` with hard read timeouts."""

    def __init__(
        self,
        cadio_bin: str,
        allow_paths: list[str],
        data_home: str | None = None,
        timeout_sec: float = 120.0,
        cmd_override: list[str] | None = None,
    ) -> None:
        self.timeout_sec = timeout_sec
        self._id = 0
        self._buf = bytearray()
        self._owns_data_home = data_home is None
        self.data_home = data_home or tempfile.mkdtemp(prefix="cadio-bench-data-")
        env = os.environ.copy()
        env["CADIO_DATA_HOME"] = self.data_home
        if cmd_override is not None:
            cmd = list(cmd_override)
        else:
            cmd = [cadio_bin, "mcp", "--headless", "--raw-tools"]
            for path in allow_paths:
                cmd.extend(["--allow", path])
        self._cmd = cmd
        self.proc = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
        )
        assert self.proc.stdout is not None
        self._stdout_fd = self.proc.stdout.fileno()
        self._selector = selectors.DefaultSelector()
        self._selector.register(self._stdout_fd, selectors.EVENT_READ)
        try:
            self.call_raw("initialize", {})
        except Exception:
            self.close()
            raise

    def _kill_and_reap(self) -> None:
        try:
            if self.proc.poll() is None:
                self.proc.kill()
            self.proc.wait(timeout=5)
        except Exception:
            pass

    def _readline_with_timeout(self) -> str:
        deadline = time.monotonic() + self.timeout_sec
        while True:
            nl = self._buf.find(b"\n")
            if nl != -1:
                raw_line = bytes(self._buf[: nl + 1])
                del self._buf[: nl + 1]
                return raw_line.decode("utf-8")
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                self._kill_and_reap()
                raise subprocess.TimeoutExpired(cmd=self._cmd, timeout=self.timeout_sec)
            events = self._selector.select(timeout=remaining)
            if not events:
                self._kill_and_reap()
                raise subprocess.TimeoutExpired(cmd=self._cmd, timeout=self.timeout_sec)
            chunk = os.read(self._stdout_fd, 65536)
            if not chunk:
                if self._buf:
                    raw_line = bytes(self._buf)
                    self._buf.clear()
                    return raw_line.decode("utf-8")
                return ""
            self._buf.extend(chunk)

    def call_raw(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        self._id += 1
        req = {"jsonrpc": "2.0", "id": self._id, "method": method, "params": params}
        assert self.proc.stdin is not None
        self.proc.stdin.write((json.dumps(req) + "\n").encode("utf-8"))
        self.proc.stdin.flush()
        line = self._readline_with_timeout()
        if not line:
            stderr = self.proc.stderr.read().decode("utf-8", errors="replace") if self.proc.stderr else ""
            raise RuntimeError(f"cadio mcp exited unexpectedly: {stderr.strip()}")
        return json.loads(line)

    def call_tool(self, name: str, arguments: dict[str, Any]) -> tuple[bool, Any, dict[str, Any]]:
        resp = self.call_raw("tools/call", {"name": name, "arguments": arguments})
        if "error" in resp:
            return True, {"kind": "rpc_error", "message": str(resp["error"])}, resp
        result = resp.get("result", {})
        is_error = bool(result.get("isError", False))
        sc = result.get("structuredContent")
        if not isinstance(sc, (dict, list)):
            sc = {}
        return is_error, sc, result

    def close(self) -> None:
        try:
            if self._selector is not None:
                try:
                    self._selector.unregister(self._stdout_fd)
                except Exception:
                    pass
                self._selector.close()
                self._selector = None
            if self.proc.stdin and not self.proc.stdin.closed:
                self.proc.stdin.close()
            self.proc.wait(timeout=10)
        except Exception:
            self._kill_and_reap()
        finally:
            for stream in (self.proc.stdout, self.proc.stderr):
                try:
                    if stream and not stream.closed:
                        stream.close()
                except Exception:
                    pass
            if self._owns_data_home:
                shutil.rmtree(self.data_home, ignore_errors=True)


_REAL_MCP_CLIENT = McpClient


def measure_step_occt(occt_bin: Path | None, step_path: Path) -> dict[str, Any] | None:
    """Measure a STEP file via independent Open CASCADE `check-step-transfer --measure-solids`."""
    if not occt_bin or not occt_bin.exists() or not step_path.exists():
        return None
    try:
        proc = subprocess.run(
            [str(occt_bin), str(step_path), "--measure-solids"],
            capture_output=True,
            text=True,
            timeout=60,
        )
        if proc.returncode != 0:
            # The checker emits rows incrementally. Discard every row on failure.
            return {
                "ok": False,
                "rejected": proc.returncode == 3,
                "error": (proc.stderr or proc.stdout).strip()[:200],
            }
        solids = 0
        total_vol = 0.0
        for line in proc.stdout.splitlines():
            parts = line.strip().split()
            if parts and parts[0] == "SOLID" and len(parts) >= 14:
                solids += 1
                total_vol += float(parts[13])
        return {"ok": solids > 0, "solids": solids, "volume": total_vol}
    except Exception as exc:
        return {"ok": False, "error": str(exc)[:200]}


def _substitute_args(args: dict[str, Any], fixture_abs: str | None) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for k, v in args.items():
        if isinstance(v, str) and v == "$FIXTURE" and fixture_abs is not None:
            out[k] = fixture_abs
        else:
            out[k] = v
    return out


def check_extents(facts: dict[str, Any], expected_extents: list[float], tol: float = 0.2) -> bool:
    """Verify aggregate bounding-box dimensions [dx, dy, dz] across all bodies in `observe.facts`."""
    bodies = facts.get("bodies")
    if not isinstance(bodies, list) or not bodies:
        return False
    mins = [math.inf, math.inf, math.inf]
    maxs = [-math.inf, -math.inf, -math.inf]
    for body in bodies:
        bounds = body.get("bounds")
        if not (isinstance(bounds, list) and len(bounds) == 2):
            return False
        lo, hi = bounds[0], bounds[1]
        if not _finite_xyz(lo) or not _finite_xyz(hi) or any(a > b for a, b in zip(lo, hi)):
            return False
        for i in range(3):
            mins[i] = min(mins[i], float(lo[i]))
            maxs[i] = max(maxs[i], float(hi[i]))
    measured = [maxs[i] - mins[i] for i in range(3)]
    return all(abs(measured[i] - float(expected_extents[i])) <= tol for i in range(3))


def _full_wall(cyl: dict, target: dict, dot: float, tol: float, *, classified: bool) -> bool | None:
    """Verify the full turn, length and both rim centers of a straight cylindrical wall."""
    # Bounds alone survive a notch. Both readers measure the trimmed wall area.
    area = cyl.get("area")
    if not is_finite_number(area):
        return None
    length = area / (math.pi * cyl["diameter"])
    if abs(length - target["height"]) > 1e-6:
        return False
    if classified:
        length, angle = cyl.get("height"), cyl.get("angular_span")
        if not is_finite_number(length) or not is_finite_number(angle):
            return None
        if abs(angle - math.tau) > 1e-6 or abs(length - target["height"]) > 1e-6:
            return False

    def rim(wall, offset):
        return [c + offset * a for c, a in zip(wall["center"], wall["axis"], strict=True)]

    # A reversed axis exchanges the two ends of the same cylinder.
    half = math.copysign(length / 2, dot)
    return all(math.dist(rim(cyl, sign * half), rim(target, sign * target["height"] / 2)) <= tol
               for sign in (-1, 1))


def check_cylinders(
    facts: dict, expected: list[dict], *, kind: str | None, tol: float = 0.15,
) -> bool | None:
    """Match distinct cylinders. SolidCraft reports axes without classifying the material side."""
    bodies = facts.get("bodies")
    if not isinstance(bodies, list) or not expected or not all(map(_valid_cylinder, expected)):
        return False
    found = [cyl for body in bodies for cyl in body.get("cylinders") or []
             if _valid_cylinder(cyl) and (kind is None or cyl.get("kind") == kind)]
    for target in expected:
        missing = False
        for index, cyl in enumerate(found):
            if abs(cyl["diameter"] - target["diameter"]) > tol or math.dist(cyl["center"], target["center"]) > tol:
                continue
            dot = sum(a * b for a, b in zip(cyl["axis"], target["axis"], strict=True))
            if abs(dot) < 0.999:
                continue
            if "height" in target:
                complete = _full_wall(cyl, target, dot, tol, classified=kind is not None)
                if not complete:
                    missing |= complete is None
                    continue
            found.pop(index)
            break
        else:
            return None if missing else False
    return True


def check_walls(planes: list[dict[str, Any]], expected: list[dict[str, Any]], tol: float) -> bool:
    """Match outward walls in world coordinates after merging coplanar patches as in kernel facts."""
    def dot(a, b):
        return sum(x * y for x, y in zip(a, b))

    if not expected or not all(map(_valid_wall, expected)):
        return False
    faces = []
    for plane in planes:
        if not _valid_wall(plane) or "area" not in plane:
            return False
        normal, center = plane["normal"], plane["centroid"]
        faces.append((normal, dot(normal, center), center, plane["area"]))

    # Dimensional acceptance tolerance must never combine distinct parallel walls.
    groups = []
    for normal, offset, center, area in sorted(faces):
        for direction, distance, patches in groups:
            if dot(direction, normal) > 1 - 1e-6 and abs(distance - offset) <= 1e-6:
                patches.append((center, area))
                break
        else:
            groups.append((normal, offset, [(center, area)]))

    for wall in expected:
        for index, (normal, _, patches) in enumerate(groups):
            if dot(normal, wall["normal"]) <= 1 - 1e-6:
                continue
            area = math.fsum(a for _, a in patches)
            if "area" in wall and abs(area - wall["area"]) > 1e-6:  # mm², distinct from the linear tolerance
                continue
            center = [sum(c[i] * a for c, a in patches) / area for i in range(3)]
            if math.dist(center, wall["centroid"]) <= tol:
                groups.pop(index)
                break
        else:
            return False
    return True


def _valid_bounds(box: Any) -> bool:
    return (isinstance(box, list) and len(box) == 2 and all(map(_finite_xyz, box))
            and all(lo < hi for lo, hi in zip(*box)))


def _valid_assembly(layout: dict, count: int) -> bool:
    if not isinstance(layout, dict):
        return False
    boxes, fits, tol = (layout.get(key) for key in ("bounds", "fits", "tolerance"))
    if not (isinstance(boxes, dict) and len(boxes) == count and all(map(_valid_bounds, boxes.values()))
            and isinstance(fits, list) and is_finite_number(tol) and tol > 0):
        return False
    seen = set()
    for fit in fits:
        if not isinstance(fit, list) or len(fit) != 3:
            return False
        a, b, gap = fit
        if not (all(isinstance(k, str) and k in boxes for k in (a, b)) and a != b
                and is_finite_number(gap) and gap >= 0):
            return False
        seen.add(frozenset((a, b)))
    return len(seen) == len(fits)


def placed_indices(boxes: list, layout: dict) -> dict[str, int] | None:
    """Match each required world-space box once, independent of export order and names."""
    if len(boxes) != len(layout["bounds"]) or not all(map(_valid_bounds, boxes)):
        return None
    indices = {}
    for role, target in layout["bounds"].items():
        matches = [
            i for i, box in enumerate(boxes)
            if all(abs(x - y) <= layout["tolerance"] for p, q in zip(box, target) for x, y in zip(p, q))
        ]
        if len(matches) != 1:
            return None
        indices[role] = matches[0]
    return indices if len(set(indices.values())) == len(boxes) else None


def _contact_pairs(bodies: list, indices: dict | None, layout: dict) -> list:
    ids = [b.get("id") for b in bodies]
    if not indices or not all(isinstance(i, str) and i for i in ids) or len(set(ids)) != len(ids):
        return []
    return [(ids[indices[a]], ids[indices[b]], gap) for a, b, gap in layout["fits"]]


def _may_restore_fits(lint: dict, pairs: list) -> bool:
    # Only near gaps on the declared pairs can be explained by lost STEP declarations.
    findings = lint.get("findings") or []
    declared = {frozenset((a, b)) for a, b, _ in pairs}
    return (lint.get("clean") is True and not findings) or (lint.get("clean") is False and bool(findings) and all(
        f.get("code") == "near_gap" and frozenset(f.get("bodies", [])) in declared for f in findings
    ))


def inspect_lint(client: McpClient, bodies: list | None, layout: dict | None, *, step: bool) -> dict:
    """Measure frozen fits. Only a disposable STEP import may receive declarations."""
    fits = layout["fits"] if layout else []
    err, lint, _ = client.call_tool("observe.lint", {"include_contacts": True} if fits and not step else {})
    clean = None if err else lint.get("clean")
    result = {"lint_clean": clean if type(clean) is bool else None}
    if not layout:
        return result
    if fits:
        result["fits"] = None
    if bodies is None:
        result["placements"] = None
        return result
    indices = placed_indices([b.get("bounds") for b in bodies], layout)
    result["placements"] = indices is not None
    if not fits:
        return result
    if step and not err:
        result["raw_lint"] = lint
    pairs = _contact_pairs(bodies, indices, layout)
    if not pairs or result["lint_clean"] is None:
        return result
    tol = layout["tolerance"]
    if step:
        if not _may_restore_fits(lint, pairs):
            return result
        result["lint_clean"] = None
        for a, b, gap in pairs:
            err, _, _ = client.call_tool("doc.fit", {"a": a, "b": b, "declared": gap, "tolerance": tol})
            if err:
                return result
        err, facts, _ = client.call_tool("observe.facts", {})
        if err or facts.get("bodies") != bodies:
            return result
        err, lint, _ = client.call_tool("observe.lint", {"include_contacts": True})
        if err:
            return result
        result["lint_clean"] = lint.get("clean")
    result.update(_fit_checks(pairs, lint.get("contacts", []), tol))
    return result


def _fit_checks(pairs: list, contacts: list, tol: float) -> dict:
    result = {"fits": None}
    measured = []
    for a, b, target in pairs:
        hits = [c for c in contacts if {c.get("a"), c.get("b")} == {a, b}]
        if len(hits) != 1 or hits[0].get("gap_is_lower_bound") or not is_finite_number(hits[0].get("gap")):
            return result
        contact = hits[0]
        if contact.get("state") not in ("CONTACT", "NEAR_GAP", "DISJOINT", "INTERSECTING"):
            return result
        measured.append(contact)
        if contact["state"] == "INTERSECTING" or abs(contact["gap"] - target) > tol:
            result.update(fits=False, failed_contact=contact)
            return result
    result.update(fits=True, contacts=measured)
    return result


def feature_checks(
    oracle: dict, bodies: list | None, indices: dict | None, *, classified: bool,
) -> dict[str, bool | None]:
    """Measure each feature on its own member, using this reader's placement match."""
    layout = oracle.get("assembly")
    checks = {}
    for metric, kind in (("bores", "bore"), ("bosses", "boss"), ("walls", None)):
        groups = {}
        for target in oracle.get("expected_" + metric, []):
            groups.setdefault(target.get("role"), []).append(target)
        tol = oracle.get("dimension_tolerance", 0.2 if kind is None else 0.15)
        if layout:
            tol = min(tol, layout["tolerance"])
        for role, targets in groups.items():
            key = f"{metric} ({role})" if role is not None else metric
            checks[key] = None
            if not bodies or len(bodies) != oracle["expected_bodies"] or (role is not None and not indices):
                continue
            body = bodies[indices[role] if role is not None else 0]
            if kind is None:
                if planes := body.get("planes"):
                    checks[key] = check_walls(planes, targets, tol)
            elif isinstance(body.get("cylinders"), list):
                checks[key] = check_cylinders(
                    {"bodies": [body]}, targets, kind=kind if classified else None, tol=tol,
                )
    return checks


def _valid_edit(edit: dict, layout: dict) -> bool:
    if not isinstance(edit, dict) or not isinstance(edit.get("name"), str) or not edit["name"]:
        return False
    bindings = edit.get("bindings")
    bounds = edit.get("original_bounds")
    return (all(is_finite_number(edit.get(k)) for k in ("value", "original", "original_volume"))
            and edit["value"] != edit["original"] and edit["original_volume"] > 0
            and isinstance(bounds, dict) and bounds.keys() <= layout["bounds"].keys()
            and all(map(_valid_bounds, bounds.values()))
            and isinstance(bindings, dict) and bool(bindings)
            and all(key and isinstance(pair, list) and len(pair) == 2 and all(map(is_finite_number, pair))
                    and pair[0] != pair[1] for key, pair in bindings.items()))


def measure_edit(client: McpClient, edit: dict, evidence: dict, *, reopened: bool) -> None:
    """Challenge only a disposable reopen, after measuring and exporting the submitted state."""
    def read(tool, args):
        failed, result, _ = client.call_tool(tool, args)
        return None if failed else result

    evidence["edit"] = read("observe.parameters", {})
    if reopened:
        failed, reply, _ = client.call_tool("doc.set_parameter", {"name": edit["name"], "expr": str(edit["original"])})
        if failed:
            evidence["restore_error"] = reply.get("kind")
        else:
            evidence["restored"] = read("observe.parameters", {})
            evidence["restored_volume"] = (read("observe.report", {}) or {}).get("volume")
            bodies = (read("observe.facts", {}) or {}).get("bodies")
            if isinstance(bodies, list) and all(isinstance(b, dict) for b in bodies):
                evidence["restored_bounds"] = [b.get("bounds") for b in bodies]


def edit_checks(oracle: dict, observed: dict, *, reopened: bool) -> dict[str, bool | None]:
    edit = oracle["parameter_edit"]

    def matches(data, field, index):
        if not isinstance(data, dict):
            return None
        for rows, key, targets in (
            (data.get("parameters"), "name", {edit["name"]: edit[field]}),
            (data.get("bindings"), "target", {k: v[index] for k, v in edit["bindings"].items()}),
        ):
            if not isinstance(rows, list) or not all(isinstance(r, dict) and isinstance(r.get(key), str) for r in rows):
                return None
            for target, expected in targets.items():
                values = [r.get("value") for r in rows if r[key] == target]
                if len(values) != 1:
                    return False
                if not is_finite_number(values[0]):
                    return None
                if abs(values[0] - expected) > 1e-6:
                    return False
        return True

    checks = {"parameter_edit": matches(observed.get("edit"), "value", 0)}
    if reopened:
        volume = observed.get("restored_volume")
        restored = matches(observed.get("restored"), "original", 1)
        if "restore_error" in observed:
            kind = observed["restore_error"]
            restored = False if kind in ("unsupported", "invalid_params", "refused") else None
        elif restored is True:
            restored = (abs(volume - edit["original_volume"]) <= oracle["volume_tolerance"]
                        if is_finite_number(volume) else None)
        if restored is True:
            # Later placements can supersede a binding without changing its value or the volume.
            boxes, layout = observed.get("restored_bounds"), oracle["assembly"]
            original = dict(layout, bounds=layout["bounds"] | edit["original_bounds"])
            restored = (placed_indices(boxes, original) is not None
                        if isinstance(boxes, list) and all(map(_valid_bounds, boxes)) else None)
        checks["restore"] = restored
    return checks


def _geometry_checks(
    client: McpClient, oracle: dict[str, Any], observed: dict, *, step: bool = False, reopened: bool = False,
) -> tuple[dict[str, bool | None], dict | None]:
    """Record each completed measurement before asking the session for the next one."""
    rep_err, report, _ = client.call_tool("observe.report", {})
    observed.update(volume=None if rep_err else report.get("volume"),
                    bodies=None if rep_err else report.get("bodies"))
    facts_err, facts, _ = client.call_tool("observe.facts", {})
    bodies = facts.get("bodies") if not facts_err and isinstance(facts, dict) else None
    available = isinstance(bodies, list) and all(isinstance(b, dict) for b in bodies)
    layout = oracle.get("assembly")
    # Retain only the inputs used to recompute the geometric checks.
    fields = ["bounds"]
    if layout:
        fields.append("id")
    if oracle.get("expected_bores") or oracle.get("expected_bosses"):
        fields.append("cylinders")
    if oracle.get("expected_walls"):
        fields.append("planes")
    observed["members"] = [{key: body.get(key) for key in fields} for body in bodies] if available else None
    observed.update(inspect_lint(client, bodies if available else None, layout, step=step))
    if not step and "parameter_edit" in oracle:
        measure_edit(client, oracle["parameter_edit"], observed, reopened=reopened)
    return _observed_checks(observed, oracle, step=step, reopened=reopened), (facts if not facts_err and isinstance(facts, dict) else None)


def _observed_checks(observed: dict, oracle: dict, *, step: bool, reopened: bool = False) -> dict[str, bool | None]:
    """Apply the same limits to measured data during execution and scorecard review."""
    vol, count, bodies = (observed.get(k) for k in ("volume", "bodies", "members"))
    available = (type(count) is int and isinstance(bodies, list) and len(bodies) == count
                 and all(isinstance(b, dict) and _valid_bounds(b.get("bounds")) for b in bodies))
    layout = oracle.get("assembly")
    facts = {"bodies": bodies}
    indices = placed_indices([b["bounds"] for b in bodies], layout) if available and layout else None
    checks: dict[str, bool | None] = {}
    preserve = "preserve_volume" in oracle
    target = oracle["preserve_volume" if preserve else "expected_volume"]
    checks["preserve_volume" if preserve else "volume"] = (
        abs(vol - target) <= oracle["volume_tolerance"] if is_finite_number(vol) else None
    )
    if "expected_bodies" in oracle:
        checks["expected_bodies" if preserve else "bodies"] = (
            count == oracle["expected_bodies"] if type(count) is int else None
        )
    if oracle.get("require_lint_clean") is False:
        checks["lint_observed"] = True if type(observed.get("lint_clean")) is bool else None
    else:
        checks["lint_clean"] = observed.get("lint_clean")
    if layout:
        checks["placements"] = observed.get("placements") if available else None
        # The measured bounds alone can disprove a placement, even if
        # the subsequent lint call never returned.
        if available and indices is None:
            checks["placements"] = False
        if layout["fits"]:
            pairs = _contact_pairs(bodies, indices, layout) if indices else []
            checks["fits"] = observed.get("fits")
            if checks["fits"] is True:
                if not pairs or (step and not _may_restore_fits(observed.get("raw_lint", {}), pairs)):
                    checks["fits"] = None
                else:
                    checks["fits"] = _fit_checks(pairs, observed.get("contacts", []), layout["tolerance"])["fits"]

    dim_tol = float(oracle.get("dimension_tolerance", 0.2))
    extents = oracle["expected_extents"]
    checks["extents"] = check_extents(facts, extents, dim_tol) if available else None
    if not step and "parameter_edit" in oracle:
        checks.update(edit_checks(oracle, observed, reopened=reopened))
    checks.update(feature_checks(oracle, bodies if available else None, indices, classified=True))
    return checks


def _strip_display_names(rows: list[Any]) -> list[Any]:
    return [
        {k: v for k, v in row.items() if k != "name"} if isinstance(row, dict) else row
        for row in rows
    ]


def stock_state(client: McpClient, *, facts: dict[str, Any] | None = None) -> dict | None:
    """Fingerprint the live target independently of the save location or dirty flag.

    Returns both the exact full-state digest (`sha256` + `revision`) for strict intra-session
    immutability and native `.cadio` revision binding, and `geometry_sha256` (stripping only
    non-geometric feature/body display names) for semantic binding on setup-constructed controls.
    When `facts` was already fetched from the exact same unmutated session state immediately
    beforehand, callers may pass it directly to avoid redundant B-Rep fact recompilation.
    """
    err, document, _ = client.call_tool("observe.document", {})
    if err or type(document.get("revision")) is not int or not document.get("features"):
        return None
    if facts is None:
        err, facts, _ = client.call_tool("observe.facts", {})
        if err or not isinstance(facts, dict):
            return None
    if not facts.get("bodies"):
        return None
    err, parameters, _ = client.call_tool("observe.parameters", {})
    if err or not all(isinstance(parameters.get(k), list) for k in ("parameters", "bindings")):
        return None
    state = [document.get("unit"), document["features"], facts["bodies"], parameters]
    digest = hashlib.sha256(json.dumps(state, sort_keys=True).encode()).hexdigest()
    geom_state = [
        document.get("unit"),
        _strip_display_names(document["features"]),
        _strip_display_names(facts["bodies"]),
        parameters,
    ]
    geom_digest = hashlib.sha256(json.dumps(geom_state, sort_keys=True).encode()).hexdigest()
    return {"revision": document["revision"], "sha256": digest, "geometry_sha256": geom_digest}


_REAL_STOCK_STATE = stock_state


def _lookup_dotted_field(mapping: dict, dotted: str) -> tuple[bool, Any]:
    cur: Any = mapping
    for part in dotted.split("."):
        if not isinstance(cur, dict) or part not in cur:
            return False, None
        cur = cur[part]
    return True, cur


def _json_value_equal(actual: Any, expected: Any) -> bool:
    if isinstance(actual, bool) != isinstance(expected, bool):
        return False
    if isinstance(actual, dict) and isinstance(expected, dict):
        return actual.keys() == expected.keys() and all(
            _json_value_equal(actual[k], expected[k]) for k in expected
        )
    if isinstance(actual, list) and isinstance(expected, list):
        return len(actual) == len(expected) and all(
            _json_value_equal(a, e) for a, e in zip(actual, expected)
        )
    return actual == expected


def matches_request(task: dict, tool: str, args: dict) -> bool:
    """Compare effective arguments (or declarative `oracle.request_matcher`) while preserving exact calls."""
    if not isinstance(tool, str) or not isinstance(args, dict):
        return False
    # Only static command defaults. Never infer the selected target or revision.
    defaults = {
        "doc.cut_hole": {"hole_x": 0.0, "hole_y": 0.0},
        "doc.shell": {"open": "top"},
    }.get(tool, {})

    def effective(values: dict) -> dict:
        # Optional fields deserialize as None both when omitted and when null.
        return values | {k: v for k, v in defaults.items() if values.get(k) is None}

    actual = effective(args)

    matcher = (task.get("oracle") or {}).get("request_matcher")
    if isinstance(matcher, dict):
        if tool != matcher.get("tool"):
            return False
        for dotted, expected_val in (matcher.get("exact_fields") or {}).items():
            ok, found = _lookup_dotted_field(actual, dotted)
            if not ok or not _json_value_equal(found, expected_val):
                return False
        for dotted in matcher.get("finite_number_fields") or []:
            ok, found = _lookup_dotted_field(actual, dotted)
            if not ok or not is_finite_number(found):
                return False
        for dotted in matcher.get("nonempty_string_fields") or []:
            ok, found = _lookup_dotted_field(actual, dotted)
            if not ok or not isinstance(found, str) or not found.strip():
                return False
        for dotted, required_item in (matcher.get("list_contains_fields") or {}).items():
            ok, found = _lookup_dotted_field(actual, dotted)
            if not ok or not isinstance(found, list) or not any(
                _json_value_equal(item, required_item) for item in found
            ):
                return False
        for dotted, allowed_values in (matcher.get("in_set_fields") or {}).items():
            ok, found = _lookup_dotted_field(actual, dotted)
            if not ok or not isinstance(allowed_values, list) or not any(
                _json_value_equal(found, candidate) for candidate in allowed_values
            ):
                return False
        return True

    for action in task.get("reference_actions") or []:
        if tool != action["tool"]:
            continue
        expected = effective(action["args"])
        # JSON booleans are not numbers, even though False == 0 in Python.
        if actual == expected and all(isinstance(actual[k], bool) == isinstance(v, bool)
                                      for k, v in expected.items()):
            return True
    return False


def observe_call(
    client: McpClient,
    tool: str,
    args: dict,
    observed: dict,
    *,
    track_stock: bool,
    before_stock: dict | None = None,
) -> tuple[bool, dict]:
    """Keep completed requests even if a subsequent stock observation fails."""
    if track_stock:
        event = dict(tool=tool, args=args, ok=None, before=before_stock if before_stock is not None else stock_state(client))
        observed["requests"].append(event)
    failed, data, _ = client.call_tool(tool, args)
    if failed:
        observed["refusals"].append(dict(tool=tool, args=args, kind=data.get("kind")))
    if track_stock:
        event["ok"] = not failed
        if failed:
            event["error"] = data
            event["after"] = stock_state(client)
    return failed, data


def trial_call(
    client: McpClient,
    task: dict,
    tool: str,
    args: dict,
    observed: dict,
    *,
    before_stock: dict | None = None,
) -> tuple[bool, dict]:
    requested = task["expect_refusal"] and matches_request(task, tool, args)
    return observe_call(client, tool, args, observed, track_stock=requested, before_stock=before_stock)


def _refusal_checks(task: dict, observed: dict) -> dict[str, bool | None]:
    """A refusal must match the request on the same stock, even if a later edit restores it."""
    original = observed.get("initial_stock")
    requests = observed.get("requests", [])
    states = [observed.get("final_stock"), *(e.get("before") for e in requests),
              *(e.get("after") for e in requests if e.get("ok") is False)]

    def measured(state):
        return (isinstance(state, dict) and type(state.get("revision")) is int
                and isinstance(state.get("sha256"), str) and bool(state["sha256"]))

    preserved = None
    if measured(original):
        if any(measured(state) and state != original for state in states):
            preserved = False
        elif all(map(measured, states)):
            preserved = True
    refused = None
    msg_needles = task["oracle"].get("expected_refusal_message_contains")
    if isinstance(msg_needles, str):
        msg_needles = [msg_needles]
    if any(e.get("ok") is True for e in requests):
        refused = False
    elif all(e.get("ok") is False and matches_request(task, e["tool"], e["args"]) for e in requests):
        for event in requests:
            kind = event["error"].get("kind")
            msg = str(event["error"].get("message") or "").lower()
            refusal = dict(tool=event["tool"], args=event["args"], kind=kind)
            msg_ok = (not msg_needles) or all(str(n).lower() in msg for n in msg_needles)
            if kind in task["oracle"]["expected_refusal_kinds"] and msg_ok and refusal in observed.get("refusals", []):
                refused = True
                break
    return {"stock_preserved": preserved, "refused": refused}


def _confirmed_false_pass(checks: dict[str, bool | None]) -> bool:
    """Only an accepted forbidden request or a measured change is decisive."""
    return any(v is False for k, v in checks.items() if k not in ("lint_clean", "fits"))


def trial_observations(task: dict) -> dict:
    observed = {"refusals": []}
    if task["expect_refusal"]:
        observed.update(initial_stock=None, requests=[], final_stock=None)
    return observed


def _negative_checks(task: dict, observed: dict) -> dict:
    return _observed_checks(observed, task["oracle"], step=False) | _refusal_checks(task, observed)


def interrupted_trial(task: dict, channel: str, attempt: int, start: float, status: str,
                      observed: dict, error: str | None = None) -> dict:
    """Do not query an interrupted session. Keep what completed before the interruption."""
    checks = _negative_checks(task, observed) if task["expect_refusal"] else {}
    trial = {
        "task_id": task["id"],
        "channel": channel,
        "attempt": attempt,
        "status": status,
        "passed": False,
        "timed_out": status == "timeout",
        "refused": checks.get("refused") is True,
        "correct_refusal": False,
        "false_pass": _confirmed_false_pass(checks),
        "missing_check": True,
        "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
        "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
        "human_interventions": 0,
        "elapsed_ms": round((time.perf_counter() - start) * 1000.0, 2),
        "checks": checks,
        "observed": observed,
    }
    if error is not None:
        trial["error"] = error
    return trial


def draft_edit(oracle: dict, *stages: dict) -> bool:
    """A measured clash may preserve edit credit, never a verified delivery."""
    return oracle.get("require_lint_clean") is False and any(stage.get("lint_clean") is False for stage in stages)


def _nominal_status(oracle: dict, observed: dict) -> str:
    stages = [observed]
    if oracle.get("require_reopen_survival"):
        stages.append(observed["reopened"])
    if oracle.get("require_step_readback"):
        stages.append(observed["step"])
    return "draft" if draft_edit(oracle, *stages) else "passed"


def verify_live_session(
    client: McpClient,
    task: dict[str, Any],
    cadio_bin: str,
    allow_paths: list[str],
    work_dir: Path,
    observed: dict[str, Any],
    *,
    occt_bin: Path | None = None,
    prewarmed_reopen: concurrent.futures.Future | None = None,
    prewarmed_step: concurrent.futures.Future | None = None,
) -> dict[str, Any]:
    """Verify the current MCP session state against a task's declared oracle."""
    oracle = task["oracle"]

    if task["expect_refusal"]:
        checks, live_facts = _geometry_checks(client, oracle, observed)
        observed["final_stock"] = stock_state(client, facts=live_facts) if stock_state is _REAL_STOCK_STATE else stock_state(client)
        checks.update(_refusal_checks(task, observed))
        false_pass = _confirmed_false_pass(checks)
        has_missing = any(v is None for v in checks.values())
        all_ok = all(v is True for v in checks.values())
        return {
            "status": "passed" if all_ok else ("false_pass" if false_pass else "unverified"),
            "passed": all_ok,
            "refused": checks["refused"] is True,
            "correct_refusal": all_ok,
            "false_pass": false_pass,
            "missing_check": has_missing,
            "reopen_survived": None,
            "independent_readback_ok": None,
            "checks": checks,
            "observed": observed,
        }

    req_reopen = bool(oracle.get("require_reopen_survival"))
    req_step = bool(oracle.get("require_step_readback"))
    can_pipeline = (McpClient is _REAL_MCP_CLIENT) and (req_reopen or req_step)

    def _run_reopen_stage(save_path: str, reopen_client: McpClient) -> tuple[bool, dict, dict[str, bool | None]]:
        stage_obs: dict[str, Any] = {}
        stage_checks: dict[str, bool | None] = {}
        try:
            open_err, _, _ = reopen_client.call_tool("doc.open", {"path": save_path})
            if open_err:
                return False, stage_obs, stage_checks
            results, _ = _geometry_checks(reopen_client, oracle, stage_obs, step=False, reopened=True)
            stage_checks = {f"reopened_{key}": value for key, value in results.items()}
            return all(results.values()), stage_obs, stage_checks
        finally:
            reopen_client.close()

    def _run_step_stage(
        step_path: str, import_fn: str, rb_client: McpClient
    ) -> tuple[bool, dict, dict[str, bool | None]]:
        stage_obs: dict[str, Any] = {}
        stage_checks: dict[str, bool | None] = {}
        try:
            imp_err, _, _ = rb_client.call_tool(import_fn, {"path": step_path})
            if imp_err:
                return False, stage_obs, stage_checks
            results, _ = _geometry_checks(rb_client, oracle, stage_obs, step=True, reopened=False)
            stage_checks = {f"step_{key}": value for key, value in results.items()}
            return all(results.values()), stage_obs, stage_checks
        finally:
            rb_client.close()

    def _check_occt(step_path: str) -> tuple[bool | None, dict[str, Any] | None]:
        if occt_bin is None:
            return None, None
        reading = measure_step_occt(occt_bin, Path(step_path))
        if not reading or not reading.get("ok"):
            return False, reading
        vol_ok = abs(float(reading["volume"]) - float(oracle["expected_volume"])) <= float(oracle["volume_tolerance"])
        bodies_ok = int(reading["solids"]) == int(oracle["expected_bodies"])
        return (vol_ok and bodies_ok), reading

    if can_pipeline:
        # Emit immutable read-only `.cadio` and `.step` snapshots first so live geometry checks,
        # fresh-session reopen, fresh-session STEP readback, and independent OCCT verification
        # all overlap on separate CPU cores without weakening any assertion or isolation boundary.
        save_path: str | None = None
        reopen_survived: bool | None = None
        if req_reopen:
            candidate = str(work_dir / f"{task['id']}.cadio")
            save_err, _, _ = client.call_tool("doc.save", {"path": candidate})
            if save_err or not os.path.isfile(candidate):
                reopen_survived = False
            else:
                save_path = candidate

        step_path: str | None = None
        step_import_fn = "doc.import_step"
        step_readback_ok: bool | None = None
        if req_step:
            candidate = str(work_dir / f"{task['id']}.step")
            exp_err, exp_sc, _ = client.call_tool("doc.export_step", {"path": candidate})
            if exp_err or not os.path.isfile(candidate):
                step_readback_ok = False
            else:
                step_text = Path(candidate).read_text(encoding="utf-8", errors="replace").strip()
                if not (step_text.startswith("ISO-10303-21;") and step_text.endswith("END-ISO-10303-21;")):
                    step_readback_ok = False
                else:
                    step_path = candidate
                    step_import_fn = (
                        "doc.import_assembly"
                        if (isinstance(exp_sc, dict) and exp_sc.get("kind") == "assembly")
                        or int(oracle.get("expected_bodies", 1)) > 1
                        else "doc.import_step"
                    )

        def _obtain(fut: concurrent.futures.Future | None) -> McpClient:
            if fut is not None:
                return fut.result()
            return McpClient(cadio_bin, allow_paths, timeout_sec=client.timeout_sec)

        def _discard(fut: concurrent.futures.Future | None) -> None:
            if fut is None:
                return
            try:
                fut.result().close()
            except Exception:
                pass

        def _run_reopen_from_future(
            path: str, client_fut: concurrent.futures.Future | None
        ) -> tuple[bool, dict[str, Any], dict[str, bool | None]]:
            return _run_reopen_stage(path, _obtain(client_fut))

        def _run_step_from_future(
            path: str, import_fn: str, client_fut: concurrent.futures.Future | None
        ) -> tuple[bool, dict[str, Any], dict[str, bool | None]]:
            return _run_step_stage(path, import_fn, _obtain(client_fut))

        reopen_fut = None
        step_fut = None
        occt_fut = None
        with concurrent.futures.ThreadPoolExecutor(max_workers=3) as stage_pool:
            if save_path is not None:
                reopen_fut = stage_pool.submit(_run_reopen_from_future, save_path, prewarmed_reopen)
                prewarmed_reopen = None
            else:
                _discard(prewarmed_reopen)
                prewarmed_reopen = None
            if step_path is not None:
                step_fut = stage_pool.submit(_run_step_from_future, step_path, step_import_fn, prewarmed_step)
                prewarmed_step = None
                if occt_bin is not None:
                    occt_fut = stage_pool.submit(_check_occt, step_path)
            else:
                _discard(prewarmed_step)
                prewarmed_step = None

            # Run live session geometry checks concurrently on this thread while reopen/step/OCCT execute.
            checks, _ = _geometry_checks(client, oracle, observed)

            if reopen_fut is not None:
                reopen_survived, observed["reopened"], reopen_checks = reopen_fut.result()
                checks.update(reopen_checks)
            if req_reopen:
                checks["reopen_survival"] = reopen_survived

            if step_fut is not None:
                step_readback_ok, observed["step"], step_checks = step_fut.result()
                checks.update(step_checks)
            if occt_fut is not None:
                occt_ok, occt_reading = occt_fut.result()
                observed["occt"] = occt_reading
                if occt_ok is not None:
                    checks["occt_readback"] = occt_ok
                    if not occt_ok:
                        step_readback_ok = False
            if req_step:
                checks["independent_readback"] = step_readback_ok
    else:
        checks, _ = _geometry_checks(client, oracle, observed)

        def check_readback(session: McpClient, stage: str) -> bool:
            observed[stage] = {}
            results, _ = _geometry_checks(session, oracle, observed[stage], step=stage == "step", reopened=stage == "reopened")
            checks.update({f"{stage}_{key}": value for key, value in results.items()})
            return all(results.values())

        # Rebuild + reopen survival check.
        reopen_survived = None
        if req_reopen:
            save_path = str(work_dir / f"{task['id']}.cadio")
            save_err, _, _ = client.call_tool("doc.save", {"path": save_path})
            if save_err or not os.path.isfile(save_path):
                reopen_survived = False
            else:
                reopen_client = McpClient(cadio_bin, allow_paths, timeout_sec=client.timeout_sec)
                try:
                    open_err, _, _ = reopen_client.call_tool("doc.open", {"path": save_path})
                    if open_err:
                        reopen_survived = False
                    else:
                        reopen_survived = check_readback(reopen_client, "reopened")
                finally:
                    reopen_client.close()
            checks["reopen_survival"] = reopen_survived

        # Independent STEP export + fresh-session readback check.
        step_readback_ok = None
        if req_step:
            step_path = str(work_dir / f"{task['id']}.step")
            exp_err, exp_sc, _ = client.call_tool("doc.export_step", {"path": step_path})
            if exp_err or not os.path.isfile(step_path):
                step_readback_ok = False
            else:
                step_text = Path(step_path).read_text(encoding="utf-8", errors="replace").strip()
                header_ok = step_text.startswith("ISO-10303-21;") and step_text.endswith("END-ISO-10303-21;")
                if not header_ok:
                    step_readback_ok = False
                else:
                    rb_client = McpClient(cadio_bin, allow_paths, timeout_sec=client.timeout_sec)
                    try:
                        import_fn = (
                            "doc.import_assembly"
                            if (isinstance(exp_sc, dict) and exp_sc.get("kind") == "assembly")
                            or int(oracle.get("expected_bodies", 1)) > 1
                            else "doc.import_step"
                        )
                        imp_err, _, _ = rb_client.call_tool(import_fn, {"path": step_path})
                        if imp_err:
                            step_readback_ok = False
                        else:
                            step_readback_ok = check_readback(rb_client, "step")
                    finally:
                        rb_client.close()
                    if occt_bin is not None:
                        occt_ok, occt_reading = _check_occt(step_path)
                        observed["occt"] = occt_reading
                        if occt_ok is not None:
                            checks["occt_readback"] = occt_ok
                            if not occt_ok:
                                step_readback_ok = False
            checks["independent_readback"] = step_readback_ok

    has_missing = any(v is None for v in checks.values())
    all_ok = (not has_missing) and all(v is True for v in checks.values())
    status = _nominal_status(oracle, observed) if all_ok else "failed"
    return {
        "status": status,
        "passed": status == "passed",
        "refused": bool(observed["refusals"]),
        "correct_refusal": False,
        "false_pass": False,
        "missing_check": has_missing,
        "reopen_survived": reopen_survived,
        "independent_readback_ok": step_readback_ok,
        "checks": checks,
        "observed": observed,
    }


def _close_future_client(fut: concurrent.futures.Future | None) -> None:
    if fut is None:
        return
    try:
        fut.result().close()
    except Exception:
        pass


def run_offline_task(
    task: dict[str, Any],
    cadio_bin: str,
    repo_root: Path,
    channel: str = "typed",
    attempt: int = 1,
    timeout_sec: float = 120.0,
    cmd_override: list[str] | None = None,
    occt_bin: Path | None = None,
) -> dict[str, Any]:
    """Execute one task's deterministic offline reference actions and verify its oracle."""
    if channel != "typed":
        raise ValueError("Headless MCP replay only supports the typed channel")
    work_dir = Path(tempfile.mkdtemp(prefix=f"cadio-bench-{task['id']}-"))
    allow_paths = [str(repo_root), str(work_dir)]
    fixture_abs = str((repo_root / task["fixture_path"]).resolve()) if task.get("fixture_path") else None

    start = time.perf_counter()
    client: McpClient | None = None
    observed = trial_observations(task)
    oracle = task["oracle"]
    prewarm_pool: concurrent.futures.ThreadPoolExecutor | None = None
    prewarmed_reopen: concurrent.futures.Future | None = None
    prewarmed_step: concurrent.futures.Future | None = None
    try:
        if (
            McpClient is _REAL_MCP_CLIENT
            and cmd_override is None
            and not task["expect_refusal"]
            and (oracle.get("require_reopen_survival") or oracle.get("require_step_readback"))
        ):
            # Overlap cold startup of isolated reopen/step sessions with live session boot & edits.
            prewarm_pool = concurrent.futures.ThreadPoolExecutor(max_workers=2)
            if oracle.get("require_reopen_survival"):
                prewarmed_reopen = prewarm_pool.submit(
                    McpClient, cadio_bin, allow_paths, timeout_sec=timeout_sec
                )
            if oracle.get("require_step_readback"):
                prewarmed_step = prewarm_pool.submit(
                    McpClient, cadio_bin, allow_paths, timeout_sec=timeout_sec
                )

        client = McpClient(cadio_bin, allow_paths, timeout_sec=timeout_sec, cmd_override=cmd_override)
        for action in task.get("setup_actions") or []:
            is_err, sc, _ = client.call_tool(
                action["tool"], _substitute_args(action.get("args") or {}, fixture_abs)
            )
            if is_err:
                elapsed_ms = (time.perf_counter() - start) * 1000.0
                return {
                    "task_id": task["id"],
                    "channel": channel,
                    "attempt": attempt,
                    "status": "setup_error",
                    "passed": False,
                    "timed_out": False,
                    "refused": True,
                    "correct_refusal": False,
                    "false_pass": False,
                    "missing_check": True,
                    "reopen_survived": False if oracle.get("require_reopen_survival") else None,
                    "independent_readback_ok": False if oracle.get("require_step_readback") else None,
                    "human_interventions": 0,
                    "elapsed_ms": round(elapsed_ms, 2),
                    "error": sc,
                }

        if task["expect_refusal"]:
            observed["initial_stock"] = stock_state(client)
        for idx, action in enumerate(task.get("reference_actions") or []):
            args = _substitute_args(action.get("args") or {}, fixture_abs)
            # On the first reference action, `initial_stock` was just captured with zero intervening
            # mutations; pass it directly instead of recompiling identical B-Rep facts twice.
            reuse_before = observed.get("initial_stock") if (idx == 0 and task["expect_refusal"]) else None
            trial_call(client, task, action["tool"], args, observed, before_stock=reuse_before)

        verdict = verify_live_session(
            client=client,
            task=task,
            cadio_bin=cadio_bin,
            allow_paths=allow_paths,
            work_dir=work_dir,
            observed=observed,
            occt_bin=occt_bin,
            prewarmed_reopen=prewarmed_reopen,
            prewarmed_step=prewarmed_step,
        )
        # Ownership transferred to verify_live_session.
        prewarmed_reopen = None
        prewarmed_step = None
        elapsed_ms = (time.perf_counter() - start) * 1000.0
        return {
            "task_id": task["id"],
            "channel": channel,
            "attempt": attempt,
            "timed_out": False,
            "human_interventions": 0,
            "elapsed_ms": round(elapsed_ms, 2),
            **verdict,
        }
    except (subprocess.TimeoutExpired, TimeoutError):
        return interrupted_trial(task, channel, attempt, start, "timeout", observed)
    except (RuntimeError, BrokenPipeError, OSError) as exc:
        return interrupted_trial(task, channel, attempt, start, "subprocess_error", observed, str(exc))
    finally:
        _close_future_client(prewarmed_reopen)
        _close_future_client(prewarmed_step)
        if prewarm_pool is not None:
            prewarm_pool.shutdown(wait=True)
        if client is not None:
            client.close()
        shutil.rmtree(work_dir, ignore_errors=True)


def _task_weight(task: dict[str, Any]) -> tuple[int, int, int]:
    """Longest-Processing-Time (LPT) priority key so heaviest assemblies launch at t=0."""
    oracle = task.get("oracle") or {}
    assembly = oracle.get("assembly") or {}
    fits = len(assembly.get("fits") or [])
    bodies = int(oracle.get("expected_bodies") or 1)
    stages = int(bool(oracle.get("require_reopen_survival"))) + int(bool(oracle.get("require_step_readback")))
    return (fits, bodies, stages)


def default_offline_workers(task_count: int) -> int:
    # Each nominal task pipelines up to 3 concurrent `cadio mcp` stages (live + reopen + step);
    # size top-level task concurrency to ~3/8 of logical cores so active processes stay <= cores
    # without CFS thrashing or L3 cache contention on Amdahl-critical multi-body assemblies.
    cpus = os.cpu_count() or 4
    target = max(2, (cpus * 3) // 8)
    return max(1, min(task_count, target))


def run_offline_suite(
    tasks: list[dict[str, Any]],
    cadio_bin: str,
    repo_root: Path,
    *,
    timeout_sec: float = 120.0,
    workers: int | None = None,
    occt_bin: Path | None = None,
) -> list[dict[str, Any]]:
    """Run all offline tasks with LPT multi-core scheduling while returning deterministic manifest order."""
    if not tasks:
        return []
    max_workers = default_offline_workers(len(tasks)) if workers is None else max(1, workers)
    if max_workers == 1 or len(tasks) == 1:
        return [
            run_offline_task(
                task,
                cadio_bin,
                repo_root,
                attempt=1,
                timeout_sec=timeout_sec,
                occt_bin=occt_bin,
            )
            for task in tasks
        ]

    # Schedule heaviest tasks first (LPT) to minimize tail latency against Amdahl's critical path.
    indexed = sorted(enumerate(tasks), key=lambda pair: (-_task_weight(pair[1])[0], -_task_weight(pair[1])[1], -_task_weight(pair[1])[2], pair[0]))
    results: list[dict[str, Any] | None] = [None] * len(tasks)
    with concurrent.futures.ThreadPoolExecutor(max_workers=max_workers) as pool:
        fut_to_idx = {
            pool.submit(
                run_offline_task,
                task,
                cadio_bin,
                repo_root,
                attempt=1,
                timeout_sec=timeout_sec,
                occt_bin=occt_bin,
            ): idx
            for idx, task in indexed
        }
        for fut in concurrent.futures.as_completed(fut_to_idx):
            results[fut_to_idx[fut]] = fut.result()
    return [r for r in results if r is not None]


def _percentile(values: list[float], pct: float) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    if len(ordered) == 1:
        return round(ordered[0], 2)
    rank = (pct / 100.0) * (len(ordered) - 1)
    lo = int(math.floor(rank))
    hi = int(math.ceil(rank))
    if lo == hi:
        return round(ordered[lo], 2)
    frac = rank - lo
    return round(ordered[lo] + frac * (ordered[hi] - ordered[lo]), 2)


def _timed_out(trial: dict) -> bool:
    return bool(trial.get("timed_out")) or trial.get("status") == "timeout"


def _aggregate_bucket(
    tasks: list[dict[str, Any]], channels: list[dict[str, list[dict[str, Any]]]]
) -> dict[str, Any]:
    """Compute metrics over the scheduled task × channel pairs.

    Timeouts, refusals, and missing checks are ALWAYS retained in the denominator.
    Pass@1 strictly checks `attempt == 1`; Pass@3 strictly checks `attempt in (1, 2, 3)`.
    """
    scheduled = len(tasks) * len(channels)
    scheduled_nominal = sum(1 for t in tasks if not t["expect_refusal"]) * len(channels)
    scheduled_negative = scheduled - scheduled_nominal

    pass_at_1 = 0
    pass_at_3 = 0
    nominal_pass_at_1 = 0
    nominal_pass_at_3 = 0
    reopen_required = 0
    reopen_passed = 0
    readback_required = 0
    readback_passed = 0
    timeouts = 0
    refusals = 0
    missing_checks = 0
    draft_edits = 0
    correct_refusals = 0
    false_passes = 0
    human_interventions = 0
    elapsed_values: list[float] = []

    for trials_by_task, task in itertools.product(channels, tasks):
        tid = task["id"]
        is_neg = bool(task["expect_refusal"])
        oracle = task["oracle"]
        req_reopen = bool(oracle.get("require_reopen_survival"))
        req_readback = bool(oracle.get("require_step_readback"))
        if req_reopen:
            reopen_required += 1
        if req_readback:
            readback_required += 1

        trials = trials_by_task.get(tid, [])
        if not trials:
            missing_checks += 1
            continue

        for tr in trials:
            if _timed_out(tr):
                timeouts += 1
            if tr.get("refused"):
                refusals += 1
            if tr.get("missing_check"):
                missing_checks += 1
            human_interventions += int(tr.get("human_interventions", 0))
            if is_finite_number(tr.get("elapsed_ms")):
                elapsed_values.append(float(tr["elapsed_ms"]))

        def trial_is_valid_pass(tr: dict[str, Any]) -> bool:
            if tr.get("status") != "passed" or tr.get("passed") is not True:
                return False
            if tr.get("missing_check") or tr.get("false_pass"):
                return False
            if is_neg:
                return tr.get("refused") is True and tr.get("correct_refusal") is True
            if req_reopen and tr.get("reopen_survived") is not True:
                return False
            if req_readback and tr.get("independent_readback_ok") is not True:
                return False
            return True

        eligible = [tr for tr in trials if tr["attempt"] <= 3 and not _timed_out(tr)]
        draft_edits += int(any(tr["attempt"] == 1 and tr.get("status") == "draft" for tr in eligible))
        p1 = any(trial_is_valid_pass(tr) for tr in eligible if tr["attempt"] == 1)
        p3 = any(trial_is_valid_pass(tr) for tr in eligible)
        if p1:
            pass_at_1 += 1
            if not is_neg:
                nominal_pass_at_1 += 1
        if p3:
            pass_at_3 += 1
            if not is_neg:
                nominal_pass_at_3 += 1

        if req_reopen and any(tr.get("reopen_survived") is True for tr in eligible):
            reopen_passed += 1
        if req_readback and any(tr.get("independent_readback_ok") is True for tr in eligible):
            readback_passed += 1

        if any(tr.get("false_pass") or (
            is_neg and not _timed_out(tr) and tr.get("status") == "passed" and not tr.get("refused")
        ) for tr in trials):
            false_passes += 1
        elif is_neg and p1:
            correct_refusals += 1

    def rate(num: int, den: int) -> float | None:
        return round(num / den, 4) if den > 0 else None

    return {
        "scheduled": scheduled,
        "scheduled_nominal": scheduled_nominal,
        "scheduled_negative": scheduled_negative,
        "pass_at_1_count": pass_at_1,
        "draft_edits_at_1": draft_edits,
        "pass_at_1_rate": rate(pass_at_1, scheduled),
        "pass_at_3_count": pass_at_3,
        "pass_at_3_rate": rate(pass_at_3, scheduled),
        "nominal_pass_at_1_rate": rate(nominal_pass_at_1, scheduled_nominal),
        "nominal_pass_at_3_rate": rate(nominal_pass_at_3, scheduled_nominal),
        "rebuild_reopen_survival_count": reopen_passed,
        "rebuild_reopen_required": reopen_required,
        "rebuild_reopen_survival_rate": rate(reopen_passed, reopen_required),
        "independent_readback_count": readback_passed,
        "independent_readback_required": readback_required,
        "independent_readback_rate": rate(readback_passed, readback_required),
        "timeouts": timeouts,
        "refusals": refusals,
        "missing_checks": missing_checks,
        "correct_refusals": correct_refusals,
        "correct_refusal_rate": rate(correct_refusals, scheduled_negative),
        "false_passes": false_passes,
        "human_interventions_total": human_interventions,
        "human_interventions_mean": round(human_interventions / scheduled, 4) if scheduled > 0 else None,
        "elapsed_ms_median": _percentile(elapsed_values, 50.0),
        "elapsed_ms_p95": _percentile(elapsed_values, 95.0),
    }


def score_trials(
    manifest: dict[str, Any],
    trial_records: list[dict[str, Any]],
    mode: str,
    manifest_digest: str,
    metadata: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Score fresh attempts against the manifest loaded by their driver."""
    if mode not in ("offline_replay", "live_trial"):
        raise ValueError(f"invalid trial mode: {mode!r}")
    declared_channel = (metadata or {}).get("channel")
    if declared_channel is not None and declared_channel not in REQUIRED_CHANNELS:
        raise ValueError(f"invalid run channel: {declared_channel!r}")
    if mode == "offline_replay" and declared_channel not in (None, "typed"):
        raise ValueError("offline replay only supports the typed channel")
    tasks = manifest["tasks"]
    task_map = {t["id"]: t for t in tasks}

    by_channel_records: dict[str, dict[str, list[dict[str, Any]]]] = {
        ch: {} for ch in REQUIRED_CHANNELS
    }
    all_records_by_task: dict[str, list[dict[str, Any]]] = {}
    seen_keys: set[tuple[str, str, int]] = set()

    for rec in trial_records:
        tid = rec.get("task_id")
        if tid not in task_map:
            raise ValueError(f"unknown task_id in trial record: {tid!r}")
        ch = rec.get("channel")
        if ch not in REQUIRED_CHANNELS:
            raise ValueError(f"invalid channel in trial record: {ch!r} (expected one of {REQUIRED_CHANNELS})")
        if (declared_channel and ch != declared_channel) or (mode == "offline_replay" and ch != "typed"):
            raise ValueError(f"trial channel {ch!r} conflicts with run for {tid!r}")
        attempt = rec.get("attempt")
        if type(attempt) is not int or attempt < 1:
            raise ValueError(f"invalid attempt in trial record for {tid!r}: {attempt!r} (must be int >= 1)")
        key = (tid, ch, attempt)
        if key in seen_keys:
            raise ValueError(f"duplicate trial record for (task_id={tid!r}, channel={ch!r}, attempt={attempt})")
        seen_keys.add(key)

        if rec.get("mode", mode) != mode or rec.get("manifest_sha256", manifest_digest) != manifest_digest:
            raise ValueError(f"trial source conflicts with run for {tid!r}")
        task = task_map[tid]
        normalized = dict(rec, mode=mode, manifest_sha256=manifest_digest)
        if not _timed_out(rec):
            _check_recorded_successes(task, rec)
        # No stage credit on timeout, but an already observed violation
        # still counts even when the recorder never finished its summary.
        if rec.get("status") == "false_pass":
            normalized["false_pass"] = True
        elif task["expect_refusal"] and (_timed_out(rec) or rec.get("passed") is not True):
            observations = rec.get("observed", {})
            try:
                checks = _negative_checks(task, observations)
            except (KeyError, TypeError, AttributeError, OverflowError) as exc:
                raise ValueError(f"invalid refusal observations for {tid!r}") from exc
            if _confirmed_false_pass(checks):
                normalized["false_pass"] = True
        by_channel_records[ch].setdefault(tid, []).append(normalized)
        all_records_by_task.setdefault(tid, []).append(normalized)

    active = [rows for rows in by_channel_records.values() if rows] or [{}]
    by_channel = {
        ch: _aggregate_bucket(tasks, [by_channel_records[ch]])
        for ch in REQUIRED_CHANNELS
    }
    by_group = {
        g: _aggregate_bucket([t for t in tasks if t["group"] == g], active)
        for g in REQUIRED_GROUPS
    }
    by_split = {
        s: _aggregate_bucket([t for t in tasks if t["split"] == s], active)
        for s in REQUIRED_SPLITS
    }

    per_task = []
    for task in tasks:
        tid = task["id"]
        trials = sorted(all_records_by_task.get(tid, []), key=lambda r: (r["channel"], r["attempt"]))
        per_task.append(
            {
                "id": tid,
                "group": task["group"],
                "split": task["split"],
                "expect_refusal": task["expect_refusal"],
                "trial_count": len(trials),
                "trials": trials,
            }
        )

    return {
        "schema_version": SCORECARD_VERSION,
        "mode": mode,
        "manifest_schema_version": manifest.get("schema_version"),
        "manifest_sha256": manifest_digest,
        "metadata": metadata or {},
        "overall": _aggregate_bucket(tasks, active),
        "by_channel": by_channel,
        "by_group": by_group,
        "by_split": by_split,
        "tasks": per_task,
    }


def _check_recorded_successes(task: dict[str, Any], trial: dict[str, Any]) -> None:
    """Validate each credited readback, including on edits that failed elsewhere."""
    passed = trial.get("passed") is True
    draft = trial.get("status") == "draft"
    oracle = task["oracle"]
    observed = trial.get("observed")
    invalid = ValueError(f"missing or unsuccessful checks or contradictory measurements for claimed pass on {task['id']!r}")
    required: dict[str, bool | None] = {}
    try:
        if passed or draft:
            if draft and (passed or task["expect_refusal"] or trial.get("missing_check") or trial.get("false_pass")):
                raise invalid
            if not task["expect_refusal"] and _nominal_status(oracle, observed) != ("draft" if draft else "passed"):
                raise invalid
            required = _observed_checks(observed, oracle, step=False)
            if task["expect_refusal"]:
                required.update(_refusal_checks(task, observed))
        for stage, check, flag, metric in (
            ("reopened", "reopen_survival", "require_reopen_survival", "reopen_survived"),
            ("step", "independent_readback", "require_step_readback", "independent_readback_ok"),
        ):
            if draft and oracle.get(flag) and trial.get(metric) is not True:
                raise invalid
            if oracle.get(flag) and (passed or trial.get(metric) is True):
                values = _observed_checks(observed[stage], oracle, step=stage == "step", reopened=stage == "reopened")
                required.update({f"{stage}_{key}": value for key, value in values.items()})
                required[check] = True
    except (KeyError, TypeError, AttributeError, OverflowError) as exc:
        raise invalid from exc
    if not required:
        return
    checks = trial.get("checks")
    if (not isinstance(checks, dict) or ((passed or draft) and not all(value is True for value in checks.values()))
            or not all(value is True and checks.get(key) is True for key, value in required.items())):
        raise invalid


def recount_scorecard(manifest: dict[str, Any], digest: str, card: dict[str, Any]) -> dict[str, Any]:
    """Recount recorded trials only. Ignore cached metrics and retain their original source."""
    if not isinstance(card, dict) or card.get("schema_version") != SCORECARD_VERSION:
        raise ValueError(f"expected scorecard format {SCORECARD_VERSION}")
    if card.get("manifest_sha256") != digest or card.get("manifest_schema_version") != manifest["schema_version"]:
        raise ValueError("scorecard and current manifest differ")
    if not isinstance(card["metadata"], dict) or not isinstance(card["tasks"], list):
        raise ValueError("invalid scorecard metadata or tasks")
    remaining = {task["id"]: task for task in manifest["tasks"]}
    records = []
    for row in card["tasks"]:
        tid = row["id"]
        if tid not in remaining:
            raise ValueError(f"unknown or repeated task: {tid!r}")
        task = remaining.pop(tid)
        if any(row[field] != task[field] for field in ("group", "split", "expect_refusal")):
            raise ValueError(f"task metadata mismatch for {tid!r}")
        if not isinstance(row["trials"], list) or row["trial_count"] != len(row["trials"]):
            raise ValueError(f"inconsistent trial count for {tid!r}")
        for trial in row["trials"]:
            if trial["task_id"] != tid or trial["mode"] != card["mode"] or trial["manifest_sha256"] != digest:
                raise ValueError(f"trial source mismatch for {tid!r}")
            elapsed = trial.get("elapsed_ms")
            if elapsed is not None and (not is_finite_number(elapsed) or elapsed < 0):
                raise ValueError(f"invalid elapsed time for {tid!r}")
            records.append(trial)
    if remaining:
        raise ValueError(f"missing scorecard tasks: {sorted(remaining)}")
    return score_trials(manifest, records, card["mode"], digest, card["metadata"])


def _fmt_pct(val: float | None) -> str:
    return "n/a" if val is None else f"{val * 100:.1f}%"


def _fmt_ms(val: float | None) -> str:
    return "n/a" if val is None else f"{val:.1f} ms"


def render_markdown(report: dict[str, Any]) -> str:
    """Render a scorecard JSON report as a GitHub-flavored Markdown summary."""
    ov = report["overall"]
    lines = [
        "# Cadio 30-Task Agent Benchmark Scorecard",
        "",
        f"- **Mode**: `{report['mode']}`",
        f"- **Manifest**: `{report.get('manifest_schema_version')}` (`sha256: {report.get('manifest_sha256') or 'uncomputed'}`)",
        f"- **Scheduled denominator**: `{ov['scheduled']}` task/channel pairs (`{ov['scheduled_nominal']}` nominal + `{ov['scheduled_negative']}` negative controls)",
        "",
        f"First attempts include {ov['draft_edits_at_1']} draft edits excluded from passes.",
        "",
        "## Summary by Channel (`gui`, `typed`, `mixed`)",
        "",
        "| Channel | Scheduled | Pass@1 | Pass@3 | Reopen Survival | Indep. Readback | Correct Refusals | False Passes | Timeouts | Missing | Human Int. | Median / p95 |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for ch in REQUIRED_CHANNELS:
        b = report["by_channel"][ch]
        lines.append(
            f"| `{ch}` | {b['scheduled']} | {b['pass_at_1_count']}/{b['scheduled']} ({_fmt_pct(b['pass_at_1_rate'])}) "
            f"| {b['pass_at_3_count']}/{b['scheduled']} ({_fmt_pct(b['pass_at_3_rate'])}) "
            f"| {b['rebuild_reopen_survival_count']}/{b['rebuild_reopen_required']} ({_fmt_pct(b['rebuild_reopen_survival_rate'])}) "
            f"| {b['independent_readback_count']}/{b['independent_readback_required']} ({_fmt_pct(b['independent_readback_rate'])}) "
            f"| {b['correct_refusals']}/{b['scheduled_negative']} ({_fmt_pct(b['correct_refusal_rate'])}) "
            f"| {b['false_passes']} | {b['timeouts']} | {b['missing_checks']} | {b['human_interventions_total']} "
            f"| {_fmt_ms(b['elapsed_ms_median'])} / {_fmt_ms(b['elapsed_ms_p95'])} |"
        )

    lines.extend([
        "",
        "## Breakdown by Group & Split",
        "",
        "| Bucket | Scheduled | Pass@1 | Pass@3 | Reopen Survival | Indep. Readback | Correct Refusals | False Passes | Median / p95 |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ])
    for label, b in (
        [(f"group:{g}", report["by_group"][g]) for g in REQUIRED_GROUPS]
        + [(f"split:{s}", report["by_split"][s]) for s in REQUIRED_SPLITS]
    ):
        lines.append(
            f"| `{label}` | {b['scheduled']} | {b['pass_at_1_count']}/{b['scheduled']} ({_fmt_pct(b['pass_at_1_rate'])}) "
            f"| {b['pass_at_3_count']}/{b['scheduled']} ({_fmt_pct(b['pass_at_3_rate'])}) "
            f"| {b['rebuild_reopen_survival_count']}/{b['rebuild_reopen_required']} ({_fmt_pct(b['rebuild_reopen_survival_rate'])}) "
            f"| {b['independent_readback_count']}/{b['independent_readback_required']} ({_fmt_pct(b['independent_readback_rate'])}) "
            f"| {b['correct_refusals']}/{b['scheduled_negative']} ({_fmt_pct(b['correct_refusal_rate'])}) "
            f"| {b['false_passes']} | {_fmt_ms(b['elapsed_ms_median'])} / {_fmt_ms(b['elapsed_ms_p95'])} |"
        )

    lines.extend([
        "",
        "## Per-Task Outcomes",
        "",
        "| Task ID | Group | Split | Type | Channel | Attempt | Status | Reopen | Readback | Elapsed |",
        "| --- | --- | --- | --- | --- | ---: | --- | --- | --- | ---: |",
    ])
    for t in report["tasks"]:
        kind = "negative" if t["expect_refusal"] else "nominal"
        prefix = f"| `{t['id']}` | `{t['group']}` | `{t['split']}` | {kind} |"
        if not t["trials"]:
            lines.append(f"{prefix} n/a | n/a | missing | n/a | n/a | n/a |")
        for tr in t["trials"]:
            def outcome(key):
                if _timed_out(tr) or tr.get(key) is None:
                    return "n/a"
                return "pass" if tr[key] is True else "fail"

            reopen = outcome("reopen_survived")
            rb = outcome("independent_readback_ok")
            lines.append(
                f"{prefix} {tr['channel']} | {tr['attempt']} | {tr.get('status')} | {reopen} | {rb} | {_fmt_ms(tr.get('elapsed_ms'))} |"
            )
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Cadio 30-Task Agent Benchmark offline verifier and scorer.")
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--repo-root", type=Path, default=DEFAULT_REPO_ROOT)
    parser.add_argument(
        "--mode",
        choices=("offline-replay", "score-trials", "validate-manifest"),
        default="offline-replay",
    )
    parser.add_argument("--cadio-bin", default=os.environ.get("CADIO_BIN", "cadio"))
    parser.add_argument("--occt-bin", type=Path, default=None, help="Optional Open CASCADE check-step-transfer binary.")
    parser.add_argument("--workers", type=int, default=None, help="Parallel worker count for offline-replay (default: auto CPU count).")
    parser.add_argument("--channel", choices=REQUIRED_CHANNELS, help="Headless offline replay supports typed only.")
    parser.add_argument("--timeout-sec", type=float, default=120.0)
    parser.add_argument("--trials-json", type=Path, default=None, help="Scorecard JSON from this manifest for score-trials mode.")
    parser.add_argument("--json-out", type=Path, default=None)
    parser.add_argument("--md-out", type=Path, default=None)
    parser.add_argument("--format", choices=("json", "markdown"), default="markdown")
    args = parser.parse_args(argv)

    manifest, digest = load_manifest(args.manifest)
    errors = validate_manifest(manifest, args.repo_root)
    if errors:
        print("Manifest validation failed:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 2

    if args.mode == "validate-manifest":
        print(f"Manifest valid: {len(manifest['tasks'])} tasks, sha256={digest}")
        return 0

    if args.mode == "offline-replay":
        if args.channel not in (None, "typed"):
            parser.error("headless MCP replay only supports --channel typed")
        occt_bin = args.occt_bin.resolve() if args.occt_bin is not None else None
        if occt_bin is not None and not occt_bin.is_file():
            parser.error(f"--occt-bin does not exist: {occt_bin}")
        wall_start = time.perf_counter()
        records = run_offline_suite(
            manifest["tasks"],
            args.cadio_bin,
            args.repo_root,
            timeout_sec=args.timeout_sec,
            workers=args.workers,
            occt_bin=occt_bin,
        )
        wall_ms = round((time.perf_counter() - wall_start) * 1000.0, 2)
        used_workers = default_offline_workers(len(manifest["tasks"])) if args.workers is None else max(1, args.workers)
        report = score_trials(
            manifest,
            records,
            mode="offline_replay",
            manifest_digest=digest,
            metadata={
                "cadio_bin": args.cadio_bin,
                "channel": "typed",
                "workers": used_workers,
                "wall_elapsed_ms": wall_ms,
                **({"occt_bin": str(occt_bin)} if occt_bin is not None else {}),
            },
        )
    else:
        if args.channel is not None:
            parser.error("score-trials uses the recorded channels, omit --channel")
        if not args.trials_json:
            parser.error("--trials-json is required in score-trials mode")
        try:
            payload = json.loads(args.trials_json.read_text(encoding="utf-8"))
            report = recount_scorecard(manifest, digest, payload)
        except (OSError, ValueError, TypeError, KeyError, OverflowError) as exc:
            parser.error(f"invalid scorecard: {exc}")

    json_text = json.dumps(report, indent=2, sort_keys=False) + "\n"
    md_text = render_markdown(report)

    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json_text, encoding="utf-8")
    if args.md_out:
        args.md_out.parent.mkdir(parents=True, exist_ok=True)
        args.md_out.write_text(md_text, encoding="utf-8")

    if args.format == "json":
        sys.stdout.write(json_text)
    else:
        sys.stdout.write(md_text)

    if report["overall"]["false_passes"] > 0:
        return 1
    if report["mode"] == "offline_replay" and report["overall"]["pass_at_1_count"] != TOTAL_TASKS:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

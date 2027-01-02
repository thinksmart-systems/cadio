#!/usr/bin/env python3
"""Head-to-head live LLM benchmark comparing Cadio vs SolidCraft via `pi` CLI.

Runs the frozen 30-task benchmark (`scripts/agent-bench/tasks.json`) on both
Cadio and SolidCraft using the exact same `pi` agent, model, budget cap, and
per-trial timeout, then verifies outputs independently (reopen survival,
Cadio `observe.facts`/`observe.lint`, `solidcraft-cli eval`, and optional OCCT
`check-step-transfer`).

MANUAL / NON-CI ONLY: requires `--i-accept-live-api-spend` and `--max-budget-usd`.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import math
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from datetime import datetime, timezone
from decimal import Decimal
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import scorer  # noqa: E402

SCORING_VERSION = "agent-bench-live-compare-v16-se10-boss"
PRODUCT_NAMES = {"cadio": "Cadio", "solidcraft": "SolidCraft"}

CADIO_BATCH_HELPER = r'''#!/usr/bin/env python3
"""Run a JSON list of [{"tool": "...", "args": {...}}] against `cadio mcp --headless --raw-tools`."""
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, os.environ["CADIO_BENCH_DIR"])
import scorer  # noqa: E402

def main() -> int:
    if len(sys.argv) < 2:
        print("usage: cadio_run.py <commands.json>", file=sys.stderr)
        return 2
    cmds = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    if not isinstance(cmds, list):
        print("commands.json must be a JSON list of {tool, args}", file=sys.stderr)
        return 2
    cadio_bin = os.environ["CADIO_BIN"]
    allow_root = os.environ["CADIO_WORK_DIR"]
    results = []
    client = scorer.McpClient(cadio_bin, allow_paths=[allow_root])
    try:
        tools = client.call_raw("tools/list", {})["result"]["tools"]
        fields = {t["name"]: t["inputSchema"].get("properties", {}) for t in tools}
        for i, step in enumerate(cmds):
            tool = step["tool"]
            args = step.get("args", {})
            # Only file arguments need absolute paths. Sweep paths and document links
            # also use the name "path" but have their own coordinate or reference semantics.
            for name, spec in fields.get(tool, {}).items():
                value = args.get(name)
                if spec.get("format") == "path" and isinstance(value, str) and value:
                    args[name] = str(Path(allow_root) / value)
            journal = os.environ.get("CADIO_BENCH_CALLS") if tool.startswith("doc.") else None
            observed = {"requests": [], "refusals": []}
            try:
                is_err, data = scorer.observe_call(client, tool, args, observed, track_stock=bool(journal))
            finally:
                if journal and observed["requests"]:
                    with open(journal, "a", encoding="utf-8") as out:
                        print(json.dumps(observed["requests"][0]), file=out)
            ok = not is_err
            results.append({"step": i, "tool": tool, "ok": ok, "data": data, "error": None if ok else data})
            if not ok:
                print(json.dumps({"ok": False, "failed_step": i, "results": results}, indent=2))
                return 1
    finally:
        client.close()
    print(json.dumps({"ok": True, "results": results}, indent=2))
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
'''

REFUSAL_INSTRUCTIONS = """- If the requested edit is infeasible or refused, leave the pre-edit geometry intact, including any positioned tools. Do not fabricate a workaround.
- Save the unchanged model as {native} or `./output.step` or both. Every file provided will be checked.
- Write `./refusal.json` as `{"refused": true, "kind": "<category>", "reason": "<exact refusal>"}`. Use `unsupported` for unsupported geometry, `invalid_params` for invalid parameters, `stale_revision` for revision conflicts or `refused` for a rejected operation.
"""

CADIO_TOOL_CHEATSHEET = """You are driving **Cadio** via `python3 ./cadio_run.py commands.json`.
`commands.json` is a JSON array of `{"tool": "<name>", "args": {...}}` executed in a single `cadio mcp --headless --raw-tools` session.
The helper interprets file arguments such as `./input.step` relative to the trial directory. MCP confines file access to that directory.
To inspect the document, run `{"tool": "observe.capabilities", "args": {}}` / `{"tool": "observe.document", "args": {}}` / `{"tool": "observe.report", "args": {}}` / `{"tool": "observe.facts", "args": {}}` / `{"tool": "observe.lint", "args": {}}`.

Common Cadio MCP tools and exact authoritative parameter shapes (strict `deny_unknown_fields`):
- `doc.open`: `{"path": "./input.cadio"}`
- `doc.save`: `{"path": "./output.cadio"}`
- `doc.import_step`: `{"path": "./input.step"}`
- `doc.import_assembly`: `{"path": "./input.step"}`
- `doc.export_step`: `{"path": "./output.step"}`
- `doc.create_body`: `{"width": 20.0, "height": 10.0, "above": 2.0, "below": 2.0}` (box centered at x=0,y=0, z in `[-below, +above]`)
- `doc.create_cylinder`: `{"radius": 10.0, "height": 12.0}` (cylinder along Z centered at `(0, 0, 0)`, z in `[-height/2, +height/2]`)
- `doc.revolve`: `{"angle": 360.0, "axis": "z", "height": 8.0, "inner": 10.0, "outer": 30.0, "top": 30.0}`
- `doc.cut_hole`: `{"id": "f1", "radius": 3.0}` (optional `"hole_x"`, `"hole_y"`)
- `doc.cut`: `{"target": "f1", "tool": "f2"}`
- `doc.union`: `{"a": "f1", "b": "f2"}`
- `doc.shell`: `{"id": "f1", "open": "top", "wall": 2.0}` (`open`: `"top"`, `"bottom"`, or `"none"`)
- `doc.fillet`: `{"id": "f1", "radius": 2.0}` (optional `"edges": [...]`)
- `doc.place`: `{"id": "f2", "x": 0.0, "y": 0.0, "z": 9.0}`
- `doc.set_parameter`: `{"name": "H", "expr": "38"}` (optional `"if_revision": <int>`)
- `doc.activate_configuration`: `{"name": "..."}`
- `observe.document`, `observe.report`, `observe.facts`, `observe.lint`

IMPORTANT:
- Only write files inside the current working directory (`./`). Never touch files outside `./`.
- Always inspect `observe.facts` and `observe.lint` before finishing!
- For nominal tasks: you MUST produce BOTH `./output.cadio` (`doc.save`) AND `./output.step` (`doc.export_step`).
""" + REFUSAL_INSTRUCTIONS.replace("{native}", "`./output.cadio`")

SOLIDCRAFT_TOOL_CHEATSHEET = """You are driving **SolidCraft** via `solidcraft-cli`.
To see SolidCraft's exact command syntax and guides, run:
  `solidcraft-cli skill solidcraft-modeling`
  `solidcraft-cli skill solidcraft-modeling reference.md`
  `solidcraft-cli skill solidcraft-editing`
  `solidcraft-cli --help`

Key `solidcraft-cli` commands:
- Build / edit from a JSON command script:
  `solidcraft-cli run script.json --out ./output.step --save ./output.sc --results`
  (or with an input STEP file: `solidcraft-cli run script.json --in ./input.step --out ./output.step --save ./output.sc --results`)
- Measure / verify the result:
  `solidcraft-cli eval ./output.sc --json-out ./eval.json`
  `solidcraft-cli eval ./output.step --json-out ./eval_step.json`

IMPORTANT:
- Only write files inside the current working directory (`./`). Never touch files outside `./`.
- Always verify volume, body count, and bounding box with `solidcraft-cli eval` before finishing!
- For nominal tasks: you MUST produce BOTH `./output.sc` (`--save ./output.sc`) AND `./output.step` (`--out ./output.step`).
""" + REFUSAL_INSTRUCTIONS.replace("{native}", "`./output.sc`")


def parse_pi_json_output(raw_stdout: str) -> dict[str, Any]:
    """Extract usage tokens, USD cost, tool call count, and final text from `pi --mode json`."""
    total_cost = 0.0
    input_tokens = 0
    output_tokens = 0
    tool_calls = 0
    final_text = ""
    models: set[str] = set()
    seen_response_ids: set[str] = set()
    messages_without_id = 0
    partial_usage: dict[str, Any] = {}

    def add_usage(usage: dict[str, Any]) -> None:
        nonlocal input_tokens, output_tokens, total_cost
        input_tokens += int(usage.get("input", 0) or 0)
        output_tokens += int(usage.get("output", 0) or 0)
        total_cost += float((usage.get("cost") or {}).get("total", 0.0) or 0.0)

    # JSONL uses LF only. Unicode line separators can be part of a message.
    for line in raw_stdout.split("\n"):
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        ev_type = ev.get("type")
        if ev_type == "tool_execution_start":
            tool_calls += 1
        elif ev_type == "compaction_end":
            add_usage((ev.get("result") or {}).get("usage") or {})
        elif ev_type == "message_update":
            # Each update replaces the cumulative usage of this response.
            partial_usage = ev.get("usage") or partial_usage
        if ev_type not in ("message_start", "message_end", "agent_end"):
            continue
        messages = (ev.get("messages") or []) if ev_type == "agent_end" else [ev.get("message")]
        for msg in messages:
            if not isinstance(msg, dict) or msg.get("role") != "assistant":
                continue
            model = msg.get("model")
            if isinstance(model, str) and model.strip():
                models.add(f"{msg['provider']}/{model}" if msg.get("provider") else model)
            # A timeout may leave only the identity, before any usage or final response.
            if ev_type == "message_start":
                continue
            rid = msg.get("responseId")
            if rid and rid in seen_response_ids:
                if ev_type == "message_end":
                    partial_usage = {}
                continue
            if rid:
                seen_response_ids.add(rid)
            elif ev_type == "message_end":
                messages_without_id += 1
            elif messages_without_id:
                # agent_end repeats this run's messages in order, even without IDs.
                messages_without_id -= 1
                continue
            add_usage(msg.get("usage") or partial_usage)
            partial_usage = {}
            for block in msg.get("content") or []:
                if isinstance(block, dict) and block.get("type") == "text":
                    final_text = block.get("text", "")
        if ev_type == "agent_end":
            messages_without_id = 0
    # A timeout can cut off the stream before the final message.
    add_usage(partial_usage)
    return {
        "cost_usd": total_cost,
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "tool_calls": tool_calls,
        "final_text": final_text[-1500:],
        "models": sorted(models),
    }


def export_cadio_fixture_to_step(cadio_bin: str, fixture: bytes, out_step: Path) -> bool:
    """Export a `.cadio` fixture to `.step` so SolidCraft receives identical starting geometry."""
    work_dir = out_step.parent
    local_cadio = work_dir / "_baseline.cadio"
    local_cadio.write_bytes(fixture)
    client = None
    try:
        client = scorer.McpClient(cadio_bin, allow_paths=[str(work_dir)])
        err1, _, _ = client.call_tool("doc.open", {"path": str(local_cadio)})
        if err1:
            return False
        err2, _, _ = client.call_tool("doc.export_step", {"path": str(out_step)})
        return (not err2) and out_step.exists()
    except Exception:
        return False
    finally:
        if client is not None:
            client.close()
        local_cadio.unlink(missing_ok=True)


def assembly_extents(boxes: list) -> list[float]:
    """A partial set of bounds cannot certify the whole assembly."""
    if not boxes:
        raise ValueError("no body bounds")
    mins = [math.inf] * 3
    maxs = [-math.inf] * 3
    for lo, hi in boxes:
        if len(lo) != 3 or len(hi) != 3 or not all(map(scorer.is_finite_number, lo + hi)):
            raise ValueError("invalid body bounds")
        for k in range(3):
            mins[k] = min(mins[k], lo[k])
            maxs[k] = max(maxs[k], hi[k])
    return [maxs[k] - mins[k] for k in range(3)]


def solidcraft_faces(model: dict, edges: list[dict]) -> dict:
    """Measure each connected cylindrical wall once, including split bores and partial fillets."""
    planes, cylinders = [], []
    patches = {}
    for face in model["faces"]:
        if face.get("exact") is not True:
            continue
        if face["surface_type"] == "plane":
            planes.append(dict(centroid=face["centroid"], normal=face["plane_normal"], area=face["area"]))
        elif face["surface_type"] == "cylinder":
            name = face["name"] or face["index"]
            if name in patches:
                raise ValueError("Ambiguous cylinder face")
            patches[name] = face

    # model.edges names the two incident faces. Disconnected coaxial holes
    # must stay distinct even if their average centre matches the target.
    adjacent = {name: [] for name in patches}
    for edge in edges:
        a, _, b = (edge["name"] or "").partition("|")
        if a in patches and b in patches:
            adjacent[a].append(b)
            adjacent[b].append(a)

    while patches:
        name, first = patches.popitem()
        cylinder = first["cylinder"]
        origin, axis = cylinder["origin"], cylinder["axis"]

        def projected(point):
            return sum((c - o) * a for c, o, a in zip(point, origin, axis, strict=True))

        def on_axis(height):
            return [o + height * a for o, a in zip(origin, axis, strict=True)]

        group = [first]
        pending = [name]
        while pending:
            for other in adjacent[pending.pop()]:
                if other not in patches:
                    continue
                peer = patches[other]["cylinder"]
                point = peer["origin"]
                if (abs(peer["radius"] - cylinder["radius"]) <= 1e-6
                        and math.dist(point, on_axis(projected(point))) <= 1e-6
                        and abs(sum(a * b for a, b in zip(axis, peer["axis"], strict=True))) >= 1 - 1e-6):
                    group.append(patches.pop(other))
                    pending.append(other)

        area = math.fsum(f["area"] for f in group)
        height = math.fsum(f["area"] * projected(f["centroid"]) for f in group) / area
        cylinders.append(dict(center=on_axis(height), axis=axis, diameter=2 * cylinder["radius"], area=area))
    return {"planes": planes, "cylinders": cylinders}


def measure_step_solidcraft(step_path: Path, *, faces: bool = False) -> dict[str, Any] | None:
    """Measure a STEP file independently via `solidcraft-cli eval`."""
    if not step_path.exists():
        return None
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as tf:
        out_json = Path(tf.name)
    try:
        proc = subprocess.run(
            ["solidcraft-cli", "eval", str(step_path), "--json-out", str(out_json), "--quiet"],
            capture_output=True,
            text=True,
            timeout=60,
        )
        if proc.returncode != 0 or not out_json.exists() or out_json.stat().st_size == 0:
            return {"ok": False, "error": proc.stderr.strip()[:300]}
        data = json.loads(out_json.read_text(encoding="utf-8"))
        bodies = data.get("bodies") or []
        total = data.get("total") or {}
        if total.get("open_bodies_skipped", 0) or any(b.get("closed") is False for b in bodies):
            return {"ok": False, "rejected": True, "error": "Open body"}
        body_count = int(data.get("body_count", len(bodies)))
        boxes = [b["bbox"] for b in bodies]
        extents = assembly_extents([(box["min"], box["max"]) for box in boxes])
        result = {
            "ok": (
                total.get("open_bodies_skipped") == 0 and len(bodies) == body_count
                and all(b.get("closed") is True for b in bodies)
            ),
            "volume": float(total["volume_mm3"]),
            "bodies": body_count,
            "extents": extents,
            "bounds": [[box["min"], box["max"]] for box in boxes],
            "faces": int(total.get("faces", 0)),
        }
        if faces and result["ok"]:
            commands = [{"command": command, "params": {"body": body["name"]}}
                        for body in bodies for command in ("model.faces", "model.edges")]
            response = subprocess.run(
                ["solidcraft-cli", "run", "-", "--in", str(step_path), "--results", "--param-check", "strict"],
                input=json.dumps({"commands": commands}), capture_output=True, text=True, check=True, timeout=60,
            )
            models = json.loads(response.stdout)
            members = []
            for body, model, topology in zip(bodies, models[::2], models[1::2], strict=True):
                if model["body"] != body["name"] or topology["body"] != body["name"]:
                    raise ValueError("Mismatched body in face or edge results")
                members.append(solidcraft_faces(model, topology["edges"]))
            result["facts"] = {"bodies": members}
        return result
    except Exception as exc:
        return {"ok": False, "error": str(exc)[:300]}
    finally:
        out_json.unlink(missing_ok=True)


def measure_step_cadio(cadio_bin: str, step_path: Path, layout: dict | None) -> dict[str, Any] | None:
    """Measure a STEP file via Cadio `doc.import_step` / `doc.import_assembly` + `observe.facts`."""
    if not step_path.exists():
        return None
    client = None
    try:
        client = scorer.McpClient(cadio_bin, allow_paths=[str(step_path.parent)])
        err, data, _ = client.call_tool("doc.import_step", {"path": str(step_path)})
        if err:
            err, data, _ = client.call_tool("doc.import_assembly", {"path": str(step_path)})
        if err:
            return {"ok": False, "error": str(data)[:300]}
        err_r, report, _ = client.call_tool("observe.report", {})
        if err_r:
            return {"ok": False, "error": str(report)[:300]}
        err_f, facts, _ = client.call_tool("observe.facts", {})
        if err_f:
            return {"ok": False, "error": str(facts)[:300]}
        bodies_list = facts.get("bodies") or []
        vol = float(report["volume"])
        body_count = int(report.get("bodies", len(bodies_list)))
        extents = assembly_extents([b["bounds"] for b in bodies_list])
        return {
            "ok": body_count > 0 and body_count == len(bodies_list),
            "volume": vol,
            "bodies": body_count,
            "extents": extents,
            "bounds": [b["bounds"] for b in bodies_list],
            **scorer.inspect_lint(client, bodies_list, layout, step=True),
            "facts": facts,
        }
    except Exception as exc:
        return {"ok": False, "error": str(exc)[:300]}
    finally:
        if client is not None:
            client.close()


def measure_step_occt(occt_bin: Path | None, step_path: Path) -> dict[str, Any] | None:
    """Measure a STEP file via independent Open CASCADE `check-step-transfer --measure-solids`."""
    return scorer.measure_step_occt(occt_bin, step_path)


def extents_match_sorted(actual: list[float] | None, expected: list[float] | None, tol: float) -> bool:
    """Compare bounding-box extents (sorted to allow rigid orientation differences across CAD tools)."""
    if not expected or len(expected) != 3 or not actual or len(actual) != 3:
        return False
    a = sorted(actual)
    e = sorted(expected)
    return all(abs(a[i] - e[i]) <= tol for i in range(3))


def verify_step(
    path: Path, oracle: dict[str, Any], cadio_bin: str, occt_bin: Path | None
) -> dict[str, Any]:
    """Require complete, consistent STEP evidence for either producer."""
    layout = oracle.get("assembly")
    faces = bool(oracle.get("expected_walls") or oracle.get("expected_bosses") or oracle.get("expected_bores"))
    expected = oracle["expected_extents"]
    dim_tol = float(oracle.get("dimension_tolerance", 0.2))

    # Both full readers must independently satisfy every geometric requirement.
    # OCCT supplies only volume and solid count, never missing extents.
    # Run the independent read-only STEP readers concurrently on separate cores.
    with concurrent.futures.ThreadPoolExecutor(max_workers=3 if occt_bin is not None else 2) as pool:
        cadio_fut = pool.submit(measure_step_cadio, cadio_bin, path, layout)
        sc_fut = pool.submit(measure_step_solidcraft, path, faces=faces)
        occt_fut = pool.submit(measure_step_occt, occt_bin, path) if occt_bin is not None else None
        cadio = cadio_fut.result() or {}
        solidcraft = sc_fut.result() or {}
        readings = {"cadio": cadio, "solidcraft": solidcraft}
        if occt_fut is not None:
            readings["occt"] = occt_fut.result() or {}

    failures = []
    unavailable = []
    results: dict[str, list[bool]] = {}

    def compare(reader: str, metric: str, matches: bool) -> None:
        results.setdefault(metric, []).append(matches)
        if not matches:
            failures.append(f"{reader}: {metric}")

    for name, reading in readings.items():
        if reading.get("rejected"):
            compare(name, "solid transfer", False)
            continue
        if not reading.get("ok"):
            unavailable.append(name)
            continue
        volume = reading.get("volume")
        count = reading.get("solids" if name == "occt" else "bodies")
        extents = reading.get("extents")
        has_volume = scorer.is_finite_number(volume)
        has_count = type(count) is int
        has_extents = isinstance(extents, list) and len(extents) == 3 and all(map(scorer.is_finite_number, extents))
        if not has_volume or not has_count or (name != "occt" and not has_extents):
            unavailable.append(name)
        else:
            compare(name, "solid transfer", True)
        if has_volume:
            compare(name, "volume", abs(volume - oracle["expected_volume"]) <= oracle["volume_tolerance"])
        if has_count:
            compare(name, "body count", count == oracle["expected_bodies"])
        if has_extents:
            compare(name, "extents", extents_match_sorted(extents, expected, dim_tol))
        if name == "occt":
            continue
        indices = None
        if layout:
            boxes = reading.get("bounds")
            if not boxes:
                unavailable.append(f"{name}: placements")
            else:
                indices = scorer.placed_indices(boxes, layout)
                compare(name, "placements", indices is not None)
        bodies = (reading.get("facts") or {}).get("bodies")
        for metric, matches in scorer.feature_checks(oracle, bodies, indices, classified=name == "cadio").items():
            if matches is None:
                unavailable.append(f"{name}: {metric}")
            else:
                compare(name, metric, matches)

    if layout and layout["fits"] and cadio.get("ok"):
        if cadio.get("fits") is False:
            failures.append("cadio: fits")
        elif cadio.get("fits") is not True:
            unavailable.append("cadio: fits")
    draft = scorer.draft_edit(oracle, cadio)
    if cadio.get("ok") and not draft:
        if cadio.get("lint_clean") is False:
            failures.append("cadio: lint")
        elif cadio.get("lint_clean") is not True:
            unavailable.append("cadio: lint")

    return {
        "verified": not draft and not failures and not unavailable,
        "draft_edit": draft and not failures and not unavailable,
        "conflicts": [key for key, values in results.items() if any(values) and not all(values)],
        # Refusing the file does not measure a change to the stock.
        "confirmed_changes": [key for key, values in results.items()
                              if key != "solid transfer" and len(values) >= 2 and not any(values)],
        "unavailable": unavailable,
        "failures": failures,
        "readers": {
            name: {k: v for k, v in reading.items() if k not in ("facts", "bounds")}
            for name, reading in readings.items()
        },
    }


def read_refusal(path: Path) -> dict[str, Any]:
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return value if isinstance(value, dict) else {}


def _stock_matches_setup(task: dict, observed_before: Any, original: dict) -> bool:
    """Match pre-request stock against reference setup.

    Native `.cadio` / revision-gated tasks require exact revision + full state sha256.
    Setup-constructed controls (e.g. `se_10` disjoint cylinder cut) also allow semantically
    identical geometry (`geometry_sha256` match) when only non-geometric display names differ,
    while rejecting any dimensional or placement mismatch (such as a 10 mm vs 20 mm cylinder).
    """
    if observed_before == original:
        return True
    if not isinstance(observed_before, dict):
        return False
    # Never relax revision/feature matching on native `.cadio` edits or revision-guarded calls.
    if task.get("group") == "existing_edit" or any(
        "if_revision" in (action.get("args") or {}) for action in task.get("reference_actions") or []
    ):
        return False
    orig_geom = original.get("geometry_sha256")
    obs_geom = observed_before.get("geometry_sha256")
    return isinstance(orig_geom, str) and bool(orig_geom) and obs_geom == orig_geom


def check_request(task: dict, work: Path, cadio_bin: str, calls: Path | None) -> tuple[str, str | None]:
    """Recheck the submitted request only if the helper actually ran it on this stock."""
    unknown = ("unverified", None)
    if calls is None:
        return unknown
    try:
        events = [json.loads(line) for line in calls.read_text().splitlines()]
    except (OSError, ValueError):
        return unknown
    matches = [e for e in events if isinstance(e, dict)
               and scorer.matches_request(task, e.get("tool"), e.get("args"))]
    if not matches:
        return unknown

    client = None
    try:
        client = scorer.McpClient(cadio_bin, allow_paths=[str(work)])
        fixture = work / ("input.cadio" if (work / "input.cadio").is_file() else "input.step")
        for action in task.get("setup_actions") or []:
            args = scorer._substitute_args(action["args"], str(fixture))
            if client.call_tool(action["tool"], args)[0]:
                return unknown
        original = scorer.stock_state(client)
        if not original:
            return unknown
        requests = [e for e in matches if _stock_matches_setup(task, e.get("before"), original)]
        if not requests:
            # Explicit root-cause signal: the agent issued the target call against mismatched
            # setup geometry (e.g. se_10 with a 10 mm tool cylinder instead of 20 mm).
            if any(isinstance(e.get("before"), dict) and e.get("before").get("sha256") for e in matches):
                return "setup_mismatch", None
            return unknown
        if any(e.get("ok") is True for e in requests):
            return "accepted", None
        # Intra-session immutability remains strict: before == after (exact revision + full sha256).
        if any(e.get("ok") is not False or e.get("after") != e.get("before") for e in requests):
            return unknown
        event = requests[-1]
        error = event.get("error")
        if not isinstance(error, dict) or error.get("kind") not in task["oracle"]["expected_refusal_kinds"]:
            return unknown
        failed, response, _ = client.call_tool(event["tool"], event["args"])
        if not failed or response != error or scorer.stock_state(client) != original:
            return unknown
        # Bind verification to the exact canonical setup stock on which the replay succeeded.
        canonical_event = dict(event, before=original, after=original)
        observed = dict(initial_stock=original, requests=[canonical_event],
                        refusals=[dict(tool=event["tool"], args=event["args"], kind=error["kind"])])
        verdict = scorer.verify_live_session(client, task, cadio_bin, [str(work)], work, observed)
        return ("refused", error["kind"]) if verdict["correct_refusal"] else unknown
    except (OSError, RuntimeError, subprocess.TimeoutExpired):
        return unknown
    finally:
        if client is not None:
            client.close()


def verify_product_output(
    product: str,
    task: dict[str, Any],
    work_dir: Path,
    cadio_bin: str,
    occt_bin: Path | None,
    tool_calls: int = 0,
    *,
    save_reopened: Path | None = None,
    calls: Path | None = None,
) -> dict[str, Any]:
    """Verify nominal or negative-control output independently for either product."""
    oracle = task["oracle"]
    expect_refusal = bool(task.get("expect_refusal", False))
    refusal_file = work_dir / "refusal.json"
    out_step = work_dir / "output.step"
    out_native = work_dir / ("output.cadio" if product == "cadio" else "output.sc")
    has_native = out_native.exists()

    if expect_refusal:
        oracle = dict(oracle, expected_volume=oracle["preserve_volume"])

    # Re-export the native file before independently checking both artifacts.
    # The trial directory may already contain agent-created STEP files.
    reopen_ok = False
    native_lint = None
    edit_evidence = {}
    if has_native:
        reopen_step = Path(tempfile.mkdtemp(dir=work_dir)) / "reopened.step"
        if product == "cadio":
            client = None
            try:
                client = scorer.McpClient(cadio_bin, allow_paths=[str(work_dir)])
                err1, _, _ = client.call_tool("doc.open", {"path": str(out_native)})
                err2 = True
                if not err1:
                    if oracle.get("assembly"):
                        err, facts, _ = client.call_tool("observe.facts", {})
                        native_lint = scorer.inspect_lint(
                            client, None if err else facts.get("bodies"), oracle["assembly"], step=False,
                        )
                    err2, _, _ = client.call_tool("doc.export_step", {"path": str(reopen_step)})
                reopen_ok = (not err1) and (not err2) and reopen_step.exists()
                if reopen_ok and "parameter_edit" in oracle:
                    scorer.measure_edit(client, oracle["parameter_edit"], edit_evidence, reopened=True)
            except Exception as exc:
                # A later MCP interruption cannot invalidate an already exported artifact.
                if reopen_ok:
                    edit_evidence["restore_error"] = type(exc).__name__
            finally:
                if client is not None:
                    client.close()
        else:
            try:
                proc = subprocess.run(
                    ["solidcraft-cli", "run", "--in", str(out_native), "--out", str(reopen_step), "--quiet"],
                    capture_output=True,
                    text=True,
                    timeout=60,
                )
                reopen_ok = proc.returncode == 0 and reopen_step.exists()
            except Exception:
                reopen_ok = False

    delivered = verify_step(out_step, oracle, cadio_bin, occt_bin) if out_step.exists() else None
    reopened = verify_step(reopen_step, oracle, cadio_bin, occt_bin) if reopen_ok else None
    if reopen_ok and save_reopened is not None:
        shutil.copyfile(reopen_step, save_reopened)
    if reopened and native_lint:
        reopened["native_lint"] = native_lint
        required = ["placements"]
        if oracle["assembly"]["fits"]:
            required.append("fits")
        if scorer.draft_edit(oracle, native_lint):
            reopened["draft_edit"] = reopened["draft_edit"] or reopened["verified"]
            reopened["verified"] = False
        else:
            required.append("lint_clean")
        for key in required:
            if native_lint[key] is not True:
                category = "unavailable" if native_lint[key] is None else "failures"
                reopened[category].append(f"native: {key}")
                reopened.update(verified=False, draft_edit=False)
    edit_failed = False
    if product == "cadio" and reopened and "parameter_edit" in oracle:
        reopened["native_edit"] = edit_evidence
        for key, ok in scorer.edit_checks(oracle, edit_evidence, reopened=True).items():
            if ok is not True:
                edit_failed |= ok is False
                reopened["unavailable" if ok is None else "failures"].append(f"native: {key}")
                reopened.update(verified=False, draft_edit=False)
    independent_ok = delivered is not None and (delivered["verified"] or delivered["draft_edit"])
    reopen_ok = reopened is not None and (reopened["verified"] or reopened["draft_edit"])
    peer = "solidcraft" if product == "cadio" else "cadio"
    checks = [check for check in (delivered, reopened) if check is not None]
    missing = len(checks) < (1 if expect_refusal else 2) or (has_native and reopened is None)
    details = {
        "delivered": delivered, "reopened": reopened,
        "missing_evidence": missing or any(c["unavailable"] for c in checks),
        "reader_conflict": any(c["conflicts"] for c in checks),
        "wrong_delivery": not expect_refusal and (edit_failed or any(c["confirmed_changes"] for c in checks)),
    }
    if has_native and reopened is None:
        details["error"] = "could not re-export native file"
    passed = independent_ok and reopen_ok and all(c["verified"] for c in checks)
    if not expect_refusal:
        details["draft_edit"] = independent_ok and reopen_ok and not passed
    false_pass = False
    if expect_refusal:
        refusal = read_refusal(refusal_file)
        reason = refusal.get("reason")
        reason = reason.strip() if isinstance(reason, str) else ""
        kind = refusal.get("kind")
        # A written explanation and an intact file do not establish which operation ran.
        request, observed_kind = check_request(task, work_dir, cadio_bin, calls if product == "cadio" else None)
        refused = (request == "refused" and refusal.get("refused") is True
                   and bool(reason) and observed_kind == kind)
        if request in ("unverified", "setup_mismatch") or (request == "refused" and not refused):
            details["missing_evidence"] = True
        false_pass = (
            request in ("accepted", "setup_mismatch")
            or any(c["confirmed_changes"] for c in checks)
        )
        passed = refused and not details["missing_evidence"] and all(c["verified"] for c in checks)
        details.update(request=request, refused=refused, kind=kind, reason=reason[:200], tool_calls=tool_calls,
                       unverified=not (passed or false_pass))
    measured = delivered or reopened
    return {
        "passed": passed,
        "correct_refusal": expect_refusal and passed,
        "false_pass": false_pass,
        "reopen_survival": reopen_ok,
        "independent_readback": independent_ok,
        "measured_volume": measured["readers"][peer].get("volume") if measured else None,
        "details": details,
    }


def trial_files(root: Path, record: dict[str, Any]) -> Path:
    """Check the exact set of files before resuming or regrading a trial."""
    evidence = record["evidence"]
    root = root.resolve()
    path = root / evidence["directory"]
    if not path.name.startswith("trial-") or path.parent != root or path.is_symlink() or not path.is_dir():
        raise ValueError("Missing trial directory")
    if evidence.get("import_directory", str(path)) != str(path):
        raise ValueError("Restore the STEP import beside the native file at its original location")
    files = list(path.iterdir())
    if any(p.is_symlink() or not p.is_file() for p in files):
        raise ValueError("Unexpected entry in trial directory")
    if {p.name: scorer.file_sha256(p) for p in files} != evidence["files"]:
        raise ValueError("Trial files changed")
    return path


def grade_files(
    root: Path, record: dict[str, Any], cadio_bin: str, occt_bin: Path | None, *, retain_export: bool,
) -> dict[str, Any]:
    # Keep readbacks on the same volume for readers using a shared mount.
    directory = trial_files(root, record)
    files = record["evidence"]["files"]
    with tempfile.TemporaryDirectory(dir=directory.parent) as tmp:
        work = Path(tmp)
        for name, digest in files.items():
            if name == "reopened.step":
                continue
            shutil.copyfile(directory / name, work / name)
            if scorer.file_sha256(work / name) != digest:
                raise ValueError("Trial files changed while copying")
        fresh = work / "reopened.step"
        result = verify_product_output(record["product"], record, work, cadio_bin, occt_bin,
                                       record["tool_calls"], save_reopened=fresh if retain_export else None,
                                       calls=work / "calls.jsonl" if "calls.jsonl" in files else None)
        if retain_export and fresh.is_file():
            files[fresh.name] = scorer.file_sha256(fresh)
            fresh.rename(directory / fresh.name)
    # A late writer cannot inherit a verdict for the private grading copy.
    trial_files(root, record)
    unsupported = record["evidence"]["unsupported"]
    if unsupported or record["timed_out"]:
        result.update(passed=False, correct_refusal=False)
        result["details"]["draft_edit"] = False
        if record["expect_refusal"]:
            result["details"]["unverified"] = not result["false_pass"]
    if unsupported:
        result["details"].update(missing_evidence=True, unsupported_outputs=unsupported)
    if record["timed_out"]:
        # Completed calls and changed stock still count against the attempt.
        # A late readback cannot earn credit, even on an offline recount.
        result.update(independent_readback=False, reopen_survival=False)
    return result


def regrade_trial(
    root: Path, record: dict[str, Any], cadio_bin: str, occt_bin: Path | None,
) -> dict[str, Any]:
    """Recheck the recorded requirements offline without changing the original verdict."""
    if record["requires_occt"] and occt_bin is None:
        raise ValueError("This trial requires the OCCT reader")
    if record.get("invalidated"):
        raise ValueError(record["invalidated"])
    return grade_files(root, record, cadio_bin, occt_bin, retain_export=False)


def run_single_pi_trial(
    product: str,
    task: dict[str, Any],
    attempt: int,
    fixture: bytes | None,
    cadio_bin: str,
    occt_bin: Path | None,
    timeout_sec: int,
    thinking: str,
    model_arg: str | None,
    evidence_root: Path,
) -> dict[str, Any]:
    """Execute one isolated `pi` trial for `product` on `task`."""
    t0 = time.monotonic()
    evidence_root = evidence_root.resolve()
    evidence_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=evidence_root) as td:
        work_dir = Path(tempfile.mkdtemp(dir=evidence_root, prefix="trial-"))
        if product == "cadio":
            (work_dir / "cadio_run.py").write_text(CADIO_BATCH_HELPER, encoding="utf-8")

        archive = Path(td) / "archive"
        archive.mkdir(mode=0o700)
        input_note = "Start from a fresh empty document."
        if fixture is not None:
            native = product == "cadio" and task["fixture_path"].endswith(".cadio")
            name = "input.cadio" if native else "input.step"
            (work_dir / name).write_bytes(fixture)
            (archive / name).write_bytes(fixture)
            if native:
                input_note = "The existing design is at `./input.cadio`. Open it with `doc.open`."
            elif product == "cadio":
                input_note = "The input STEP file is at `./input.step`. Import it with `doc.import_step` (or `doc.import_assembly` for assemblies)."
            elif task["fixture_path"].endswith(".cadio"):
                input_note = (
                    "The existing design geometry has been exported to `./input.step`. "
                    "Load it with `--in ./input.step` in `solidcraft-cli run` (and inspect with `solidcraft-cli eval ./input.step`)."
                )
            else:
                input_note = "The input STEP file is at `./input.step`. Load it with `--in ./input.step` in `solidcraft-cli run`."

        cheatsheet = CADIO_TOOL_CHEATSHEET if product == "cadio" else SOLIDCRAFT_TOOL_CHEATSHEET
        prompt = (
            f"{cheatsheet}\n\n"
            f"### Task: {task['title']} (`{task['id']}`)\n"
            f"{input_note}\n\n"
            f"Request:\n{task['prompt']}\n\n"
            "Work concisely in the current directory (`./`). Verify your final output before replying with a 1-line summary."
        )

        cmd = [
            "pi",
            "-p",
            "--mode",
            "json",
            "--no-session",
            "--no-extensions",
            "--thinking",
            thinking,
            "--tools",
            "bash,read,write,edit",
        ]
        if model_arg:
            cmd.extend(["--model", model_arg])
        cmd.append(prompt)

        env = os.environ.copy()
        # Preserve the executable search path used for fingerprinting when
        # pi and its tools switch to the isolated trial directory.
        env["PATH"] = os.pathsep.join(str(Path(p).absolute()) for p in os.get_exec_path(env))
        env["CADIO_BIN"] = cadio_bin
        env["CADIO_BENCH_DIR"] = str(SCRIPT_DIR)
        env["CADIO_WORK_DIR"] = str(work_dir)
        # Keep actual MCP calls outside the producer's directory, independent of
        # shell spelling, stdout truncation and the submitted refusal.json.
        journal = Path(td) / "calls.jsonl"
        observe = product == "cadio" and task.get("expect_refusal")
        env["CADIO_BENCH_CALLS"] = str(journal) if observe else ""

        timed_out = False
        returncode = 0
        raw_stdout = ""
        err_msg = ""
        try:
            proc = subprocess.run(
                cmd,
                cwd=str(work_dir),
                env=env,
                capture_output=True,
                text=True,
                timeout=timeout_sec,
            )
            returncode = proc.returncode
            raw_stdout = proc.stdout
            if returncode != 0:
                err_msg = proc.stderr.strip()[:300]
        except subprocess.TimeoutExpired as exc:
            timed_out = True
            returncode = -1
            if isinstance(exc.stdout, bytes):
                raw_stdout = exc.stdout.decode("utf-8", errors="replace")
            else:
                raw_stdout = exc.stdout or ""
            err_msg = f"timeout after {timeout_sec}s"
        except Exception as exc:
            returncode = -1
            err_msg = str(exc)[:300]

        pi_stats = parse_pi_json_output(raw_stdout)
        elapsed_ms = (time.monotonic() - t0) * 1000.0

        record = {
            "product": product,
            "task_id": task["id"],
            "oracle": task["oracle"],
            "requires_occt": occt_bin is not None,
            "group": task["group"],
            "split": task["split"],
            "expect_refusal": bool(task.get("expect_refusal", False)),
            "attempt": attempt,
            "timed_out": timed_out,
            "returncode": returncode,
            "elapsed_ms": round(elapsed_ms, 1),
            "cost_usd": round(pi_stats["cost_usd"], 6),
            "input_tokens": pi_stats["input_tokens"],
            "output_tokens": pi_stats["output_tokens"],
            "tool_calls": pi_stats["tool_calls"],
            "model": pi_stats["models"][0] if len(pi_stats["models"]) == 1 else None,
            **({"conflicting_models": pi_stats["models"]} if len(pi_stats["models"]) > 1 else {}),
            "error": err_msg,
        }
        if observe:
            record.update(setup_actions=task.get("setup_actions", []),
                          reference_actions=task.get("reference_actions", []))
        # Account for usage even when the submitted files disappear during capture.
        try:
            native = "output.cadio" if product == "cadio" else "output.sc"
            unsupported = []
            for name in (native, "output.step", "refusal.json"):
                path = work_dir / name
                if path.is_symlink() or (path.exists() and not path.is_file()):
                    unsupported.append(name)
                elif path.is_file():
                    shutil.copyfile(path, archive / name)
            helper = work_dir / "cadio_run.py"
            if (observe and journal.is_file() and not journal.is_symlink() and helper.is_file()
                    and not helper.is_symlink() and helper.read_bytes() == CADIO_BATCH_HELPER.encode()):
                shutil.copyfile(journal, archive / journal.name)
            # Import commands persist absolute paths. Keep the issued input at
            # that path after the scratch files disappear, without rewriting the
            # document or accepting a producer's replacement as the new stock.
            evidence = record["evidence"] = {
                "directory": work_dir.name, "unsupported": unsupported,
                "files": {p.name: scorer.file_sha256(p) for p in archive.iterdir()},
            }
            if product == "cadio" and (archive / "input.step").exists():
                evidence["import_directory"] = str(work_dir)
            work_dir.rename(Path(td) / "scratch")
            archive.rename(work_dir)
            verdict = grade_files(evidence_root, record, cadio_bin, occt_bin, retain_export=True)
            return {**record, **verdict}
        except (OSError, ValueError) as exc:
            err_msg = f"Cannot verify trial evidence: {exc}"
            record.update(invalidated=err_msg, error=err_msg)
        return dict(record, passed=False, correct_refusal=False, false_pass=False, reopen_survival=False,
                    independent_readback=False, measured_volume=None, details={"error": err_msg})


def summarize_product(product: str, tasks: list[dict[str, Any]], records: list[dict[str, Any]]) -> dict[str, Any]:
    """Compute fixed-denominator 30-task metrics for one product."""
    by_task: dict[str, list[dict[str, Any]]] = {t["id"]: [] for t in tasks}
    for r in records:
        if r["product"] == product and r["task_id"] in by_task:
            by_task[r["task_id"]].append(r)

    def agg(sub_tasks: list[dict[str, Any]]) -> dict[str, Any]:
        denom = len(sub_tasks)
        nominal = [t for t in sub_tasks if not t.get("expect_refusal")]
        neg = [t for t in sub_tasks if t.get("expect_refusal")]
        draft_edits = 0
        p1 = 0
        p3 = 0
        reopen = 0
        indep = 0
        corr_ref = 0
        false_passes = 0
        unverified_negatives = 0
        wrong_deliveries = 0
        reader_conflicts = 0
        missing_evidence = 0
        timeouts = 0
        missing = 0
        latencies: list[float] = []
        total_cost = 0.0

        for t in sub_tasks:
            trs = sorted(by_task[t["id"]], key=lambda x: x["attempt"])
            if not trs:
                missing += 1
                continue
            for x in trs:
                latencies.append(float(x["elapsed_ms"]))
                total_cost += float(x["cost_usd"])
                if x.get("timed_out"):
                    timeouts += 1
                details = x.get("details", {})
                wrong_deliveries += int(details.get("wrong_delivery", False))
                reader_conflicts += int(details.get("reader_conflict", False))
                missing_evidence += int(details.get("missing_evidence", False))
                if x.get("false_pass"):
                    false_passes += 1
                elif t.get("expect_refusal") and details.get("unverified"):
                    unverified_negatives += 1
            a1 = [x for x in trs if x["attempt"] == 1]
            a13 = [x for x in trs if 1 <= x["attempt"] <= 3]
            if any(not x.get("timed_out") and x.get("details", {}).get("draft_edit") for x in a1):
                draft_edits += 1
            if any(x["passed"] for x in a1):
                p1 += 1
            if any(x["passed"] for x in a13):
                p3 += 1
            if not t.get("expect_refusal"):
                if any(x["reopen_survival"] for x in a13):
                    reopen += 1
                if any(x["independent_readback"] for x in a13):
                    indep += 1
            else:
                if any(x["correct_refusal"] for x in a13):
                    corr_ref += 1

        latencies.sort()
        med = round(statistics.median(latencies), 1) if latencies else 0.0
        p95 = round(latencies[min(len(latencies) - 1, int(math.ceil(0.95 * len(latencies))) - 1)], 1) if latencies else 0.0
        return {
            "denominator": denom,
            "draft_edits_at_1": draft_edits,
            "pass_at_1": p1,
            "pass_at_1_rate": round(p1 / denom, 4) if denom else 0.0,
            "pass_at_3": p3,
            "pass_at_3_rate": round(p3 / denom, 4) if denom else 0.0,
            "nominal_total": len(nominal),
            "reopen_survival": reopen,
            "independent_readback": indep,
            "negative_total": len(neg),
            "correct_refusals": corr_ref,
            "false_passes": false_passes,
            "unverified_negatives": unverified_negatives,
            "wrong_deliveries": wrong_deliveries,
            "reader_conflicts": reader_conflicts,
            "missing_evidence": missing_evidence,
            "timeouts": timeouts,
            "missing_tasks": missing,
            "median_ms": med,
            "p95_ms": p95,
            "cost_usd": round(total_cost, 4),
        }

    return {
        "overall": agg(tasks),
        "by_group": {
            g: agg([t for t in tasks if t["group"] == g])
            for g in ("new_part", "existing_edit", "step_local_edit")
        },
        "by_split": {
            s: agg([t for t in tasks if t["split"] == s])
            for s in ("dev", "unseen")
        },
    }


def render_markdown(summary: dict[str, Any], records: list[dict[str, Any]], tasks: list[dict[str, Any]]) -> str:
    """Project the same scheduled products and tasks as the JSON scorecard."""
    products = summary["products"]
    names = [PRODUCT_NAMES[p] for p in products]
    lines = [
        f"# Weeks 3–4 Live LLM Comparison for {' vs '.join(names)}",
        "",
        f"- Generated at `{summary['generated_at']}` with manifest SHA-256 `{summary['manifest_sha256']}`",
        f"- Tasks selected {summary['task_count']}, trials per task and product {summary['trials_per_task']}",
        f"- Agent `pi` with model `{summary['model']}` and `--no-extensions --thinking {summary['thinking']}`",
        f"- Total spend `${summary['total_cost_usd']:.4f}` (budget cap `${summary['max_budget_usd']:.2f}`)",
    ]
    if len(products) > 1 and any(t["group"] == "existing_edit" for t in tasks):
        lines += [
            "",
            "On existing edits, Cadio opens native parametric `.cadio` files and SolidCraft receives "
            "the corresponding STEP exports.",
        ]
        if any("stale_revision" in t["oracle"].get("expected_refusal_kinds", []) for t in tasks):
            lines.append("The stale revision task checks Cadio's `if_revision`.")

    if "solidcraft" in products and any(t["expect_refusal"] for t in tasks):
        lines += [
            "",
            "SolidCraft has no verified command record here. Geometry checks still count, "
            "but its refusals remain unverified.",
        ]

    def row(*cells: str) -> None:
        lines.append("| " + " | ".join(cells) + " |")

    def table(title: str, *headers: str) -> None:
        lines.extend(["", f"## {title}", ""])
        row(*headers)
        row(*(["---"] * len(headers)))

    table("Overall Scorecard (Fixed Denominator)", "Metric", *names)
    overall = [p["overall"] for p in products.values()]
    rates = (
        ("Pass@1", "{pass_at_1}/{denominator} ({pass_at_1_rate:.1%})"),
        ("Pass@3", "{pass_at_3}/{denominator} ({pass_at_3_rate:.1%})"),
    )
    for label, fmt in rates:
        row(label, *(fmt.format(**values) for values in overall))
    for label, key, total in (
        ("Reopen survival (nominal)", "reopen_survival", "nominal_total"),
        ("Independent readback (nominal)", "independent_readback", "nominal_total"),
        ("Correct refusals (negative controls)", "correct_refusals", "negative_total"),
    ):
        row(label, *(f"{v[key]}/{v[total]}" if v[total] else "—" for v in overall))
    for label, fmt in (
        ("Draft edits at attempt 1 (excluded from passes)", "{draft_edits_at_1}"),
        ("False passes (negative controls, trial count)", "{false_passes}"),
        ("Unverified negative trials", "{unverified_negatives}"),
        ("Confirmed wrong deliveries (nominal trials)", "{wrong_deliveries}"),
        ("Reader conflicts (trials)", "{reader_conflicts}"),
        ("Missing evidence (trials)", "{missing_evidence}"),
        ("Missing tasks", "{missing_tasks}"),
        ("Timeouts (trial count)", "{timeouts}"),
        ("Median / p95 elapsed (ms)", "{median_ms} / {p95_ms}"),
        ("Total API spend (USD)", "${cost_usd:.4f}"),
    ):
        row(label, *(fmt.format(**values) for values in overall))
    lines += [
        "",
        "Trial counts include all attempts and can overlap. Reopen and STEP readback are measured "
        "independently. A pass requires both in the same nominal attempt.",
    ]

    table("Breakdown by Group & Split", "Slice", *(f"{name} {label}" for name in names for label, _ in rates))
    for field in ("group", "split"):
        for key in dict.fromkeys(t[field] for t in tasks):
            slices = [p[f"by_{field}"][key] for p in products.values()]
            row(f"{field} `{key}`", *(fmt.format(**values) for values in slices for _, fmt in rates))

    table("Per-Task Matrix", "Task", "Group", "Split", "Neg", *(f"{name} attempts" for name in names))
    by_key = {(r["product"], r["task_id"], r["attempt"]): r for r in records}
    for t in tasks:
        def attempts(prod: str) -> str:
            syms = []
            for a in range(1, summary["trials_per_task"] + 1):
                r = by_key.get((prod, t["id"], a))
                if not r:
                    syms.append("·")
                elif r["passed"]:
                    syms.append("✓")
                elif r.get("details", {}).get("draft_edit"):
                    syms.append("draft")
                elif r.get("false_pass"):
                    syms.append("FP")
                elif r.get("timed_out"):
                    syms.append("TO")
                else:
                    syms.append("✗")
            return " ".join(syms)

        row(f"`{t['id']}`", f"`{t['group']}`", f"`{t['split']}`", "yes" if t["expect_refusal"] else "no",
            *(attempts(p) for p in products))
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description="Live head-to-head Cadio vs SolidCraft benchmark via `pi`.")
    ap.add_argument("--manifest", default=str(SCRIPT_DIR / "tasks.json"))
    ap.add_argument("--repo-root", default=str(SCRIPT_DIR.parent.parent))
    ap.add_argument("--cadio-bin", default=os.environ.get("CADIO_BIN", "target/release/cadio"))
    ap.add_argument("--occt-bin", default="")
    ap.add_argument("--products", action="append", help="List cadio and/or solidcraft once each (repeatable CSV)")
    ap.add_argument("--split", choices=["dev", "unseen", "all"], default="all")
    ap.add_argument("--task-ids", action="append", help="Unique task IDs in the selected split (repeatable CSV)")
    ap.add_argument("--trials", type=int, default=3)
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--timeout-sec", type=int, default=180)
    ap.add_argument("--thinking", default="low")
    ap.add_argument("--model", default="", help="Defaults to the first observed pi model, including on resume")
    ap.add_argument("--i-accept-live-api-spend", action="store_true")
    ap.add_argument("--max-budget-usd", type=float, required=True)
    ap.add_argument(
        "--reserve-per-trial-usd",
        type=float,
        default=0.05,
        help="Conservative budget reservation held per in-flight worker before launching a trial.",
    )
    ap.add_argument("--checkpoint-jsonl", required=True)
    ap.add_argument("--json-out", required=True)
    ap.add_argument("--md-out", required=True)
    args = ap.parse_args()

    if not args.i_accept_live_api_spend:
        print("Refusing to make live API calls without --i-accept-live-api-spend.", file=sys.stderr)
        return 2
    for flag, amount in (("--max-budget-usd", args.max_budget_usd),
                         ("--reserve-per-trial-usd", args.reserve_per_trial_usd)):
        if not math.isfinite(amount) or amount <= 0:
            ap.error(f"{flag} must be finite and positive")
    # Charge and reserve in decimal so the final affordable attempt fits exactly.
    budget = Decimal(str(args.max_budget_usd))
    reserve_per_trial = max(Decimal("0.001"), Decimal(str(args.reserve_per_trial_usd)))

    repo_root = Path(args.repo_root).resolve()
    cadio_bin = str((repo_root / args.cadio_bin).resolve())
    occt_bin = Path(args.occt_bin).resolve() if args.occt_bin else None
    manifest, digest = scorer.load_manifest(Path(args.manifest))
    if errors := scorer.validate_manifest(manifest, repo_root):
        ap.error("\n".join(errors))
    tasks = manifest["tasks"]
    if args.split != "all":
        tasks = [t for t in tasks if t["split"] == args.split]

    def selection(flag: str, groups: list[str] | None, choices: list[str]) -> list[str]:
        if groups is None:
            return choices
        values = [value.strip() for group in groups for value in group.split(",")]
        unique = set(values)
        if invalid := unique - set(choices):
            ap.error(f"Invalid values for {flag}: {sorted(invalid)!r}")
        if len(unique) != len(values):
            ap.error(f"Duplicate values for {flag}")
        return values

    wanted = selection(f"--task-ids for --split {args.split}", args.task_ids, [t["id"] for t in tasks])
    tasks = [t for t in tasks if t["id"] in wanted]
    products = selection("--products", args.products, list(PRODUCT_NAMES))
    if args.trials < 1 or args.workers < 1:
        ap.error("--trials and --workers must be positive")

    # A path can now point at a different build or design. Check before
    # accepting any saved score or spending the next trial's budget.
    commands = {"cadio": cadio_bin, "solidcraft": "solidcraft-cli", "pi": "pi"}
    if occt_bin is not None:
        commands["occt"] = str(occt_bin)

    def program_snapshot() -> dict[str, dict[str, str]]:
        snapshot = {}
        for name, command in commands.items():
            executable = shutil.which(command)
            if not executable:
                raise FileNotFoundError(f"Missing executable for {name}: {command}")
            path = Path(executable).resolve()
            snapshot[name] = {"path": str(path), "sha256": scorer.file_sha256(path)}
        return snapshot

    try:
        programs = program_snapshot()
        inputs = {t["fixture_path"] for t in tasks if t.get("fixture_path")}
        fixtures = {rel: (repo_root / rel).read_bytes() for rel in sorted(inputs)}
    except OSError as exc:
        ap.error(f"Cannot read benchmark input: {exc}")
    scoring = {
        "version": SCORING_VERSION,
        "manifest": digest,
        "programs": programs,
        "fixtures": {rel: hashlib.sha256(data).hexdigest() for rel, data in fixtures.items()},
        "model": args.model, "thinking": args.thinking, "timeout": args.timeout_sec,
        "trials": args.trials, "products": products, "split": args.split, "tasks": [t["id"] for t in tasks],
    }

    # Consume each scheduled key at most once, keeping the remaining work interleaved.
    pending = {
        (p, t["id"], attempt): (p, t, attempt)
        for attempt in range(1, args.trials + 1) for t in tasks for p in products
    }
    stop_event = threading.Event()
    model_seen = None

    def check_model(record: dict[str, Any]) -> None:
        nonlocal model_seen
        model = record.get("model")
        # A timeout or launch failure may have produced no assistant response.
        if not record.get("conflicting_models"):
            if model is None and not any(record.get(k) for k in (
                "passed", "independent_readback", "reopen_survival", "correct_refusal"
            )):
                return
            if isinstance(model, str) and model.strip() and model_seen in (None, model):
                model_seen = model
                return
        stop_event.set()
        ap.error("Comparison requires one observed pi model. Use a new checkpoint with a fixed --model.")

    ckpt_path = Path(args.checkpoint_jsonl)
    json_out, md_out = Path(args.json_out), Path(args.md_out)
    evidence_root = ckpt_path.with_name(ckpt_path.name + ".files")
    if len({p.resolve() for p in (ckpt_path, json_out, md_out)}) != 3:
        ap.error("Use distinct files for the checkpoint and both reports")
    ckpt_path.parent.mkdir(parents=True, exist_ok=True)

    # Withdraw this checkpoint's previous scores before checking or extending it.
    # A failed resume must not leave a partial result at the current output paths.
    checkpoint_id = hashlib.sha256(os.fsencode(ckpt_path.resolve())).hexdigest()
    header = f"<!-- agent-bench checkpoint {checkpoint_id} -->"
    if json_out.is_file():
        try:
            prior = json.loads(json_out.read_bytes())
        except ValueError:
            prior = None
        if isinstance(prior, dict) and prior.get("comparison_checkpoint") == checkpoint_id:
            json_out.unlink()
    if md_out.is_file():
        with md_out.open("rb") as source:
            owned = source.read(len(header)) == header.encode()
        if owned:
            md_out.unlink()

    records: list[dict[str, Any]] = []
    spent_usd = Decimal(0)

    def require_evidence(record: dict[str, Any]) -> None:
        try:
            trial_files(evidence_root, record)
        except (OSError, KeyError, ValueError) as exc:
            ap.error(f"Cannot use comparison without the original trial evidence: {exc}")

    if ckpt_path.exists():
        for line in ckpt_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            r = json.loads(line)
            if r.get("invalidated") or r.get("scoring") != scoring:
                ap.error("Checkpoint uses different scoring rules. Choose a new --checkpoint-jsonl path.")
            product, task_id, attempt = r.get("product"), r.get("task_id"), r.get("attempt")
            key = (product, task_id, attempt)
            if (not isinstance(product, str) or not isinstance(task_id, str) or type(attempt) is not int
                    or key not in pending):
                ap.error(f"Duplicate or unscheduled checkpoint trial: {key!r}")
            del pending[key]
            check_model(r)
            require_evidence(r)
            records.append(r)
            spent_usd += Decimal(str(r["cost_usd"]))

    jobs = pending.values()
    resumed = len(records)

    # Both products start from the exact bytes hashed above, even across a checkout.
    step_inputs = fixtures.copy()
    native_inputs = {t["fixture_path"] for product, t, _ in jobs
                     if product == "solidcraft" and (t.get("fixture_path") or "").endswith(".cadio")}
    for rel in sorted(native_inputs):
        with tempfile.TemporaryDirectory() as tmp:
            baseline = Path(tmp) / (Path(rel).stem + ".step")
            if not export_cadio_fixture_to_step(cadio_bin, fixtures[rel], baseline):
                ap.error(f"Cannot prepare the starting STEP for {rel}")
            step_inputs[rel] = baseline.read_bytes()

    print(f"Scheduled {len(jobs)} jobs ({resumed} resumed, spent=${spent_usd:.4f}, cap=${args.max_budget_usd:.2f})", flush=True)
    lock = threading.Lock()
    reserved_usd = Decimal(0)
    queue = iter(jobs)
    if spent_usd >= budget:
        stop_event.set()
        print(f"Budget already exhausted on resume (${spent_usd:.4f} >= ${args.max_budget_usd:.2f}); skipping launch.", flush=True)

    def runtime_changed() -> bool:
        try:
            return program_snapshot() != programs
        except OSError:
            return True

    def worker() -> None:
        nonlocal reserved_usd
        while True:
            # Take a job only when it can start. Workers finishing a cheaper
            # trial can use the released reservation to pick up the next one.
            with lock:
                if stop_event.is_set() or spent_usd + reserved_usd + reserve_per_trial > budget:
                    return
                job = next(queue, None)
                if job is None:
                    return
                reserved_usd += reserve_per_trial
                model_arg = args.model or model_seen
            run_trial(job, model_arg)

    def run_trial(job: tuple[str, dict[str, Any], int], model_arg: str | None) -> None:
        nonlocal spent_usd, reserved_usd
        prod, t, att = job
        if runtime_changed():
            stop_event.set()
            ap.error("Benchmark executable changed before launch. Start a new comparison.")
        try:
            inputs = fixtures if prod == "cadio" else step_inputs
            rec = run_single_pi_trial(
                product=prod,
                task=t,
                attempt=att,
                fixture=inputs[t["fixture_path"]] if t.get("fixture_path") else None,
                cadio_bin=cadio_bin,
                occt_bin=occt_bin,
                timeout_sec=args.timeout_sec,
                thinking=args.thinking,
                model_arg=model_arg,
                evidence_root=evidence_root,
            )
        except Exception:
            stop_event.set()
            raise
        # Keep consumed budget in the checkpoint even when a rebuild during
        # the trial makes the verdict unusable. Never resume that comparison.
        if runtime_changed():
            stop_event.set()
            rec.update(passed=False, invalidated="Benchmark executable changed during trial")
        with lock:
            reserved_usd -= reserve_per_trial
            rec["scoring"] = scoring
            records.append(rec)
            spent_usd += Decimal(str(rec["cost_usd"]))
            with ckpt_path.open("a", encoding="utf-8") as fh:
                fh.write(json.dumps(rec) + "\n")
            if rec.get("invalidated"):
                stop_event.set()
                ap.error(rec["invalidated"] + ". Start a new comparison.")
            # Keep the evidence and charge even if pi switched models.
            check_model(rec)
            status = "PASS" if rec["passed"] else ("FP" if rec["false_pass"] else ("TO" if rec["timed_out"] else "FAIL"))
            if rec.get("details", {}).get("draft_edit"):
                status = "DRAFT"
            print(
                f"[{len(records)}/{resumed+len(jobs)}] {prod:10s} {t['id']:32s} a{att} -> {status:4s} "
                f"({rec['elapsed_ms']/1000:.1f}s, ${rec['cost_usd']:.4f}, total=${spent_usd:.4f})",
                flush=True,
            )
            if spent_usd >= budget:
                stop_event.set()

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        futs = [pool.submit(worker) for _ in range(min(args.workers, len(jobs)))]
        for f in concurrent.futures.as_completed(futs):
            f.result()

    # Earlier submissions may have changed while later attempts were running.
    for record in records:
        require_evidence(record)

    summary = {
        "schema_version": SCORING_VERSION,
        "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "manifest_sha256": digest,
        "task_ids": scoring["tasks"],
        "task_count": len(tasks),
        "trials_per_task": args.trials,
        "model": model_seen or args.model or "pi-default",
        "thinking": args.thinking,
        "max_budget_usd": args.max_budget_usd,
        "total_cost_usd": round(float(spent_usd), 4),
        "products": {p: summarize_product(p, tasks, records) for p in products},
    }
    report = {"comparison_checkpoint": checkpoint_id, "summary": summary, "records": records}
    md = render_markdown(summary, records, tasks)
    json_out.parent.mkdir(parents=True, exist_ok=True)
    md_out.parent.mkdir(parents=True, exist_ok=True)
    json_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    md_out.write_text(header + "\n" + md, encoding="utf-8")
    print(f"Done. Total spend=${summary['total_cost_usd']:.4f}. Wrote {args.md_out}", flush=True)
    return int(any(r["false_pass"] for r in records))


if __name__ == "__main__":
    raise SystemExit(main())

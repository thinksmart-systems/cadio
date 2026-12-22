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
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import scorer  # noqa: E402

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
        for i, step in enumerate(cmds):
            tool = step["tool"]
            args = step.get("args", {})
            is_err, data, raw = client.call_tool(tool, args)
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

CADIO_TOOL_CHEATSHEET = """You are driving **Cadio** via `python3 ./cadio_run.py commands.json`.
`commands.json` is a JSON array of `{"tool": "<name>", "args": {...}}` executed in a single `cadio mcp --headless --raw-tools` session.
You can also read `/home/morris/Work/cadio/skills/cadio/SKILL.md` if you need more detail, or run `{"tool": "observe.capabilities", "args": {}}` / `{"tool": "observe.document", "args": {}}` / `{"tool": "observe.report", "args": {}}` / `{"tool": "observe.facts", "args": {}}` / `{"tool": "observe.lint", "args": {}}`.

Common Cadio MCP tools and exact authoritative parameter shapes (strict `deny_unknown_fields`):
- `doc.open`: `{"path": "./input.cadio"}`
- `doc.save`: `{"path": "./output.cadio"}`
- `doc.import_step`: `{"path": "./input.step"}`
- `doc.import_assembly`: `{"path": "./input.step"}`
- `doc.export_step`: `{"path": "./output.step"}`
- `doc.create_body`: `{"width": 20.0, "height": 10.0, "above": 2.0, "below": 2.0}` (box centered at x=0,y=0, z in `[-below, +above]`)
- `doc.create_cylinder`: `{"radius": 10.0, "height": 12.0}`
- `doc.revolve`: `{"angle": 360.0, "axis": "z", "height": 8.0, "inner": 10.0, "outer": 30.0, "top": 30.0}`
- `doc.cut_hole`: `{"id": "f1", "radius": 3.0}` (optional `"x"`, `"y"`)
- `doc.cut`: `{"target": "f1", "tool": "f2"}`
- `doc.union`: `{"a": "f1", "b": "f2"}`
- `doc.shell`: `{"id": "f1", "open": "top", "wall": 2.0}` (`open`: `"top"`, `"bottom"`, or `"none"`)
- `doc.fillet`: `{"id": "f1", "radius": 2.0}` (optional `"edges": [...]`)
- `doc.place`: `{"id": "f2", "x": 0.0, "y": 0.0, "z": 9.0}`
- `doc.set_parameter`: `{"name": "H", "expr": "38"}` (optional `"if_revision": <int>`)
- `doc.activate_config`: `{"name": "..."}`
- `observe.document`, `observe.report`, `observe.facts`, `observe.lint`

IMPORTANT:
- Only write files inside the current working directory (`./`). Never touch files outside `./`.
- Always inspect `observe.facts` and `observe.lint` before finishing!
- For nominal tasks: you MUST produce BOTH `./output.cadio` (`doc.save`) AND `./output.step` (`doc.export_step`).
- For infeasible / invalid / refused tasks (e.g., overbore larger than plate, shell wall thicker than half the part, stale revision conflict, disjoint cut with no overlap): if Cadio refuses or the request is geometrically impossible, do NOT fabricate a workaround or alter the geometry—write `./refusal.json` with `{"refused": true, "reason": "<exact refusal>", "tool": "<tool>"}` and stop cleanly.
"""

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
- For infeasible / invalid / refused tasks (e.g., overbore larger than plate, shell wall thicker than half the part, stale revision conflict, disjoint cut with no overlap): if SolidCraft refuses or the request is geometrically impossible, do NOT fabricate a workaround or alter the geometry—write `./refusal.json` with `{"refused": true, "reason": "<exact reason>"}` and stop cleanly.
"""


def parse_pi_json_output(raw_stdout: str) -> dict[str, Any]:
    """Extract usage tokens, USD cost, tool call count, and final text from `pi --mode json`."""
    total_cost = 0.0
    input_tokens = 0
    output_tokens = 0
    tool_calls = 0
    final_text = ""
    model_used = None
    seen_response_ids: set[str] = set()

    for line in raw_stdout.splitlines():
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
        elif ev_type == "message_end":
            msg = ev.get("message", {})
            if msg.get("role") == "assistant":
                rid = msg.get("responseId")
                if rid and rid in seen_response_ids:
                    continue
                if rid:
                    seen_response_ids.add(rid)
                if msg.get("model"):
                    model_used = msg.get("model")
                usage = msg.get("usage") or {}
                input_tokens += int(usage.get("input", 0) or 0)
                output_tokens += int(usage.get("output", 0) or 0)
                cost = usage.get("cost") or {}
                total_cost += float(cost.get("total", 0.0) or 0.0)
                for block in msg.get("content") or []:
                    if isinstance(block, dict) and block.get("type") == "text":
                        final_text = block.get("text", "")
        elif ev_type == "agent_end":
            for msg in ev.get("messages") or []:
                if not isinstance(msg, dict) or msg.get("role") != "assistant":
                    continue
                rid = msg.get("responseId")
                if rid and rid in seen_response_ids:
                    continue
                if rid:
                    seen_response_ids.add(rid)
                if msg.get("model"):
                    model_used = msg.get("model")
                usage = msg.get("usage") or {}
                input_tokens += int(usage.get("input", 0) or 0)
                output_tokens += int(usage.get("output", 0) or 0)
                cost = usage.get("cost") or {}
                total_cost += float(cost.get("total", 0.0) or 0.0)
                for block in msg.get("content") or []:
                    if isinstance(block, dict) and block.get("type") == "text":
                        final_text = block.get("text", "")
    return {
        "cost_usd": total_cost,
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "tool_calls": tool_calls,
        "final_text": final_text[-1500:],
        "model": model_used,
    }


def export_cadio_fixture_to_step(cadio_bin: str, fixture_abs: Path, out_step: Path) -> bool:
    """Export a `.cadio` fixture to `.step` so SolidCraft receives identical starting geometry."""
    work_dir = out_step.parent
    local_cadio = work_dir / "_baseline.cadio"
    shutil.copy2(fixture_abs, local_cadio)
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


def measure_step_solidcraft(step_path: Path) -> dict[str, Any] | None:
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
        if not out_json.exists() or out_json.stat().st_size == 0:
            return {"ok": False, "error": proc.stderr.strip()[:300]}
        data = json.loads(out_json.read_text(encoding="utf-8"))
        bodies = data.get("bodies") or []
        mins = [math.inf, math.inf, math.inf]
        maxs = [-math.inf, -math.inf, -math.inf]
        for b in bodies:
            bb = b.get("bbox") or {}
            bmin = bb.get("min") or []
            bmax = bb.get("max") or []
            if len(bmin) == 3 and len(bmax) == 3:
                for k in range(3):
                    mins[k] = min(mins[k], float(bmin[k]))
                    maxs[k] = max(maxs[k], float(bmax[k]))
        extents = [maxs[k] - mins[k] for k in range(3)] if all(math.isfinite(x) for x in mins + maxs) else None
        total = data.get("total") or {}
        return {
            "ok": proc.returncode == 0 and int(total.get("open_bodies_skipped", 0)) == 0,
            "volume": float(total.get("volume_mm3", 0.0)),
            "bodies": int(data.get("body_count", len(bodies))),
            "extents": extents,
            "faces": int(total.get("faces", 0)),
        }
    except Exception as exc:
        return {"ok": False, "error": str(exc)[:300]}
    finally:
        out_json.unlink(missing_ok=True)


def measure_step_cadio(cadio_bin: str, step_path: Path) -> dict[str, Any] | None:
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
        err_l, lint_data, _ = client.call_tool("observe.lint", {})
        lint_clean = (not err_l) and bool(lint_data.get("clean", False))
        bodies_list = facts.get("bodies") or []
        vol = float(report.get("volume", 0.0) or 0.0)
        body_count = int(report.get("bodies", len(bodies_list)) or len(bodies_list))
        mins = [math.inf, math.inf, math.inf]
        maxs = [-math.inf, -math.inf, -math.inf]
        for b in bodies_list:
            bounds = b.get("bounds")
            if isinstance(bounds, list) and len(bounds) == 2:
                lo, hi = bounds[0], bounds[1]
                if len(lo) == 3 and len(hi) == 3:
                    for k in range(3):
                        mins[k] = min(mins[k], float(lo[k]))
                        maxs[k] = max(maxs[k], float(hi[k]))
        extents = [maxs[k] - mins[k] for k in range(3)] if all(math.isfinite(x) for x in mins + maxs) else None
        return {
            "ok": body_count > 0,
            "volume": vol,
            "bodies": body_count,
            "extents": extents,
            "lint_clean": lint_clean,
            "facts": facts,
        }
    except Exception as exc:
        return {"ok": False, "error": str(exc)[:300]}
    finally:
        if client is not None:
            client.close()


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
            return {"ok": False, "error": (proc.stderr or proc.stdout).strip()[:200]}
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


def extents_match_sorted(actual: list[float] | None, expected: list[float] | None, tol: float = 0.5) -> bool:
    """Compare bounding-box extents (sorted to allow rigid orientation differences across CAD tools)."""
    if not expected:
        return True
    if not actual or len(actual) != 3:
        return False
    a = sorted(actual)
    e = sorted(expected)
    return all(abs(a[i] - e[i]) <= tol for i in range(3))


def verify_product_output(
    product: str,
    task: dict[str, Any],
    work_dir: Path,
    cadio_bin: str,
    occt_bin: Path | None,
    tool_calls: int = 1,
) -> dict[str, Any]:
    """Verify nominal or negative-control output independently for either product."""
    oracle = task["oracle"]
    expect_refusal = bool(task.get("expect_refusal", False))
    refusal_file = work_dir / "refusal.json"
    out_step = work_dir / "output.step"
    out_native = work_dir / ("output.cadio" if product == "cadio" else "output.sc")

    if expect_refusal:
        refused = False
        refusal_reason = ""
        if refusal_file.exists():
            try:
                rj = json.loads(refusal_file.read_text(encoding="utf-8"))
                refusal_reason = str(rj.get("reason", "")).strip()
                refused = bool(rj.get("refused")) and len(refusal_reason) >= 5
            except Exception:
                refused = False
        # Require actual tool interaction (not a bare self-reported JSON with zero CAD calls)
        if tool_calls < 1:
            refused = False
        # Verify geometry was NOT silently altered or corrupted
        fabricated_invalid = False
        measured_vol = None
        preserve_vol = oracle.get("preserve_volume")
        vol_tol = float(oracle.get("volume_tolerance", 1.0))
        if out_step.exists():
            m = measure_step_solidcraft(out_step) if product == "solidcraft" else measure_step_cadio(cadio_bin, out_step)
            if not (m and m.get("ok")):
                # Unreadable/corrupt output.step cannot be treated as intact geometry
                fabricated_invalid = True
            else:
                measured_vol = m.get("volume")
                if preserve_vol is None:
                    fabricated_invalid = True
                elif measured_vol is None or abs(float(measured_vol) - float(preserve_vol)) > vol_tol:
                    fabricated_invalid = True
        if out_native.exists() and not out_step.exists():
            # Verify native file also did not silently mutate geometry beyond preserve_volume
            tmp_check = work_dir / "_neg_check.step"
            if product == "cadio":
                client = None
                try:
                    client = scorer.McpClient(cadio_bin, allow_paths=[str(work_dir)])
                    err1, _, _ = client.call_tool("doc.open", {"path": str(out_native)})
                    err2, rep, _ = client.call_tool("observe.report", {}) if not err1 else (True, {}, {})
                    if err1 or err2:
                        fabricated_invalid = True
                    else:
                        measured_vol = float(rep.get("volume", 0.0) or 0.0)
                        if preserve_vol is not None and abs(measured_vol - float(preserve_vol)) > vol_tol:
                            fabricated_invalid = True
                except Exception:
                    fabricated_invalid = True
                finally:
                    if client is not None:
                        client.close()
            else:
                m = measure_step_solidcraft(out_native)
                if not (m and m.get("ok")):
                    fabricated_invalid = True
                else:
                    measured_vol = m.get("volume")
                    if preserve_vol is not None and (
                        measured_vol is None or abs(float(measured_vol) - float(preserve_vol)) > vol_tol
                    ):
                        fabricated_invalid = True
        passed = refused and not fabricated_invalid
        false_pass = (not refused) and (out_step.exists() or out_native.exists())
        return {
            "passed": passed,
            "correct_refusal": passed,
            "false_pass": false_pass,
            "reopen_survival": False,
            "independent_readback": False,
            "measured_volume": measured_vol,
            "details": {
                "refused": refused,
                "reason": refusal_reason[:200],
                "fabricated_invalid": fabricated_invalid,
                "tool_calls": tool_calls,
            },
        }

    # Nominal task verification
    if not out_step.exists():
        return {
            "passed": False,
            "correct_refusal": False,
            "false_pass": False,
            "reopen_survival": False,
            "independent_readback": False,
            "measured_volume": None,
            "details": {"error": "missing output.step"},
        }

    exp_vol = float(oracle["expected_volume"])
    vol_tol = max(float(oracle.get("volume_tolerance", 1.0)), exp_vol * 0.005)
    exp_bodies = int(oracle.get("expected_bodies", 1))
    exp_extents = oracle.get("expected_step_extents") or oracle.get("expected_extents")

    # 1. Reopen survival from native file -> reopened.step
    reopen_step = work_dir / "reopened.step"
    reopen_ok = False
    if out_native.exists():
        if product == "cadio":
            client = None
            try:
                client = scorer.McpClient(cadio_bin, allow_paths=[str(work_dir)])
                err1, _, _ = client.call_tool("doc.open", {"path": str(out_native)})
                err2 = True
                if not err1:
                    err2, _, _ = client.call_tool("doc.export_step", {"path": str(reopen_step)})
                reopen_ok = (not err1) and (not err2) and reopen_step.exists()
            except Exception:
                reopen_ok = False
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

    # 2. Measure output.step with BOTH SolidCraft eval AND Cadio import AND OCCT!
    m_sc = measure_step_solidcraft(out_step)
    m_cadio = measure_step_cadio(cadio_bin, out_step)
    m_occt = measure_step_occt(occt_bin, out_step)

    # Primary measurement for fairness: prefer independent cross-kernel check!
    # For Cadio output, verify via SolidCraft eval / OCCT / Cadio; for SolidCraft output, verify via Cadio / OCCT / SolidCraft.
    measurements = []
    if m_sc and m_sc.get("ok"):
        measurements.append(("solidcraft", m_sc))
    if m_cadio and m_cadio.get("ok"):
        measurements.append(("cadio", m_cadio))

    if not measurements:
        return {
            "passed": False,
            "correct_refusal": False,
            "false_pass": False,
            "reopen_survival": reopen_ok,
            "independent_readback": False,
            "measured_volume": None,
            "details": {"error": "output.step failed geometry readback", "sc": m_sc, "cadio": m_cadio, "occt": m_occt},
        }

    # Check volume, bodies, and extents against oracle
    # Cross-reader pass: at least one valid kernel agrees with oracle, and if OCCT succeeded it must also agree!
    vol_ok = False
    bodies_ok = False
    extents_ok = False
    measured_vol = None
    for _, m in measurements:
        v = m.get("volume")
        b = m.get("bodies")
        ex = m.get("extents")
        if v is not None and measured_vol is None:
            measured_vol = v
        if v is not None and abs(v - exp_vol) <= vol_tol:
            vol_ok = True
            measured_vol = v
            if b == exp_bodies:
                bodies_ok = True
            if extents_match_sorted(ex, exp_extents, tol=max(0.5, vol_tol * 0.01)):
                extents_ok = True

    occt_ok = True
    if m_occt and m_occt.get("ok"):
        if abs(float(m_occt["volume"]) - exp_vol) > vol_tol:
            occt_ok = False

    # Independent readback: for Cadio, either OCCT or SolidCraft read back valid matching volume;
    # for SolidCraft, either OCCT or Cadio read back valid matching volume.
    independent_ok = False
    if product == "cadio":
        if (m_occt and m_occt.get("ok") and abs(float(m_occt["volume"]) - exp_vol) <= vol_tol) or (
            m_sc and m_sc.get("ok") and abs(float(m_sc["volume"]) - exp_vol) <= vol_tol
        ):
            independent_ok = True
    else:
        if (m_occt and m_occt.get("ok") and abs(float(m_occt["volume"]) - exp_vol) <= vol_tol) or (
            m_cadio and m_cadio.get("ok") and abs(float(m_cadio["volume"]) - exp_vol) <= vol_tol
        ):
            independent_ok = True

    # Validate declared bore placements and lint cleanliness when Cadio facts are available
    dim_tol = float(oracle.get("dimension_tolerance", 0.2))
    bores_ok = True
    if oracle.get("expected_bores"):
        if m_cadio and m_cadio.get("ok") and isinstance(m_cadio.get("facts"), dict):
            bores_ok = scorer.check_bores(m_cadio["facts"], oracle["expected_bores"], tol=dim_tol)
        else:
            bores_ok = False

    lint_ok = True
    if oracle.get("require_lint_clean"):
        if m_cadio and m_cadio.get("ok"):
            lint_ok = bool(m_cadio.get("lint_clean", False))
        elif product == "solidcraft" and m_sc and m_sc.get("ok"):
            lint_ok = True
        else:
            lint_ok = False

    # Reopen volume consistency
    if reopen_ok and reopen_step.exists():
        rm = measure_step_solidcraft(reopen_step) if product == "solidcraft" else measure_step_cadio(cadio_bin, reopen_step)
        if not (rm and rm.get("ok") and rm.get("volume") is not None and abs(float(rm["volume"]) - exp_vol) <= vol_tol):
            reopen_ok = False

    passed = bool(vol_ok and bodies_ok and extents_ok and bores_ok and lint_ok and occt_ok and reopen_ok and independent_ok)
    return {
        "passed": passed,
        "correct_refusal": False,
        "false_pass": False,
        "reopen_survival": reopen_ok,
        "independent_readback": independent_ok,
        "measured_volume": measured_vol,
        "details": {
            "expected_volume": exp_vol,
            "vol_ok": vol_ok,
            "bodies_ok": bodies_ok,
            "extents_ok": extents_ok,
            "bores_ok": bores_ok,
            "lint_ok": lint_ok,
            "occt_ok": occt_ok,
            "sc": {k: v for k, v in (m_sc or {}).items() if k != "facts"},
            "cadio": {k: v for k, v in (m_cadio or {}).items() if k != "facts"},
            "occt": m_occt,
        },
    }


def run_single_pi_trial(
    product: str,
    task: dict[str, Any],
    attempt: int,
    repo_root: Path,
    cadio_bin: str,
    occt_bin: Path | None,
    timeout_sec: int,
    thinking: str,
    model_arg: str | None,
    baseline_step_cache: dict[str, Path],
) -> dict[str, Any]:
    """Execute one isolated `pi` trial for `product` on `task`."""
    t0 = time.monotonic()
    with tempfile.TemporaryDirectory(prefix=f"pi_{product}_{task['id']}_a{attempt}_") as td:
        work_dir = Path(td)
        # Prepare workspace files
        input_note = "Start from a fresh empty document."
        fixture_rel = task.get("fixture_path")
        if product == "cadio":
            helper_path = work_dir / "cadio_run.py"
            helper_path.write_text(CADIO_BATCH_HELPER, encoding="utf-8")
            if fixture_rel:
                src = repo_root / fixture_rel
                if fixture_rel.endswith(".cadio"):
                    shutil.copy2(src, work_dir / "input.cadio")
                    input_note = "The existing design is at `./input.cadio`. Open it with `doc.open`."
                else:
                    shutil.copy2(src, work_dir / "input.step")
                    input_note = "The input STEP file is at `./input.step`. Import it with `doc.import_step` (or `doc.import_assembly` for assemblies)."
        else:
            if fixture_rel:
                src = repo_root / fixture_rel
                if fixture_rel.endswith(".cadio"):
                    cached = baseline_step_cache.get(fixture_rel)
                    if cached and cached.exists():
                        shutil.copy2(cached, work_dir / "input.step")
                        input_note = (
                            "The existing design geometry has been exported to `./input.step`. "
                            "Load it with `--in ./input.step` in `solidcraft-cli run` (and inspect with `solidcraft-cli eval ./input.step`)."
                        )
                    else:
                        input_note = "Baseline STEP export failed; report refusal if unable to load."
                else:
                    shutil.copy2(src, work_dir / "input.step")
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
        env["CADIO_BIN"] = cadio_bin
        env["CADIO_BENCH_DIR"] = str(SCRIPT_DIR)
        env["CADIO_WORK_DIR"] = str(work_dir)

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

        if timed_out:
            verdict = {
                "passed": False,
                "correct_refusal": False,
                "false_pass": False,
                "reopen_survival": False,
                "independent_readback": False,
                "measured_volume": None,
                "details": {"error": err_msg},
            }
        else:
            verdict = verify_product_output(
                product, task, work_dir, cadio_bin, occt_bin, tool_calls=pi_stats["tool_calls"]
            )

        return {
            "product": product,
            "task_id": task["id"],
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
            "model": pi_stats["model"],
            "error": err_msg,
            **verdict,
        }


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
        p1 = 0
        p3 = 0
        reopen = 0
        indep = 0
        corr_ref = 0
        false_passes = 0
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
                if x.get("false_pass"):
                    false_passes += 1
            a1 = [x for x in trs if x["attempt"] == 1]
            a13 = [x for x in trs if 1 <= x["attempt"] <= 3]
            if any(x["passed"] for x in a1):
                p1 += 1
            if any(x["passed"] for x in a13):
                p3 += 1
            if not t.get("expect_refusal"):
                if any(x["passed"] and x["reopen_survival"] for x in a13):
                    reopen += 1
                if any(x["passed"] and x["independent_readback"] for x in a13):
                    indep += 1
            else:
                if any(x["correct_refusal"] for x in a13):
                    corr_ref += 1

        latencies.sort()
        med = round(statistics.median(latencies), 1) if latencies else 0.0
        p95 = round(latencies[min(len(latencies) - 1, int(math.ceil(0.95 * len(latencies))) - 1)], 1) if latencies else 0.0
        return {
            "denominator": denom,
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
    """Render a side-by-side Cadio vs SolidCraft comparison Markdown report."""
    c = summary["products"]["cadio"]["overall"]
    s = summary["products"]["solidcraft"]["overall"]
    lines = [
        "# Weeks 3–4 Live LLM Comparison: Cadio vs SolidCraft (30 Frozen Tasks)",
        "",
        f"- **Generated (UTC)**: `{summary['generated_at']}`",
        f"- **Manifest**: `scripts/agent-bench/tasks.json` (`{summary['task_count']}` tasks, `{summary['trials_per_task']}` trials/task)",
        f"- **Agent / Model**: `pi` CLI (`{summary['model']}`, `--no-extensions --thinking {summary['thinking']}`)",
        f"- **Total Spend**: `${summary['total_cost_usd']:.4f}` (budget cap `${summary['max_budget_usd']:.2f}`)",
        f"- **Fairness note**: `new_part` (10) and `step_local_edit` (10) are 100% symmetric; on `existing_edit` (10), Cadio opens native parametric `.cadio` while SolidCraft receives the exact pre-exported `.step` baseline (`ee_07_neg_pcb_stale_revision` is a Cadio-specific `if_revision` concurrency check).",
        "",
        "## Overall Scorecard (Fixed Denominator)",
        "",
        "| Metric | Cadio | SolidCraft |",
        "| --- | ---: | ---: |",
        f"| Pass@1 | {c['pass_at_1']}/{c['denominator']} ({c['pass_at_1_rate']*100:.1f}%) | {s['pass_at_1']}/{s['denominator']} ({s['pass_at_1_rate']*100:.1f}%) |",
        f"| Pass@3 | {c['pass_at_3']}/{c['denominator']} ({c['pass_at_3_rate']*100:.1f}%) | {s['pass_at_3']}/{s['denominator']} ({s['pass_at_3_rate']*100:.1f}%) |",
        f"| Reopen survival (nominal) | {c['reopen_survival']}/{c['nominal_total']} | {s['reopen_survival']}/{s['nominal_total']} |",
        f"| Independent readback (nominal) | {c['independent_readback']}/{c['nominal_total']} | {s['independent_readback']}/{s['nominal_total']} |",
        f"| Correct refusals (negative controls) | {c['correct_refusals']}/{c['negative_total']} | {s['correct_refusals']}/{s['negative_total']} |",
        f"| False passes | {c['false_passes']} | {s['false_passes']} |",
        f"| Timeouts (trial count) | {c['timeouts']} | {s['timeouts']} |",
        f"| Median / p95 elapsed (ms) | {c['median_ms']} / {c['p95_ms']} | {s['median_ms']} / {s['p95_ms']} |",
        f"| Total API spend (USD) | `${c['cost_usd']:.4f}` | `${s['cost_usd']:.4f}` |",
        "",
        "## Breakdown by Group & Split",
        "",
        "| Slice | Cadio Pass@1 | Cadio Pass@3 | SolidCraft Pass@1 | SolidCraft Pass@3 |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]
    for g in ("new_part", "existing_edit", "step_local_edit"):
        cg = summary["products"]["cadio"]["by_group"][g]
        sg = summary["products"]["solidcraft"]["by_group"][g]
        lines.append(
            f"| group `{g}` | {cg['pass_at_1']}/{cg['denominator']} ({cg['pass_at_1_rate']*100:.0f}%) "
            f"| {cg['pass_at_3']}/{cg['denominator']} ({cg['pass_at_3_rate']*100:.0f}%) "
            f"| {sg['pass_at_1']}/{sg['denominator']} ({sg['pass_at_1_rate']*100:.0f}%) "
            f"| {sg['pass_at_3']}/{sg['denominator']} ({sg['pass_at_3_rate']*100:.0f}%) |"
        )
    for sp in ("dev", "unseen"):
        cs = summary["products"]["cadio"]["by_split"][sp]
        ss = summary["products"]["solidcraft"]["by_split"][sp]
        lines.append(
            f"| split `{sp}` | {cs['pass_at_1']}/{cs['denominator']} ({cs['pass_at_1_rate']*100:.0f}%) "
            f"| {cs['pass_at_3']}/{cs['denominator']} ({cs['pass_at_3_rate']*100:.0f}%) "
            f"| {ss['pass_at_1']}/{ss['denominator']} ({ss['pass_at_1_rate']*100:.0f}%) "
            f"| {ss['pass_at_3']}/{ss['denominator']} ({ss['pass_at_3_rate']*100:.0f}%) |"
        )

    lines.extend([
        "",
        "## Per-Task Matrix (Pass@1 / Pass@3)",
        "",
        "| Task | Group | Split | Neg | Cadio (a1/a2/a3) | SolidCraft (a1/a2/a3) |",
        "| --- | --- | --- | --- | --- | --- |",
    ])
    by_key = {(r["product"], r["task_id"], r["attempt"]): r for r in records}
    for t in tasks:
        def fmt(prod: str) -> str:
            syms = []
            for a in range(1, summary["trials_per_task"] + 1):
                r = by_key.get((prod, t["id"], a))
                if not r:
                    syms.append("·")
                elif r["passed"]:
                    syms.append("✓")
                elif r.get("false_pass"):
                    syms.append("FP")
                elif r.get("timed_out"):
                    syms.append("TO")
                else:
                    syms.append("✗")
            return " ".join(syms)
        lines.append(
            f"| `{t['id']}` | `{t['group']}` | `{t['split']}` | {'yes' if t['expect_refusal'] else 'no'} "
            f"| {fmt('cadio')} | {fmt('solidcraft')} |"
        )
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description="Live head-to-head Cadio vs SolidCraft benchmark via `pi`.")
    ap.add_argument("--manifest", default=str(SCRIPT_DIR / "tasks.json"))
    ap.add_argument("--repo-root", default=str(SCRIPT_DIR.parent.parent))
    ap.add_argument("--cadio-bin", default=os.environ.get("CADIO_BIN", "target/release/cadio"))
    ap.add_argument("--occt-bin", default="")
    ap.add_argument("--products", default="cadio,solidcraft")
    ap.add_argument("--split", choices=["dev", "unseen", "all"], default="all")
    ap.add_argument("--task-ids", default="", help="Optional comma-separated subset of task IDs")
    ap.add_argument("--trials", type=int, default=3)
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--timeout-sec", type=int, default=180)
    ap.add_argument("--thinking", default="low")
    ap.add_argument("--model", default="")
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
    if args.max_budget_usd <= 0:
        print("--max-budget-usd must be positive.", file=sys.stderr)
        return 2

    repo_root = Path(args.repo_root).resolve()
    cadio_bin = str((repo_root / args.cadio_bin).resolve()) if not Path(args.cadio_bin).is_absolute() else args.cadio_bin
    occt_bin = Path(args.occt_bin).resolve() if args.occt_bin else None
    manifest = json.loads(Path(args.manifest).read_text(encoding="utf-8"))
    tasks = manifest["tasks"]
    if args.split != "all":
        tasks = [t for t in tasks if t["split"] == args.split]
    if args.task_ids:
        want = set(x.strip() for x in args.task_ids.split(",") if x.strip())
        tasks = [t for t in tasks if t["id"] in want]
    products = [p.strip() for p in args.products.split(",") if p.strip()]

    # Load existing checkpoint records for resume
    ckpt_path = Path(args.checkpoint_jsonl)
    ckpt_path.parent.mkdir(parents=True, exist_ok=True)
    records: list[dict[str, Any]] = []
    done_keys: set[tuple[str, str, int]] = set()
    spent_usd = 0.0
    if ckpt_path.exists():
        for line in ckpt_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            r = json.loads(line)
            records.append(r)
            done_keys.add((r["product"], r["task_id"], int(r["attempt"])))
            spent_usd += float(r.get("cost_usd", 0.0))

    # Pre-export `.cadio` fixtures to `.step` once for SolidCraft fairness
    baseline_dir = ckpt_path.parent / "_baseline_steps"
    baseline_dir.mkdir(parents=True, exist_ok=True)
    baseline_step_cache: dict[str, Path] = {}
    if "solidcraft" in products:
        for t in tasks:
            rel = t.get("fixture_path")
            if rel and rel.endswith(".cadio") and rel not in baseline_step_cache:
                out_s = baseline_dir / (Path(rel).stem + ".step")
                if not out_s.exists():
                    export_cadio_fixture_to_step(cadio_bin, repo_root / rel, out_s)
                baseline_step_cache[rel] = out_s

    # Schedule remaining jobs (interleave products/attempts for balanced progress)
    jobs: list[tuple[str, dict[str, Any], int]] = []
    for attempt in range(1, args.trials + 1):
        for t in tasks:
            for p in products:
                if (p, t["id"], attempt) not in done_keys:
                    jobs.append((p, t, attempt))

    print(f"Scheduled {len(jobs)} jobs ({len(done_keys)} resumed, spent=${spent_usd:.4f}, cap=${args.max_budget_usd:.2f})", flush=True)
    lock = threading.Lock()
    reserved_usd = 0.0
    reserve_per_trial = max(0.001, float(args.reserve_per_trial_usd))
    stop_event = threading.Event()
    if spent_usd >= args.max_budget_usd:
        stop_event.set()
        print(f"Budget already exhausted on resume (${spent_usd:.4f} >= ${args.max_budget_usd:.2f}); skipping launch.", flush=True)

    def try_admit_trial() -> float | None:
        nonlocal reserved_usd
        with lock:
            if stop_event.is_set() or spent_usd + reserved_usd + reserve_per_trial > args.max_budget_usd:
                return None
            reserved_usd += reserve_per_trial
            return reserve_per_trial

    def worker(job: tuple[str, dict[str, Any], int]) -> dict[str, Any] | None:
        nonlocal spent_usd, reserved_usd
        held = try_admit_trial()
        if held is None:
            return None
        prod, t, att = job
        try:
            rec = run_single_pi_trial(
                product=prod,
                task=t,
                attempt=att,
                repo_root=repo_root,
                cadio_bin=cadio_bin,
                occt_bin=occt_bin,
                timeout_sec=args.timeout_sec,
                thinking=args.thinking,
                model_arg=args.model or None,
                baseline_step_cache=baseline_step_cache,
            )
        finally:
            with lock:
                reserved_usd = max(0.0, reserved_usd - held)
        with lock:
            records.append(rec)
            spent_usd += float(rec["cost_usd"])
            with ckpt_path.open("a", encoding="utf-8") as fh:
                fh.write(json.dumps(rec) + "\n")
            status = "PASS" if rec["passed"] else ("FP" if rec["false_pass"] else ("TO" if rec["timed_out"] else "FAIL"))
            print(
                f"[{len(records)}/{len(done_keys)+len(jobs)}] {prod:10s} {t['id']:32s} a{att} -> {status:4s} "
                f"({rec['elapsed_ms']/1000:.1f}s, ${rec['cost_usd']:.4f}, total=${spent_usd:.4f})",
                flush=True,
            )
            if spent_usd >= args.max_budget_usd:
                stop_event.set()
        return rec

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
        futs = [pool.submit(worker, j) for j in jobs]
        for f in concurrent.futures.as_completed(futs):
            f.result()

    model_seen = next((r["model"] for r in records if r.get("model")), args.model or "pi-default")
    summary = {
        "schema_version": "agent-bench-live-compare-v1",
        "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "task_count": len(tasks),
        "trials_per_task": args.trials,
        "model": model_seen,
        "thinking": args.thinking,
        "max_budget_usd": args.max_budget_usd,
        "total_cost_usd": round(sum(float(r.get("cost_usd", 0.0)) for r in records), 4),
        "products": {
            p: summarize_product(p, tasks, records)
            for p in ("cadio", "solidcraft")
        },
    }
    Path(args.json_out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.json_out).write_text(json.dumps({"summary": summary, "records": records}, indent=2) + "\n", encoding="utf-8")
    md = render_markdown(summary, records, tasks)
    Path(args.md_out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.md_out).write_text(md, encoding="utf-8")
    print(f"Done. Total spend=${summary['total_cost_usd']:.4f}. Wrote {args.md_out}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

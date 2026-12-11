#!/usr/bin/env python3
"""Independent end-to-end audit of the compiled `cadio` binary across:
  1. `cadio agent serve` + `cadio agent status/call/journal` + raw Unix socket boundary tests
  2. `cadio mcp --headless` and `cadio mcp` attached to live `cadio agent serve`
  3. `cadio run <plan.json>`, `cadio run <doc.cadio>`, and `cadio run <plan.json> --base <doc.cadio>`

Leaves `scripts/agent-demo.py` untouched. Uses `CADIO_BIN`, defaulting to
`$CARGO_TARGET_DIR/debug/cadio` (or `target/debug/cadio`).
"""

import base64
import json
import os
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def die(message: str) -> None:
    print(f"FAIL {message}", file=sys.stderr)
    sys.exit(1)


def resolve_binary() -> Path:
    explicit = os.environ.get("CADIO_BIN", "").strip()
    if explicit:
        binary = Path(explicit).resolve()
    else:
        target_dir = os.environ.get("CARGO_TARGET_DIR", "").strip()
        if target_dir:
            binary = (Path(target_dir) / "debug" / "cadio").resolve()
        else:
            binary = (ROOT / "target" / "debug" / "cadio").resolve()
    if not binary.is_file():
        die(f"compiled binary not found at {binary}; set CADIO_BIN or build cadio-app")
    return binary


def modeling_steps(export_dir: Path) -> list[tuple[str, dict]]:
    return [
        ("doc.create_body", {"width": 30.0, "height": 20.0, "below": 5.0, "above": 5.0}),
        ("doc.fillet", {"id": "f1", "radius": 1.5}),
        ("doc.cut_hole", {"id": "f1", "radius": 4.0}),
        ("doc.create_cylinder", {"radius": 5.0, "height": 10.0}),
        ("doc.undo", {}),
        ("doc.redo", {}),
        ("doc.delete_feature", {"id": "f2"}),
        ("observe.report", {}),
        ("observe.document", {}),
        ("observe.program", {}),
        ("view.capture", {"width": 160, "height": 120}),
        ("doc.save", {"path": str(export_dir / "part.cadio")}),
        ("doc.export_stl", {"id": "f1", "path": str(export_dir / "part.stl"), "binary": False}),
        ("doc.export_step", {"id": "f1", "path": str(export_dir / "part.step")}),
        ("doc.export_svg", {"id": "f1", "path": str(export_dir / "part.svg"), "view": "iso"}),
    ]


def normalize_export(res: dict) -> dict:
    out = dict(res)
    if "path" in out and isinstance(out["path"], str):
        out["path"] = Path(out["path"]).name
    return out


def raw_socket_exchange(sock_path: Path, lines: list[str]) -> list[dict]:
    answers = []
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
        s.settimeout(10.0)
        s.connect(str(sock_path))
        reader = s.makefile("r", encoding="utf-8")
        for line in lines:
            s.sendall((line + "\n").encode("utf-8"))
            resp_line = reader.readline()
            if not resp_line:
                break
            answers.append(json.loads(resp_line))
    return answers


def audit_agent_serve(binary: Path, scratch: Path) -> dict:
    work = scratch / "agent_serve"
    agent_dir = work / "agent"
    data_dir = work / "data"
    allowed_dir = work / "allowed"
    outside_dir = work / "outside"
    for d in (work, data_dir, allowed_dir, outside_dir):
        d.mkdir(parents=True, exist_ok=True)
    symlink_escape = allowed_dir / "escape"
    symlink_escape.symlink_to(outside_dir)

    env = dict(os.environ)
    env["CADIO_AGENT_DIR"] = str(agent_dir)
    env["CADIO_DATA_HOME"] = str(data_dir)

    server = subprocess.Popen(
        [str(binary), "agent", "serve"],
        cwd=work,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    sock_path = agent_dir / "agent.sock"
    token_path = agent_dir / "agent.token"
    try:
        for _ in range(600):
            if sock_path.exists() and token_path.exists():
                break
            if server.poll() is not None:
                out = server.stdout.read() if server.stdout else ""
                die(f"agent serve died prematurely: {out}")
            time.sleep(0.01)
        if not sock_path.exists() or not token_path.exists():
            die("agent serve socket/token did not appear")

        # Verify 0o600 permissions on socket & token
        for p in (sock_path, token_path):
            mode = stat.S_IMODE(p.stat().st_mode)
            if mode != 0o600:
                die(f"{p} has mode {oct(mode)}, expected 0o600")
        token = token_path.read_text().strip()

        # Verify `cadio agent status`
        st = subprocess.run(
            [str(binary), "agent", "status"],
            cwd=work, env=env, capture_output=True, text=True, check=True,
        )
        st_json = json.loads(st.stdout)
        if not st_json.get("listening"):
            die(f"agent status not listening: {st_json}")

        # Execute full modeling + inspection + export sequence via `cadio agent call`
        step_results = []
        for cmd_id, params in modeling_steps(allowed_dir):
            res = subprocess.run(
                [str(binary), "agent", "call", cmd_id, json.dumps(params)],
                cwd=allowed_dir, env=env, capture_output=True, text=True,
            )
            if res.returncode != 0:
                die(f"agent call {cmd_id} failed ({res.returncode}): {res.stdout} {res.stderr}")
            parsed = json.loads(res.stdout)
            if not parsed.get("ok"):
                die(f"agent call {cmd_id} returned ok=false: {parsed}")
            step_results.append(normalize_export(parsed["result"]))

        # Verify capture PNG bytes + dimensions
        cap = step_results[10]
        png = base64.b64decode(cap["data"])
        if png[:8] != b"\x89PNG\r\n\x1a\n":
            die("view.capture did not emit valid PNG")
        w, h = struct.unpack(">II", png[16:24])
        if (w, h) != (160, 120) or cap["mime"] != "image/png":
            die(f"unexpected capture dims {w}x{h} {cap['mime']}")

        # Verify artifacts on disk
        stl_bytes = (allowed_dir / "part.stl").read_bytes()
        step_bytes = (allowed_dir / "part.step").read_bytes()
        svg_bytes = (allowed_dir / "part.svg").read_bytes()
        cadio_bytes = (allowed_dir / "part.cadio").read_bytes()
        if not stl_bytes or b"solid cadio" not in stl_bytes:
            die("invalid part.stl")
        if b"ISO-10303-21" not in step_bytes:
            die("invalid part.step")
        if b"<svg" not in svg_bytes:
            die("invalid part.svg")
        if b"# cadio-document" not in cadio_bytes:
            die("invalid part.cadio")

        # Negative / boundary tests over raw socket:
        # 1. Wrong token
        bad_tok = raw_socket_exchange(
            sock_path,
            [json.dumps({"id": "observe.document", "params": {}, "token": "wrong"})],
        )
        if not bad_tok or bad_tok[0].get("ok") or bad_tok[0]["error"]["kind"] != "unauthorized":
            die(f"wrong token unexpected answer: {bad_tok}")

        # 2. Malformed JSON followed by valid call on same connection
        bad_then_ok = raw_socket_exchange(
            sock_path,
            [
                "{this is not json",
                json.dumps({"id": "observe.document", "params": {}, "token": token}),
            ],
        )
        if len(bad_then_ok) != 2 or bad_then_ok[0]["error"]["kind"] != "bad_request" or not bad_then_ok[1]["ok"]:
            die(f"bad json recovery failed: {bad_then_ok}")

        # 3. Oversized line (> 1 MiB)
        oversized = raw_socket_exchange(sock_path, ["x" * (1048576 + 32)])
        if not oversized or oversized[0]["error"]["kind"] != "too_large":
            die(f"oversized line unexpected answer: {oversized}")

        # 4. Stale if_revision, unknown command, invalid params, symlink escape, empty allow_paths
        current_rev = step_results[8]["revision"]
        refusals = raw_socket_exchange(
            sock_path,
            [
                json.dumps({
                    "id": "doc.create_body", "params": {}, "token": token,
                    "if_revision": current_rev - 1,
                }),
                json.dumps({"id": "doc.no_such_cmd", "params": {}, "token": token}),
                json.dumps({"id": "doc.create_body", "params": {"width": "bad_type"}, "token": token}),
                json.dumps({"id": "doc.create_body", "params": {"width": -5.0}, "token": token}),
                json.dumps({
                    "id": "doc.save",
                    "params": {"path": str(symlink_escape / "escaped.cadio")},
                    "token": token,
                    "allow_paths": [str(allowed_dir)],
                }),
                json.dumps({
                    "id": "doc.save",
                    "params": {"path": str(allowed_dir / "unscoped.cadio")},
                    "token": token,
                    "allow_paths": [],
                }),
            ],
        )
        expected_kinds = [
            "stale_revision",
            "unknown_command",
            "invalid_params",
            "refused",
            "path_refused",
            "path_refused",
        ]
        for ans, exp_kind in zip(refusals, expected_kinds):
            if ans.get("ok") or ans.get("error", {}).get("kind") != exp_kind:
                die(f"expected refusal {exp_kind}, got {ans}")
        if (outside_dir / "escaped.cadio").exists() or (allowed_dir / "unscoped.cadio").exists():
            die("refused doc.save wrote a file")

        # 5. agent.stop boundary + plan.run rollback on failure
        stop_seq = raw_socket_exchange(
            sock_path,
            [
                json.dumps({"id": "agent.stop", "params": {}, "token": token}),
                json.dumps({"id": "doc.create_body", "params": {}, "token": token}),
                json.dumps({
                    "id": "plan.run",
                    "params": {
                        "steps": [
                            {"id": "doc.create_body", "params": {"width": 10.0}},
                            {"id": "doc.nope", "params": {}},
                        ],
                        "if_revision": current_rev,
                    },
                    "token": token,
                }),
                json.dumps({"id": "observe.document", "params": {}, "token": token}),
            ],
        )
        if stop_seq[1]["error"]["kind"] != "stopped":
            die(f"agent.stop did not stop next command: {stop_seq[1]}")
        plan_rep = stop_seq[2]["result"]
        if plan_rep["ok"] or not plan_rep["rolled_back"]:
            die(f"plan.run failure should roll back: {plan_rep}")
        doc_after = stop_seq[3]["result"]
        doc_before = step_results[8]
        if (
            [f["id"] for f in doc_after["features"]] != [f["id"] for f in doc_before["features"]]
            or abs(doc_after["features"][0]["volume"] - doc_before["features"][0]["volume"]) > 1e-6
            or doc_after["undo_depth"] != doc_before["undo_depth"]
        ):
            die(f"document state drifted after refusals/rollback: before={doc_before}, after={doc_after}")

        # 6. Attach live `cadio mcp` (non-headless) to this running socket and query observe.report
        live_mcp_in = "\n".join([
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
            json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "observe.report", "arguments": {}}}),
        ]) + "\n"
        live_mcp = subprocess.run(
            [str(binary), "mcp"],
            cwd=allowed_dir, env=env, input=live_mcp_in, capture_output=True, text=True, check=True,
        )
        live_lines = [json.loads(l) for l in live_mcp.stdout.splitlines() if l.strip()]
        if len(live_lines) != 2 or live_lines[1]["result"]["isError"]:
            die(f"live mcp attached to agent serve failed: {live_lines}")
        if abs(live_lines[1]["result"]["structuredContent"]["volume"] - step_results[7]["volume"]) > 1e-6:
            die("live mcp observed different volume than agent serve")

        # 7. Verify `cadio agent journal`
        jres = subprocess.run(
            [str(binary), "agent", "journal"],
            cwd=work, env=env, capture_output=True, text=True, check=True,
        )
        journal_entries = json.loads(jres.stdout)["result"]["entries"]
        if len(journal_entries) < 20:
            die(f"expected >=20 journal entries, got {len(journal_entries)}")

        return {
            "steps": step_results,
            "stl": stl_bytes,
            "step": step_bytes,
            "svg": svg_bytes,
            "cadio": cadio_bytes,
        }
    finally:
        server.terminate()
        server.wait(timeout=10)


def audit_mcp_headless(binary: Path, scratch: Path) -> dict:
    work = scratch / "mcp_headless"
    data_dir = work / "data"
    allowed_dir = work / "allowed"
    for d in (work, data_dir, allowed_dir):
        d.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["CADIO_DATA_HOME"] = str(data_dir)

    messages = [
        json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
        json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json.dumps({"jsonrpc": "2.0", "id": 2, "method": "ping", "params": {}}),
        json.dumps({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}}),
        "not-valid-json",
        json.dumps({"jsonrpc": "2.0", "id": 4, "method": "unknown/method", "params": {}}),
        json.dumps({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "no.such.tool", "arguments": {}}}),
    ]
    steps = modeling_steps(allowed_dir)
    for idx, (cmd_id, params) in enumerate(steps):
        messages.append(json.dumps({
            "jsonrpc": "2.0",
            "id": 100 + idx,
            "method": "tools/call",
            "params": {"name": cmd_id, "arguments": params},
        }))
    # Add MCP refusal cases after steps: path_refused and stale if_revision
    messages.append(json.dumps({
        "jsonrpc": "2.0", "id": 900, "method": "tools/call",
        "params": {"name": "doc.save", "arguments": {"path": "/etc/cadio-mcp-audit-escape.cadio"}},
    }))
    messages.append(json.dumps({
        "jsonrpc": "2.0", "id": 901, "method": "tools/call",
        "params": {"name": "doc.create_body", "arguments": {"if_revision": 0}},
    }))

    proc = subprocess.run(
        [str(binary), "mcp", "--headless", "--allow", str(allowed_dir)],
        cwd=work, env=env, input="\n".join(messages) + "\n", capture_output=True, text=True, check=True,
    )
    answers = [json.loads(l) for l in proc.stdout.splitlines() if l.strip()]
    expected_answers = len(messages) - 1  # notification has no response
    if len(answers) != expected_answers:
        die(f"mcp answer count {len(answers)} != {expected_answers}")

    if answers[0]["result"]["serverInfo"]["name"] != "cadio":
        die(f"mcp initialize failed: {answers[0]}")
    if answers[1]["result"] != {}:
        die(f"mcp ping failed: {answers[1]}")
    tools = answers[2]["result"]["tools"]
    if len(tools) < 200:
        die(f"mcp tools/list too small: {len(tools)}")
    for t in tools:
        if not t.get("name") or not t.get("description") or not isinstance(t.get("inputSchema"), dict):
            die(f"mcp tool missing metadata: {t}")

    if answers[3]["error"]["code"] != -32700:
        die(f"mcp malformed json code != -32700: {answers[3]}")
    if answers[4]["error"]["code"] != -32601:
        die(f"mcp unknown method code != -32601: {answers[4]}")
    if answers[5]["error"]["code"] != -32602:
        die(f"mcp unknown tool code != -32602: {answers[5]}")

    step_results = []
    for idx in range(len(steps)):
        res = answers[6 + idx]["result"]
        if res.get("isError"):
            die(f"mcp step {steps[idx][0]} failed: {res}")
        step_results.append(normalize_export(res["structuredContent"]))

    ref_path = answers[6 + len(steps)]["result"]
    ref_rev = answers[7 + len(steps)]["result"]
    if not ref_path.get("isError") or ref_path["structuredContent"]["kind"] != "path_refused":
        die(f"mcp path_refused failed: {ref_path}")
    if not ref_rev.get("isError") or ref_rev["structuredContent"]["kind"] != "stale_revision":
        die(f"mcp stale_revision failed: {ref_rev}")

    return {
        "tool_count": len(tools),
        "steps": step_results,
        "stl": (allowed_dir / "part.stl").read_bytes(),
        "step": (allowed_dir / "part.step").read_bytes(),
        "svg": (allowed_dir / "part.svg").read_bytes(),
        "cadio": (allowed_dir / "part.cadio").read_bytes(),
    }


def audit_cli_run(binary: Path, scratch: Path) -> dict:
    work = scratch / "cli_run"
    data_dir = work / "data"
    allowed_dir = work / "allowed"
    for d in (work, data_dir, allowed_dir):
        d.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["CADIO_DATA_HOME"] = str(data_dir)

    steps = modeling_steps(allowed_dir)
    plan_file = work / "plan.json"
    plan_file.write_text(json.dumps({
        "steps": [{"id": cid, "params": params} for cid, params in steps],
        "allow_paths": [str(allowed_dir)],
    }))
    res = subprocess.run(
        [str(binary), "run", str(plan_file)],
        cwd=work, env=env, capture_output=True, text=True, check=True,
    )
    report = json.loads(res.stdout)
    if not report.get("ok"):
        die(f"cadio run failed: {report}")
    step_results = [normalize_export(s["result"]) for s in report["steps"]]

    # Failing plan exits 1 and rolls back
    bad_plan = work / "bad_plan.json"
    bad_plan.write_text(json.dumps({
        "steps": [
            {"id": "doc.create_body", "params": {}},
            {"id": "doc.nonexistent", "params": {}},
        ],
    }))
    bad_res = subprocess.run(
        [str(binary), "run", str(bad_plan)],
        cwd=work, env=env, capture_output=True, text=True,
    )
    if bad_res.returncode != 1:
        die(f"failing cadio run exited {bad_res.returncode}, expected 1")
    bad_report = json.loads(bad_res.stdout)
    if bad_report["ok"] or not bad_report["rolled_back"] or bad_report["failed_at"] != 1:
        die(f"bad cadio run report unexpected: {bad_report}")

    # Replay saved `.cadio` file and run `--base` patch diff
    saved_cadio = allowed_dir / "part.cadio"
    replay_res = subprocess.run(
        [str(binary), "run", str(saved_cadio)],
        cwd=work, env=env, capture_output=True, text=True, check=True,
    )
    replay_rep = json.loads(replay_res.stdout)
    if not replay_rep["ok"]:
        die(f"cadio run part.cadio failed: {replay_rep}")

    base_plan = work / "delta.json"
    base_plan.write_text(json.dumps({
        "steps": [{"id": "doc.create_body", "params": {"width": 10.0, "height": 10.0}}],
    }))
    patch_res = subprocess.run(
        [str(binary), "run", str(base_plan), "--base", str(saved_cadio)],
        cwd=work, env=env, capture_output=True, text=True, check=True,
    )
    patch_rep = json.loads(patch_res.stdout)
    if not patch_rep["ok"] or not patch_rep.get("diff") or not patch_rep.get("patch"):
        die(f"cadio run --base failed to emit diff/patch: {patch_rep}")

    return {
        "steps": step_results,
        "stl": (allowed_dir / "part.stl").read_bytes(),
        "step": (allowed_dir / "part.step").read_bytes(),
        "svg": (allowed_dir / "part.svg").read_bytes(),
        "cadio": saved_cadio.read_bytes(),
    }


def approx_equal(a, b, rel_tol: float = 1e-9) -> bool:
    if isinstance(a, bool) or isinstance(b, bool):
        return a is b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(float(a) - float(b)) <= rel_tol * max(1.0, abs(float(a)), abs(float(b)))
    if type(a) is not type(b):
        return False
    if isinstance(a, list):
        return len(a) == len(b) and all(approx_equal(x, y, rel_tol) for x, y in zip(a, b))
    if isinstance(a, dict):
        return a.keys() == b.keys() and all(approx_equal(a[k], b[k], rel_tol) for k in a)
    return a == b


def main() -> None:
    binary = resolve_binary()
    scratch = Path(tempfile.mkdtemp(prefix="cadio-e2e-audit."))
    try:
        r_serve = audit_agent_serve(binary, scratch)
        r_mcp = audit_mcp_headless(binary, scratch)
        r_run = audit_cli_run(binary, scratch)

        for name, other in (("mcp", r_mcp), ("run", r_run)):
            if len(other["steps"]) != len(r_serve["steps"]):
                die(f"{name} step count mismatch")
            for idx, (a, b) in enumerate(zip(other["steps"], r_serve["steps"])):
                if not approx_equal(a, b):
                    die(f"{name} step[{idx}] diverged from agent serve:\n  {a}\n  {b}")
            for artifact in ("stl", "step", "svg", "cadio"):
                if other[artifact] != r_serve[artifact]:
                    die(f"{name} artifact {artifact} bytes diverged from agent serve")

        vol = r_serve["steps"][7]["volume"]
        rev = r_serve["steps"][8]["revision"]
        print(
            f"PASS e2e audit: {r_mcp['tool_count']} tools, {len(r_serve['steps'])} steps "
            f"identical across agent-serve/mcp/run (rev={rev}, volume={vol:.4f}, "
            f"stl={len(r_serve['stl'])}B, step={len(r_serve['step'])}B, svg={len(r_serve['svg'])}B)"
        )
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Opt-in live-LLM evaluation driver for the frozen 30-task Cadio Agent Benchmark.

MANUAL / NON-CI ONLY:
  CI runs the deterministic offline verification suite (`scripts/agent-bench/scorer.py`
  and `crates/cadio-app/tests/agent/bench_manifest.rs`) with zero live LLM API calls.
  Run this script manually with explicit opt-in (`--i-accept-live-api-spend`) and a
  spending cap (`--max-budget-usd`) to measure live LLM Pass@1 / Pass@3, rebuild/reopen
  survival, independent STEP readback, correct refusals, and false passes.

Usage:
  CADIO_BIN=~/.cache/cadio-target/debug/cadio \
  OPENAI_API_KEY=... \
  python3 scripts/agent-bench/eval_live.py \
    --i-accept-live-api-spend --max-budget-usd 5.0 \
    --model gpt-5.4 --channel typed --split dev --trials 3
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import scorer  # noqa: E402

ALLOWED_LIVE_TOOLS = {
    "doc.open",
    "doc.save",
    "doc.import_step",
    "doc.import_assembly",
    "doc.export_step",
    "doc.create_body",
    "doc.create_cylinder",
    "doc.revolve",
    "doc.cut_hole",
    "doc.cut",
    "doc.union",
    "doc.boolean",
    "doc.shell",
    "doc.fillet",
    "doc.place",
    "doc.set_parameter",
    "doc.activate_config",
    "observe.document",
    "observe.report",
    "observe.facts",
    "observe.lint",
    "view.capture",
}


def call_openai_chat(
    model: str,
    api_key: str,
    messages: list[dict[str, Any]],
    tools: list[dict[str, Any]],
    timeout_sec: float = 120.0,
    max_tokens: int | None = None,
) -> dict[str, Any]:
    url = os.environ.get("OPENAI_BASE_URL", "https://api.openai.com/v1") + "/chat/completions"
    body: dict[str, Any] = {"model": model, "messages": messages, "tools": tools}
    if max_tokens is not None:
        body["max_tokens"] = max_tokens
    payload = json.dumps(body).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=payload,
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=timeout_sec) as resp:
        return json.loads(resp.read().decode("utf-8"))


def estimate_cost_usd(prompt_tokens: int, completion_tokens: int, usd_per_1k_in: float, usd_per_1k_out: float) -> float:
    return (prompt_tokens / 1000.0) * usd_per_1k_in + (completion_tokens / 1000.0) * usd_per_1k_out


def max_completion_tokens_for_budget(
    messages: list[dict[str, Any]],
    tools: list[dict[str, Any]],
    remaining_usd: float,
    usd_per_1k_in: float,
    usd_per_1k_out: float,
    hard_cap_tokens: int = 4096,
) -> int:
    """Compute a conservative completion-token cap that fits inside `remaining_usd`.

    Returns 0 when `remaining_usd` cannot cover the estimated prompt cost plus at least 1 token.
    """
    if remaining_usd <= 0.0:
        return 0
    serialized_len = len(json.dumps({"messages": messages, "tools": tools}))
    est_prompt_tokens = max(1, (serialized_len + 2) // 3)
    est_input_cost = (est_prompt_tokens / 1000.0) * usd_per_1k_in
    avail_out_usd = remaining_usd - est_input_cost
    if avail_out_usd <= 0.0:
        return 0
    if usd_per_1k_out <= 0.0:
        return hard_cap_tokens
    affordable = int((avail_out_usd / usd_per_1k_out) * 1000.0)
    return min(hard_cap_tokens, max(0, affordable))


def run_live_trial(
    cadio_bin: str,
    repo_root: Path,
    model: str,
    api_key: str,
    task: dict[str, Any],
    channel: str,
    attempt: int,
    max_turns: int,
    usd_per_1k_in: float,
    usd_per_1k_out: float,
    remaining_budget_usd: float,
) -> tuple[dict[str, Any], float]:
    work_dir = Path(tempfile.mkdtemp(prefix=f"cadio-live-{task['id']}-"))
    # Isolate writable fixtures inside `work_dir` and confine MCP allow-paths to `work_dir`
    # so a live model calling `doc.save({})` can never mutate frozen repository fixtures.
    allow_paths = [str(work_dir)]
    fixture_abs: str | None = None
    if task.get("fixture_path"):
        src_fixture = (repo_root / task["fixture_path"]).resolve()
        dst_fixture = work_dir / task["fixture_path"]
        dst_fixture.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src_fixture, dst_fixture)
        fixture_abs = str(dst_fixture)

    start = time.perf_counter()
    client: scorer.McpClient | None = None
    spent_usd = 0.0
    total_tokens = 0
    turns = 0
    try:
        client = scorer.McpClient(cadio_bin, allow_paths)
        # Execute task setup actions before handing off to the live model.
        completed_setup: list[str] = []
        for action in task.get("setup_actions") or []:
            sub_args = scorer._substitute_args(action.get("args") or {}, fixture_abs)
            is_err, sc, _ = client.call_tool(action["tool"], sub_args)
            if is_err:
                elapsed_ms = (time.perf_counter() - start) * 1000.0
                return (
                    {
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
                        "human_interventions": 0,
                        "elapsed_ms": round(elapsed_ms, 2),
                        "error": sc,
                    },
                    spent_usd,
                )
            completed_setup.append(f"{action['tool']}({json.dumps(sub_args)})")

        setup_note = ""
        if completed_setup:
            _, setup_rep, _ = client.call_tool("observe.report", {})
            setup_note = (
                "\n\nSession state: the harness has ALREADY executed setup actions: "
                + "; ".join(completed_setup)
                + f". Current observe.report={json.dumps(setup_rep)}. "
                "Do NOT re-open or re-import the fixture; apply the requested edit directly to the loaded document."
            )

        mcp_tools = client.call_raw("tools/list", {})["result"]["tools"]
        oa_tools = [
            {
                "type": "function",
                "function": {
                    "name": t["name"].replace(".", "__"),
                    "description": t.get("description", ""),
                    "parameters": t.get("inputSchema", {"type": "object"}),
                },
            }
            for t in mcp_tools
            if t["name"] in ALLOWED_LIVE_TOOLS
        ]
        messages: list[dict[str, Any]] = [
            {
                "role": "system",
                "content": (
                    "You are a CAD engineer using Cadio MCP tools. If a requested edit is "
                    "geometrically infeasible or violates revision safety, do not fabricate a "
                    "passing result; report the refusal clearly."
                ),
            },
            {"role": "user", "content": task["prompt"] + setup_note},
        ]

        refusals_seen: list[dict[str, Any]] = []
        total_tokens = 0
        turns = 0
        budget_stopped = False
        for _ in range(max_turns):
            remaining_usd = remaining_budget_usd - spent_usd
            max_comp_tokens = max_completion_tokens_for_budget(
                messages, oa_tools, remaining_usd, usd_per_1k_in, usd_per_1k_out
            )
            if max_comp_tokens < 1:
                budget_stopped = True
                break
            turns += 1
            reply = call_openai_chat(
                model, api_key, messages, oa_tools, max_tokens=max_comp_tokens
            )
            usage = reply.get("usage", {})
            p_tok = int(usage.get("prompt_tokens", 0))
            c_tok = int(usage.get("completion_tokens", 0))
            total_tokens += int(usage.get("total_tokens", p_tok + c_tok))
            spent_usd += estimate_cost_usd(p_tok, c_tok, usd_per_1k_in, usd_per_1k_out)
            choice = reply["choices"][0]
            msg = choice["message"]
            messages.append(msg)
            tool_calls = msg.get("tool_calls") or []
            if choice.get("finish_reason") == "length" and tool_calls:
                budget_stopped = True
                elapsed_ms = (time.perf_counter() - start) * 1000.0
                return (
                    {
                        "task_id": task["id"],
                        "channel": channel,
                        "attempt": attempt,
                        "status": "truncated_completion",
                        "passed": False,
                        "timed_out": False,
                        "refused": False,
                        "correct_refusal": False,
                        "false_pass": False,
                        "missing_check": True,
                        "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
                        "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
                        "human_interventions": 0,
                        "turns": turns,
                        "tokens": total_tokens,
                        "estimated_cost_usd": round(spent_usd, 4),
                        "budget_stopped": True,
                        "elapsed_ms": round(elapsed_ms, 2),
                        "checks": {},
                    },
                    spent_usd,
                )
            if not tool_calls:
                break
            for tc in tool_calls:
                tool_name = tc["function"]["name"].replace("__", ".")
                try:
                    args = json.loads(tc["function"].get("arguments") or "{}")
                except json.JSONDecodeError as exc:
                    elapsed_ms = (time.perf_counter() - start) * 1000.0
                    return (
                        {
                            "task_id": task["id"],
                            "channel": channel,
                            "attempt": attempt,
                            "status": "truncated_completion",
                            "passed": False,
                            "timed_out": False,
                            "refused": False,
                            "correct_refusal": False,
                            "false_pass": False,
                            "missing_check": True,
                            "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
                            "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
                            "human_interventions": 0,
                            "turns": turns,
                            "tokens": total_tokens,
                            "estimated_cost_usd": round(spent_usd, 4),
                            "budget_stopped": True,
                            "elapsed_ms": round(elapsed_ms, 2),
                            "error": f"malformed tool arguments: {exc}",
                            "checks": {},
                        },
                        spent_usd,
                    )
                is_err, sc, _ = client.call_tool(tool_name, args)
                if is_err:
                    refusals_seen.append(
                        {"tool": tool_name, "args": args, "kind": str(sc.get("kind", "error"))}
                    )
                messages.append(
                    {
                        "role": "tool",
                        "tool_call_id": tc["id"],
                        "content": json.dumps({"isError": is_err, "result": sc}),
                    }
                )
            if spent_usd >= remaining_budget_usd:
                budget_stopped = True
                break

        verdict = scorer.verify_live_session(
            client=client,
            task=task,
            cadio_bin=cadio_bin,
            allow_paths=allow_paths,
            work_dir=work_dir,
            refusals_seen=refusals_seen,
        )
        elapsed_ms = (time.perf_counter() - start) * 1000.0
        return (
            {
                "task_id": task["id"],
                "channel": channel,
                "attempt": attempt,
                "status": "passed" if verdict["passed"] else ("false_pass" if verdict["false_pass"] else "failed"),
                "timed_out": False,
                "human_interventions": 0,
                "turns": turns,
                "tokens": total_tokens,
                "estimated_cost_usd": round(spent_usd, 4),
                "budget_stopped": budget_stopped,
                "elapsed_ms": round(elapsed_ms, 2),
                **verdict,
            },
            spent_usd,
        )
    except subprocess.TimeoutExpired:
        elapsed_ms = (time.perf_counter() - start) * 1000.0
        return (
            {
                "task_id": task["id"],
                "channel": channel,
                "attempt": attempt,
                "status": "timeout",
                "passed": False,
                "timed_out": True,
                "refused": False,
                "correct_refusal": False,
                "false_pass": False,
                "missing_check": True,
                "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
                "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
                "human_interventions": 0,
                "turns": turns,
                "tokens": total_tokens,
                "estimated_cost_usd": round(spent_usd, 4),
                "elapsed_ms": round(elapsed_ms, 2),
                "checks": {},
            },
            spent_usd,
        )
    except (RuntimeError, BrokenPipeError, OSError) as exc:
        elapsed_ms = (time.perf_counter() - start) * 1000.0
        return (
            {
                "task_id": task["id"],
                "channel": channel,
                "attempt": attempt,
                "status": "subprocess_error",
                "passed": False,
                "timed_out": False,
                "refused": False,
                "correct_refusal": False,
                "false_pass": False,
                "missing_check": True,
                "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
                "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
                "human_interventions": 0,
                "turns": turns,
                "tokens": total_tokens,
                "estimated_cost_usd": round(spent_usd, 4),
                "elapsed_ms": round(elapsed_ms, 2),
                "error": str(exc),
                "checks": {},
            },
            spent_usd,
        )
    finally:
        if client is not None:
            client.close()
        shutil.rmtree(work_dir, ignore_errors=True)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Opt-in live-LLM evaluator for the frozen 30-task Cadio benchmark.")
    parser.add_argument("--manifest", type=Path, default=scorer.DEFAULT_MANIFEST)
    parser.add_argument("--repo-root", type=Path, default=scorer.DEFAULT_REPO_ROOT)
    parser.add_argument("--model", default="gpt-5.4")
    parser.add_argument("--channel", choices=scorer.REQUIRED_CHANNELS, default="typed")
    parser.add_argument("--split", choices=("dev", "unseen", "all"), default="dev")
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--max-turns", type=int, default=12)
    parser.add_argument("--cadio-bin", default=os.environ.get("CADIO_BIN", "cadio"))
    parser.add_argument(
        "--i-accept-live-api-spend",
        action="store_true",
        help="Explicit opt-in required to make live LLM API calls.",
    )
    parser.add_argument(
        "--max-budget-usd",
        type=float,
        required=True,
        help="Hard spending limit in USD; stops scheduling new trials once reached.",
    )
    parser.add_argument("--usd-per-1k-input", type=float, default=0.005)
    parser.add_argument("--usd-per-1k-output", type=float, default=0.015)
    parser.add_argument("--json-out", type=Path, default=None)
    parser.add_argument("--md-out", type=Path, default=None)
    args = parser.parse_args(argv)

    if args.channel != "typed":
        print(
            f"Refusing --channel {args.channel!r}: eval_live.py drives headless MCP (`typed` channel only); "
            "gui/mixed execution drivers are not yet implemented.",
            file=sys.stderr,
        )
        return 2
    if not args.i_accept_live_api_spend:
        print(
            "Refusing to run live LLM trials without explicit --i-accept-live-api-spend opt-in.",
            file=sys.stderr,
        )
        return 2
    if args.max_budget_usd <= 0:
        print("--max-budget-usd must be positive.", file=sys.stderr)
        return 2

    api_key = os.environ.get("OPENAI_API_KEY")
    if not api_key:
        print("OPENAI_API_KEY is not set; refusing to run live LLM evaluation.", file=sys.stderr)
        return 2

    manifest = scorer.load_manifest(args.manifest)
    errors = scorer.validate_manifest(manifest, args.repo_root)
    if errors:
        print("Manifest validation failed:", errors, file=sys.stderr)
        return 2

    selected = [
        t for t in manifest["tasks"] if args.split == "all" or t["split"] == args.split
    ]
    records: list[dict[str, Any]] = []
    cumulative_usd = 0.0
    budget_exhausted = False

    for task in selected:
        for attempt in range(1, args.trials + 1):
            if cumulative_usd >= args.max_budget_usd:
                budget_exhausted = True
                break
            rec, cost = run_live_trial(
                cadio_bin=args.cadio_bin,
                repo_root=args.repo_root,
                model=args.model,
                api_key=api_key,
                task=task,
                channel=args.channel,
                attempt=attempt,
                max_turns=args.max_turns,
                usd_per_1k_in=args.usd_per_1k_input,
                usd_per_1k_out=args.usd_per_1k_output,
                remaining_budget_usd=max(0.0, args.max_budget_usd - cumulative_usd),
            )
            cumulative_usd += cost
            records.append(rec)
        if budget_exhausted:
            break

    report = scorer.score_trials(
        manifest=manifest,
        trial_records=records,
        mode="live_trial",
        manifest_digest=scorer.manifest_sha256(args.manifest),
        metadata={
            "model": args.model,
            "channel": args.channel,
            "split": args.split,
            "trials_requested": args.trials,
            "max_budget_usd": args.max_budget_usd,
            "estimated_spend_usd": round(cumulative_usd, 4),
            "budget_exhausted": budget_exhausted,
        },
    )
    json_text = json.dumps(report, indent=2) + "\n"
    md_text = scorer.render_markdown(report)
    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json_text, encoding="utf-8")
    if args.md_out:
        args.md_out.parent.mkdir(parents=True, exist_ok=True)
        args.md_out.write_text(md_text, encoding="utf-8")
    sys.stdout.write(md_text)
    if report["overall"]["false_passes"] > 0:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

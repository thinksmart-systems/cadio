#!/usr/bin/env python3
"""Opt-in live-LLM evaluation driver for Cadio mechanical benchmarks.

MANUAL / NON-CI ONLY:
  CI runs the deterministic offline MCP replay suite in
  `crates/cadio-app/tests/agent/headless_diagnostics.rs` with zero live LLM API calls.
  Run this script manually when evaluating real LLM Pass@1 / Pass@3, tool turns, and
  token cost against `cadio mcp --headless`.

Usage:
  CADIO_BIN=~/.cache/cadio-target/debug/cadio \
  OPENAI_API_KEY=... \
  python3 scripts/agent-bench/eval_live.py --model gpt-5.4 --trials 3
"""

from __future__ import annotations

import argparse
import json
import math
import os
import subprocess
import sys
import urllib.request
from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class BenchmarkTask:
    name: str
    prompt: str
    expected_volume: float
    tolerance: float


TASKS = [
    BenchmarkTask(
        name="bolted_flange",
        prompt=(
            "Build a circular bolted flange blank with outer radius 30 mm, height 8 mm, "
            "and a centered through-bore of radius 10 mm using Cadio MCP tools. "
            "Verify with observe.report and observe.lint."
        ),
        expected_volume=math.pi * (30.0**2 - 10.0**2) * 8.0,
        tolerance=1e-2,
    ),
    BenchmarkTask(
        name="bored_plate",
        prompt=(
            "Build a 20 mm x 10 mm x 4 mm rectangular plate (above=2, below=2) with a "
            "centered radius-3 mm through-bore. Verify with observe.facts and observe.lint."
        ),
        expected_volume=(20.0 * 10.0 - math.pi * 3.0**2) * 4.0,
        tolerance=1e-2,
    ),
]


class McpClient:
    def __init__(self, cadio_bin: str) -> None:
        self.proc = subprocess.Popen(
            [cadio_bin, "mcp", "--headless"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        self._id = 0
        self.call_raw("initialize", {})

    def call_raw(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        self._id += 1
        req = {"jsonrpc": "2.0", "id": self._id, "method": method, "params": params}
        assert self.proc.stdin and self.proc.stdout
        self.proc.stdin.write(json.dumps(req) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            raise RuntimeError("cadio mcp process exited unexpectedly")
        return json.loads(line)

    def tool_call(self, name: str, arguments: dict[str, Any]) -> dict[str, Any]:
        resp = self.call_raw("tools/call", {"name": name, "arguments": arguments})
        return resp.get("result", {}).get("structuredContent", {})

    def close(self) -> None:
        if self.proc.stdin:
            self.proc.stdin.close()
        self.proc.wait(timeout=10)


def verify_session(client: McpClient, task: BenchmarkTask) -> tuple[bool, dict[str, Any]]:
    report = client.tool_call("observe.report", {})
    lint = client.tool_call("observe.lint", {})
    vol = report.get("volume")
    vol_ok = isinstance(vol, (int, float)) and abs(vol - task.expected_volume) <= task.tolerance
    clean_ok = lint.get("clean") is True
    return (vol_ok and clean_ok), {"volume": vol, "expected": task.expected_volume, "lint": lint}


def call_openai_chat(model: str, api_key: str, messages: list[dict[str, Any]], tools: list[dict[str, Any]]) -> dict[str, Any]:
    url = os.environ.get("OPENAI_BASE_URL", "https://api.openai.com/v1") + "/chat/completions"
    payload = json.dumps({"model": model, "messages": messages, "tools": tools}).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=payload,
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=120) as resp:
        return json.loads(resp.read().decode("utf-8"))


def run_trial(cadio_bin: str, model: str, api_key: str, task: BenchmarkTask, max_turns: int) -> dict[str, Any]:
    client = McpClient(cadio_bin)
    try:
        mcp_tools = client.call_raw("tools/list", {})["result"]["tools"]
        allowed = {"doc.create_body", "doc.create_cylinder", "doc.revolve", "doc.cut_hole", "doc.place", "observe.report", "observe.facts", "observe.lint", "view.capture"}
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
            if t["name"] in allowed
        ]
        messages: list[dict[str, Any]] = [
            {"role": "system", "content": "You are a CAD engineer using Cadio MCP tools."},
            {"role": "user", "content": task.prompt},
        ]
        total_tokens = 0
        turns = 0
        for _ in range(max_turns):
            turns += 1
            reply = call_openai_chat(model, api_key, messages, oa_tools)
            usage = reply.get("usage", {})
            total_tokens += int(usage.get("total_tokens", 0))
            msg = reply["choices"][0]["message"]
            messages.append(msg)
            tool_calls = msg.get("tool_calls") or []
            if not tool_calls:
                break
            for tc in tool_calls:
                tool_name = tc["function"]["name"].replace("__", ".")
                args = json.loads(tc["function"].get("arguments") or "{}")
                result = client.tool_call(tool_name, args)
                messages.append(
                    {
                        "role": "tool",
                        "tool_call_id": tc["id"],
                        "content": json.dumps(result),
                    }
                )
        passed, details = verify_session(client, task)
        return {"passed": passed, "turns": turns, "tokens": total_tokens, "details": details}
    finally:
        client.close()


def main() -> int:
    parser = argparse.ArgumentParser(description="Opt-in live-LLM benchmark evaluator for Cadio.")
    parser.add_argument("--model", default="gpt-5.4")
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--max-turns", type=int, default=12)
    parser.add_argument("--cadio-bin", default=os.environ.get("CADIO_BIN", "cadio"))
    args = parser.parse_args()

    api_key = os.environ.get("OPENAI_API_KEY")
    if not api_key:
        print("OPENAI_API_KEY is not set; refusing to run live LLM evaluation.", file=sys.stderr)
        return 2

    summary = []
    for task in TASKS:
        outcomes = [
            run_trial(args.cadio_bin, args.model, api_key, task, args.max_turns)
            for _ in range(args.trials)
        ]
        pass_at_1 = outcomes[0]["passed"] if outcomes else False
        pass_at_k = any(o["passed"] for o in outcomes)
        summary.append(
            {
                "task": task.name,
                "pass_at_1": pass_at_1,
                f"pass_at_{args.trials}": pass_at_k,
                "trials": outcomes,
            }
        )
    print(json.dumps({"model": args.model, "results": summary}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

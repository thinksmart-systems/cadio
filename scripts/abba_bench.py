#!/usr/bin/env python3
"""Interleaved A-B-B-A paired latency and peak RSS benchmark gate for Cadio core crates."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import re
import secrets
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

ENV_ASSIGNMENT_KEY = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
SHELL_META_RE = re.compile(r"[|&;<>`$\n\r]")
KILL_GRACE_SECS = 0.2


def parse_command_spec(raw_command: str) -> dict[str, Any]:
    if not isinstance(raw_command, str) or not raw_command.strip():
        raise ValueError("command must be a non-empty string")
    trimmed = raw_command.strip()
    if SHELL_META_RE.search(trimmed):
        return {"cmd": "/bin/sh", "args": ["-c", trimmed], "env": {}, "uses_shell": True}

    tokens: list[tuple[str, int]] = []
    current: list[str] = []
    quote: str | None = None
    unquoted_eq = -1
    started = False
    i = 0
    while i < len(trimmed):
        ch = trimmed[i]
        if quote is not None:
            if ch == quote:
                quote = None
            elif quote == '"' and ch == "\\" and i + 1 < len(trimmed) and trimmed[i + 1] in ('"', "\\"):
                i += 1
                current.append(trimmed[i])
            else:
                current.append(ch)
        elif ch in ("'", '"'):
            quote = ch
            started = True
        elif ch == "\\" and i + 1 < len(trimmed):
            i += 1
            current.append(trimmed[i])
            started = True
        elif ch.isspace():
            if started:
                tokens.append(("".join(current), unquoted_eq))
                current = []
                unquoted_eq = -1
                started = False
        else:
            if ch == "=" and unquoted_eq == -1:
                unquoted_eq = len(current)
            current.append(ch)
            started = True
        i += 1
    if quote is not None:
        raise ValueError(f"unterminated {quote} quote in command: {trimmed}")
    if started:
        tokens.append(("".join(current), unquoted_eq))
    if not tokens:
        raise ValueError("command produced zero argv tokens")

    env: dict[str, str] = {}
    idx = 0
    while idx < len(tokens):
        val, eq_pos = tokens[idx]
        if eq_pos > 0:
            key = val[:eq_pos]
            if ENV_ASSIGNMENT_KEY.match(key):
                env[key] = val[eq_pos + 1 :]
                idx += 1
                continue
        break
    if idx >= len(tokens):
        raise ValueError(f"command has no executable after environment assignments: {trimmed}")
    return {
        "cmd": tokens[idx][0],
        "args": [t[0] for t in tokens[idx + 1 :]],
        "env": env,
        "uses_shell": False,
    }


def parse_peak_rss_bytes(stderr_text: str, platform_name: str | None = None) -> int | None:
    plat = platform_name or sys.platform
    text = str(stderr_text or "")
    if plat == "darwin":
        matches = re.findall(r"^\s*(\d+)\s+maximum resident set size\b", text, re.IGNORECASE | re.MULTILINE)
        if not matches:
            return None
        val = int(matches[-1])
        return val if val > 0 else None
    if plat.startswith("linux"):
        matches = re.findall(r"Maximum resident set size \(kbytes\):\s*(\d+)", text, re.IGNORECASE)
        if not matches:
            return None
        kib = int(matches[-1])
        return kib * 1024 if kib > 0 else None
    return None


def build_abba_schedule(pairs: int) -> list[dict[str, Any]]:
    if not isinstance(pairs, int) or isinstance(pairs, bool) or pairs < 1:
        raise ValueError(f"pairs must be an integer >= 1 (got {pairs})")
    schedule: list[dict[str, Any]] = []
    for pair in range(pairs):
        for slot in range(4):
            arm = "A" if slot in (0, 3) else "B"
            schedule.append({"pair": pair, "slot": slot, "arm": arm})
    return schedule


def _default_time_flag(platform_name: str) -> str:
    if platform_name == "darwin":
        return "-l"
    if platform_name.startswith("linux"):
        return "-v"
    raise ValueError(f'unsupported platform for /usr/bin/time RSS measurement: "{platform_name}"')


def _round3(value: float) -> float:
    return round(value, 3) if math.isfinite(value) else value


def _round_wall_ms(value: float) -> float:
    if not math.isfinite(value):
        return value
    rounded = round(value, 3)
    return rounded if rounded > 0 else round(value, 6)


def _run_in_process_group(
    cmd: list[str], *, cwd: str, env: dict[str, str], timeout_ms: int
) -> dict[str, Any]:
    timeout_secs = max(0.001, timeout_ms / 1000.0)
    started = time.perf_counter()
    try:
        proc = subprocess.Popen(
            cmd,
            cwd=cwd,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=(os.name != "nt"),
        )
    except OSError as exc:
        return {
            "returncode": None,
            "stdout": "",
            "stderr": "",
            "wall_ms": (time.perf_counter() - started) * 1000.0,
            "timed_out": False,
            "error": str(exc),
        }

    try:
        stdout, stderr = proc.communicate(timeout=timeout_secs)
        wall_ms = (time.perf_counter() - started) * 1000.0
        return {
            "returncode": proc.returncode,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "wall_ms": wall_ms,
            "timed_out": False,
            "error": None,
        }
    except subprocess.TimeoutExpired:
        wall_ms = (time.perf_counter() - started) * 1000.0
        if os.name != "nt":
            for sig in (signal.SIGTERM, signal.SIGKILL):
                try:
                    os.killpg(proc.pid, sig)
                except (ProcessLookupError, PermissionError):
                    pass
                if sig == signal.SIGTERM:
                    time.sleep(KILL_GRACE_SECS)
        try:
            proc.kill()
        except (ProcessLookupError, PermissionError):
            pass
        try:
            stdout, stderr = proc.communicate(timeout=5.0)
        except Exception:
            stdout, stderr = "", ""
            try:
                proc.wait(timeout=1.0)
            except Exception:
                pass
        return {
            "returncode": None,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "wall_ms": wall_ms,
            "timed_out": True,
            "error": None,
        }


def _invoke_sample(
    *,
    arm: str,
    pair: int,
    slot: int,
    raw_command: str,
    cwd: str,
    timeout_ms: int,
    platform_name: str,
    time_bin: str,
    runner: str | None,
) -> dict[str, Any]:
    if runner:
        resolved = os.path.abspath(runner)
        runner_args = ["--arm", arm, "--pair", str(pair), "--slot", str(slot), "--cmd", raw_command]
        cmd = [sys.executable, resolved, *runner_args] if resolved.endswith(".py") else [runner, *runner_args]
        res = _run_in_process_group(cmd, cwd=cwd, env=dict(os.environ), timeout_ms=timeout_ms)
        if res["error"]:
            return {"arm": arm, "pair": pair, "slot": slot, "exit_code": None, "wall_ms": None, "peak_rss_bytes": None, "error": f"runner spawn error: {res['error']}"}
        if res["timed_out"]:
            return {"arm": arm, "pair": pair, "slot": slot, "exit_code": None, "wall_ms": _round_wall_ms(res["wall_ms"]), "peak_rss_bytes": None, "error": f"runner timed out after {timeout_ms}ms (process group terminated)"}
        if res["returncode"] != 0:
            detail = (res["stderr"] or res["stdout"] or f"runner exited {res['returncode']}").strip()
            return {"arm": arm, "pair": pair, "slot": slot, "exit_code": res["returncode"], "wall_ms": None, "peak_rss_bytes": None, "error": detail}
        try:
            payload = json.loads(res["stdout"].strip())
        except Exception as exc:
            return {"arm": arm, "pair": pair, "slot": slot, "exit_code": res["returncode"], "wall_ms": None, "peak_rss_bytes": None, "error": f"invalid JSON from runner: {exc}"}
        exit_code = payload.get("exit_code", 0)
        raw_wall = payload.get("wall_ms")
        raw_rss = payload.get("peak_rss_bytes")
        wall_ms = raw_wall if isinstance(raw_wall, (int, float)) and not isinstance(raw_wall, bool) else None
        rss_bytes = raw_rss if isinstance(raw_rss, (int, float)) and not isinstance(raw_rss, bool) else None
        err = payload.get("error") or f"command exited with code {exit_code}" if exit_code != 0 else None
        return {"arm": arm, "pair": pair, "slot": slot, "exit_code": exit_code, "wall_ms": wall_ms, "peak_rss_bytes": rss_bytes, "error": err}

    parsed = parse_command_spec(raw_command)
    time_flag = _default_time_flag(platform_name)
    env = {**os.environ, **parsed["env"]}
    res = _run_in_process_group([time_bin, time_flag, parsed["cmd"], *parsed["args"]], cwd=cwd, env=env, timeout_ms=timeout_ms)
    if res["error"]:
        return {"arm": arm, "pair": pair, "slot": slot, "exit_code": None, "wall_ms": None, "peak_rss_bytes": None, "error": f"spawn error: {res['error']}"}
    if res["timed_out"]:
        return {"arm": arm, "pair": pair, "slot": slot, "exit_code": None, "wall_ms": _round_wall_ms(res["wall_ms"]), "peak_rss_bytes": None, "error": f"command timed out after {timeout_ms}ms (process group terminated)"}
    rss_bytes = parse_peak_rss_bytes(res["stderr"], platform_name=platform_name)
    err = None
    if res["returncode"] != 0:
        err = f"command exited with code {res['returncode']}"
    elif rss_bytes is None:
        err = f"could not parse peak RSS from {time_bin} {time_flag} stderr"
    return {
        "arm": arm,
        "pair": pair,
        "slot": slot,
        "exit_code": res["returncode"],
        "wall_ms": _round_wall_ms(res["wall_ms"]),
        "peak_rss_bytes": rss_bytes,
        "error": err,
    }


def evaluate_abba_samples(
    samples: list[dict[str, Any]],
    *,
    pairs: int,
    max_latency_regression_pct: float = 10.0,
    max_rss_regression_pct: float = 15.0,
) -> dict[str, Any]:
    if not isinstance(pairs, int) or isinstance(pairs, bool) or pairs < 1:
        return {"ok": False, "valid": False, "reasons": [f"invalid pairs count: {pairs}"], "pair_stats": []}
    for sample in samples:
        if sample.get("exit_code") != 0 or sample.get("error"):
            return {
                "ok": False,
                "valid": False,
                "reasons": [
                    f"sample failed at pair {sample.get('pair')} slot {sample.get('slot')} ({sample.get('arm')}): "
                    f"{sample.get('error') or sample.get('exit_code')}"
                ],
                "pair_stats": [],
            }
    if len(samples) != pairs * 4:
        return {"ok": False, "valid": False, "reasons": [f"expected {pairs * 4} samples for {pairs} pair(s), got {len(samples)}"], "pair_stats": []}

    pair_stats: list[dict[str, Any]] = []
    all_base_ms: list[float] = []
    all_head_ms: list[float] = []
    all_base_rss: list[float] = []
    all_head_rss: list[float] = []
    expected_order = ("A", "B", "B", "A")

    for p in range(pairs):
        sl = samples[p * 4 : p * 4 + 4]
        for s_idx, expected_arm in enumerate(expected_order):
            sample = sl[s_idx]
            if sample.get("arm") != expected_arm:
                return {"ok": False, "valid": False, "reasons": [f"broken ABBA ordering at pair {p} slot {s_idx}: expected {expected_arm}, got {sample.get('arm')}"], "pair_stats": []}
            if sample.get("exit_code") != 0 or sample.get("error"):
                return {"ok": False, "valid": False, "reasons": [f"sample failed at pair {p} slot {s_idx} ({sample.get('arm')}): {sample.get('error') or sample.get('exit_code')}"], "pair_stats": []}
            wall_ms = sample.get("wall_ms")
            if isinstance(wall_ms, bool) or not isinstance(wall_ms, (int, float)) or not math.isfinite(wall_ms) or wall_ms <= 0:
                return {"ok": False, "valid": False, "reasons": [f"invalid wall_ms at pair {p} slot {s_idx}: {wall_ms}"], "pair_stats": []}
            rss = sample.get("peak_rss_bytes")
            if isinstance(rss, bool) or not isinstance(rss, (int, float)) or not math.isfinite(rss) or rss <= 0:
                return {"ok": False, "valid": False, "reasons": [f"invalid peak_rss_bytes at pair {p} slot {s_idx}: {rss}"], "pair_stats": []}

        base_ms = (sl[0]["wall_ms"] + sl[3]["wall_ms"]) / 2.0
        head_ms = (sl[1]["wall_ms"] + sl[2]["wall_ms"]) / 2.0
        lat_delta = ((head_ms - base_ms) / base_ms) * 100.0

        base_rss = (sl[0]["peak_rss_bytes"] + sl[3]["peak_rss_bytes"]) / 2.0
        head_rss = (sl[1]["peak_rss_bytes"] + sl[2]["peak_rss_bytes"]) / 2.0
        rss_delta = ((head_rss - base_rss) / base_rss) * 100.0

        all_base_ms.extend([sl[0]["wall_ms"], sl[3]["wall_ms"]])
        all_head_ms.extend([sl[1]["wall_ms"], sl[2]["wall_ms"]])
        all_base_rss.extend([sl[0]["peak_rss_bytes"], sl[3]["peak_rss_bytes"]])
        all_head_rss.extend([sl[1]["peak_rss_bytes"], sl[2]["peak_rss_bytes"]])
        pair_stats.append({
            "pair": p,
            "base_ms": _round3(base_ms),
            "head_ms": _round3(head_ms),
            "latency_delta_pct": _round3(lat_delta),
            "base_rss_bytes": _round3(base_rss),
            "head_rss_bytes": _round3(head_rss),
            "rss_delta_pct": _round3(rss_delta),
        })

    median_lat_delta = _round3(statistics.median([ps["latency_delta_pct"] for ps in pair_stats]))
    median_rss_delta = _round3(statistics.median([ps["rss_delta_pct"] for ps in pair_stats]))
    reasons: list[str] = []
    if median_lat_delta > max_latency_regression_pct:
        reasons.append(f"median paired latency regression {median_lat_delta}% > threshold {max_latency_regression_pct}%")
    if median_rss_delta > max_rss_regression_pct:
        reasons.append(f"median paired peak RSS regression {median_rss_delta}% > threshold {max_rss_regression_pct}%")

    return {
        "ok": len(reasons) == 0,
        "valid": True,
        "reasons": reasons,
        "summary": {
            "pairs": pairs,
            "base_median_ms": _round3(statistics.median(all_base_ms)),
            "head_median_ms": _round3(statistics.median(all_head_ms)),
            "median_latency_delta_pct": median_lat_delta,
            "base_median_rss_bytes": _round3(statistics.median(all_base_rss)),
            "head_median_rss_bytes": _round3(statistics.median(all_head_rss)),
            "median_rss_delta_pct": median_rss_delta,
        },
        "pair_stats": pair_stats,
    }


def _write_json_atomic(file_path: str | Path, payload: Any) -> None:
    resolved = Path(file_path).resolve()
    resolved.parent.mkdir(parents=True, exist_ok=True)
    tmp = resolved.parent / f".{resolved.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp"
    with open(tmp, "w", encoding="utf-8") as fh:
        fh.write(json.dumps(payload, indent=2) + "\n")
        fh.flush()
        os.fsync(fh.fileno())
    os.replace(tmp, resolved)


def run_abba_bench(
    *,
    base_cmd: str,
    head_cmd: str,
    pairs: int = 3,
    warmup: int = 1,
    max_latency_regression_pct: float = 10.0,
    max_rss_regression_pct: float = 15.0,
    timeout_ms: int = 60_000,
    cwd: str | None = None,
    platform_name: str | None = None,
    time_bin: str = "/usr/bin/time",
    runner: str | None = None,
    receipt_out: str | None = None,
) -> dict[str, Any]:
    effective_cwd = cwd or os.getcwd()
    effective_platform = platform_name or sys.platform
    if not isinstance(warmup, int) or isinstance(warmup, bool) or warmup < 0:
        raise ValueError(f"warmup must be an integer >= 0 (got {warmup})")
    schedule = build_abba_schedule(pairs)

    warmup_samples: list[dict[str, Any]] = []
    for w in range(warmup):
        for arm, cmd_text in (("A", base_cmd), ("B", head_cmd)):
            sample = _invoke_sample(
                arm=arm,
                pair=-1 - w,
                slot=0 if arm == "A" else 1,
                raw_command=cmd_text,
                cwd=effective_cwd,
                timeout_ms=timeout_ms,
                platform_name=effective_platform,
                time_bin=time_bin,
                runner=runner,
            )
            warmup_samples.append(sample)
            if sample.get("exit_code") != 0 or sample.get("error"):
                receipt = {
                    "schema_version": 1,
                    "ok": False,
                    "valid": False,
                    "reasons": [f"warmup failed ({arm}): {sample.get('error') or sample.get('exit_code')}"],
                    "base_cmd": base_cmd,
                    "head_cmd": head_cmd,
                    "warmup": warmup,
                    "pairs": pairs,
                    "warmup_samples": warmup_samples,
                    "samples": [],
                    "created_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
                }
                if receipt_out:
                    _write_json_atomic(receipt_out, receipt)
                return receipt

    samples: list[dict[str, Any]] = []
    for item in schedule:
        cmd_text = base_cmd if item["arm"] == "A" else head_cmd
        sample = _invoke_sample(
            arm=item["arm"],
            pair=item["pair"],
            slot=item["slot"],
            raw_command=cmd_text,
            cwd=effective_cwd,
            timeout_ms=timeout_ms,
            platform_name=effective_platform,
            time_bin=time_bin,
            runner=runner,
        )
        samples.append(sample)
        if sample.get("exit_code") != 0 or sample.get("error"):
            break

    evaluation = evaluate_abba_samples(
        samples,
        pairs=pairs,
        max_latency_regression_pct=max_latency_regression_pct,
        max_rss_regression_pct=max_rss_regression_pct,
    )
    receipt = {
        "schema_version": 1,
        "ok": evaluation["ok"],
        "valid": evaluation["valid"],
        "reasons": evaluation["reasons"],
        "base_cmd": base_cmd,
        "head_cmd": head_cmd,
        "pairs": pairs,
        "warmup": warmup,
        "thresholds": {
            "max_latency_regression_pct": max_latency_regression_pct,
            "max_rss_regression_pct": max_rss_regression_pct,
        },
        "summary": evaluation.get("summary"),
        "pair_stats": evaluation.get("pair_stats", []),
        "samples": samples,
        "created_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    if receipt_out:
        _write_json_atomic(receipt_out, receipt)
    return receipt


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base-cmd", required=True)
    parser.add_argument("--head-cmd", required=True)
    parser.add_argument("--pairs", type=int, default=3)
    parser.add_argument("--warmup", type=int, default=1)
    parser.add_argument("--max-latency-regression-pct", type=float, default=10.0)
    parser.add_argument("--max-rss-regression-pct", type=float, default=15.0)
    parser.add_argument("--timeout-ms", type=int, default=60_000)
    parser.add_argument("--cwd", default=os.getcwd())
    parser.add_argument("--time-bin", default="/usr/bin/time")
    parser.add_argument("--runner")
    parser.add_argument("--receipt-out")
    args = parser.parse_args(argv)
    try:
        receipt = run_abba_bench(
            base_cmd=args.base_cmd,
            head_cmd=args.head_cmd,
            pairs=args.pairs,
            warmup=args.warmup,
            max_latency_regression_pct=args.max_latency_regression_pct,
            max_rss_regression_pct=args.max_rss_regression_pct,
            timeout_ms=args.timeout_ms,
            cwd=args.cwd,
            time_bin=args.time_bin,
            runner=args.runner,
            receipt_out=args.receipt_out,
        )
        print(json.dumps(receipt, indent=2))
        return 0 if receipt["ok"] else 1
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

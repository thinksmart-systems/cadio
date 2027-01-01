#!/usr/bin/env python3
"""Pure Python 3 stdlib loopback OpenAI-compatible bridge over Alan's `/mnt/llm` `aP` Unix socket.

Routes Cadio live Eval (`scripts/agent-bench/eval_live.py`) OpenAI Chat Completions requests
to a running Alan OS Host's `/mnt/llm/accounts/<account>/call/<model>` fileserver so provider
credentials stay inside Alan's CredentialBackend and zero external API keys enter env vars.
"""

from __future__ import annotations

import codecs
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hmac
import json
import math
import os
from pathlib import Path
import re
import secrets
import socket
import stat
import struct
import sys
import tempfile
import threading
import time
from typing import Any, Callable

WRITE_CHUNK_BYTES = 64 * 1024
MAX_REQUEST_BYTES = 16 * 1024 * 1024
MAX_RESPONSE_BYTES = 8 * 1024 * 1024
DEFAULT_MAX_TOKENS = 8192
VALID_REASONING_EFFORTS = frozenset({"low", "medium", "high", "xhigh"})
UNSAFE_WALK_RE = re.compile(r"[/\\\0\r\n]")


class ApRpcError(RuntimeError):
    """Error returned by Alan's `aP` fileserver over the local Unix socket."""

    def __init__(self, code: str, message: str | None = None) -> None:
        super().__init__(message or f"aP error: {code}")
        self.ap_code = code


def assert_safe_ap_walk_component(label: str, value: Any) -> str:
    text = value if isinstance(value, str) else ""
    if not text or text in (".", "..") or UNSAFE_WALK_RE.search(text):
        raise ValueError(f"Invalid aP walk component for {label}: {value!r}")
    return text


def normalize_reasoning_effort(value: Any) -> str | None:
    if value is None:
        return None
    cleaned = str(value).strip().lower()
    if not cleaned:
        return None
    if cleaned not in VALID_REASONING_EFFORTS:
        raise ValueError(
            f"Invalid reasoning effort {value!r} (expected one of {', '.join(sorted(VALID_REASONING_EFFORTS))})"
        )
    return cleaned


def encode_llmfs_model_component(model: Any) -> str:
    return str(model or "").strip().replace("%", "%25").replace("/", "%2F")


def default_alan_ap_socket_path(
    env: dict[str, str] | None = None,
    platform_name: str | None = None,
    uid: int | None = None,
) -> str:
    source = env if env is not None else os.environ
    for key in ("ALAN_EVAL_AP_SOCKET", "ALAN_AP_SOCKET"):
        override = (source.get(key) or "").strip()
        if override:
            return os.path.abspath(os.path.expanduser(override))

    plat = platform_name or sys.platform
    if uid is None:
        uid = os.getuid() if hasattr(os, "getuid") else 0

    if plat == "darwin":
        canonical_root = Path.home() / "Library" / "Application Support" / "Alan" / "run"
    else:
        xdg_runtime = (source.get("XDG_RUNTIME_DIR") or "").strip()
        if xdg_runtime:
            canonical_root = Path(xdg_runtime) / "alan" / "run"
        else:
            tmp_base = (source.get("TMPDIR") or "").strip() or tempfile.gettempdir()
            canonical_root = Path(tmp_base) / f"alan-os-{uid}" / "run"

    rt_override = (source.get("ALAN_INSTANCE_RUNTIME_DIR") or "").strip()
    if rt_override:
        rt_dir = Path(os.path.abspath(os.path.expanduser(rt_override)))
        has_direct = (
            rt_dir == canonical_root
            or (rt_dir / "namespace.ap.sock").exists()
            or (rt_dir / "host.json").exists()
            or (rt_dir / "host.lock").exists()
        )
        return str((rt_dir if has_direct else rt_dir / "Alan OS") / "namespace.ap.sock")

    return str(canonical_root / "namespace.ap.sock")


def verify_ap_socket_ready(socket_path: str, account: str, reasoning_effort: str | None = None) -> str:
    """Validate Alan account/effort/socket preconditions fail-closed before launching Eval."""
    assert_safe_ap_walk_component("account", account)
    normalize_reasoning_effort(reasoning_effort)
    if not hasattr(socket, "AF_UNIX"):
        raise RuntimeError("Alan /mnt/llm aP bridge requires POSIX Unix domain sockets (AF_UNIX unavailable)")
    resolved = os.path.abspath(os.path.expanduser(str(socket_path or "").strip()))
    if not resolved:
        raise RuntimeError("Alan aP socket path is empty")
    try:
        st = os.stat(resolved)
    except OSError as exc:
        raise RuntimeError(f"Alan aP socket not found at {resolved}: {exc}") from exc
    if not stat.S_ISSOCK(st.st_mode):
        raise RuntimeError(f"Alan aP socket path is not a Unix domain socket: {resolved}")
    return resolved


def _normalize_message_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for item in content:
            if isinstance(item, str):
                parts.append(item)
            elif isinstance(item, dict) and isinstance(item.get("text"), str):
                parts.append(item["text"])
        return "".join(parts)
    return ""


def _parse_json_arguments_object(raw: Any) -> dict[str, Any]:
    if isinstance(raw, dict):
        return raw
    if not isinstance(raw, str) or not raw.strip():
        return {}
    try:
        parsed = json.loads(raw)
        if isinstance(parsed, dict):
            return parsed
        return {"value": parsed}
    except json.JSONDecodeError:
        return {"raw": raw}


def _decode_json_pointer_token(token: str) -> str:
    return token.replace("~1", "/").replace("~0", "~")


def _lookup_local_ref(
    ref: str,
    all_defs: dict[str, Any],
    root: dict[str, Any],
) -> tuple[str, Any] | None:
    if not isinstance(ref, str) or not ref.startswith("#/"):
        return None
    parts = [_decode_json_pointer_token(p) for p in ref[2:].split("/") if p != ""]
    if len(parts) == 2 and parts[0] in ("$defs", "definitions") and parts[1] in all_defs:
        return parts[1], all_defs[parts[1]]
    cur: Any = root
    for part in parts:
        if isinstance(cur, dict) and part in cur:
            cur = cur[part]
        else:
            return None
    return (parts[-1] if parts else ref), cur


def sanitize_tool_parameters_schema(schema: Any, *, max_depth: int = 32) -> dict[str, Any]:
    """Inline local `$defs`/`$ref` definitions and break recursive cycles for provider compatibility.

    Vertex AI Gemini `parametersJsonSchema` rejects recursive `$ref` cycles (such as Cadio's
    `EdgeSelector`/`FaceSelector` `and`/`or`/`not` selectors in `doc.fillet` and `doc.shell`).
    Inlining local references while breaking cycles preserves schema details on the first
    expansion and yields self-contained JSON Schema accepted across all providers.
    """
    if not isinstance(schema, dict):
        return {"type": "object", "properties": {}}
    defs = schema.get("$defs") if isinstance(schema.get("$defs"), dict) else {}
    definitions = schema.get("definitions") if isinstance(schema.get("definitions"), dict) else {}
    all_defs: dict[str, Any] = {**definitions, **defs}

    def resolve(node: Any, active_refs: frozenset[str], depth: int) -> Any:
        if depth > max_depth:
            return {"type": "object"}
        if isinstance(node, list):
            return [resolve(item, active_refs, depth + 1) for item in node]
        if not isinstance(node, dict):
            return node

        ref = node.get("$ref")
        if isinstance(ref, str):
            extras = {
                k: resolve(v, active_refs, depth + 1)
                for k, v in node.items()
                if k not in ("$ref", "$defs", "definitions", "$schema")
            }
            looked_up = _lookup_local_ref(ref, all_defs, schema)
            if looked_up is not None:
                ref_name, target = looked_up
                if ref in active_refs:
                    fallback: dict[str, Any] = {
                        "type": "object",
                        "description": f"Nested {ref_name} object matching the {ref_name} schema.",
                    }
                    if extras:
                        fallback.update(extras)
                    return fallback
                resolved = resolve(target, active_refs | {ref}, depth + 1)
                if isinstance(resolved, dict):
                    return {**resolved, **extras} if extras else resolved
                return resolved
            fallback_ext: dict[str, Any] = {"type": "object"}
            if extras:
                fallback_ext.update(extras)
            return fallback_ext

        out: dict[str, Any] = {}
        for k, v in node.items():
            if k in ("$defs", "definitions", "$schema"):
                continue
            out[k] = resolve(v, active_refs, depth + 1)
        return out

    cleaned = resolve(schema, frozenset(), 0)
    return cleaned if isinstance(cleaned, dict) else {"type": "object", "properties": {}}


def build_llmfs_request_doc(
    openai_body: str | dict[str, Any],
    *,
    reasoning_effort: str | None = None,
    default_max_tokens: int = DEFAULT_MAX_TOKENS,
) -> dict[str, Any]:
    """Translate an OpenAI Chat Completions payload into Alan's strict WireRequestDocV2."""
    parsed = json.loads(openai_body) if isinstance(openai_body, str) else openai_body
    if not isinstance(parsed, dict):
        raise ValueError("Invalid OpenAI request payload for /mnt/llm transport")

    system_parts: list[str] = []
    messages: list[dict[str, Any]] = []
    for msg in parsed.get("messages") or []:
        if not isinstance(msg, dict):
            continue
        raw_role = str(msg.get("role") or "").strip().lower()
        content = _normalize_message_text(msg.get("content"))
        if raw_role in ("system", "developer"):
            if content:
                system_parts.append(content)
            continue
        role = raw_role if raw_role in ("assistant", "tool", "context") else "user"
        wire_msg: dict[str, Any] = {"role": role, "content": content}
        thinking = (
            msg.get("reasoning_content")
            if isinstance(msg.get("reasoning_content"), str)
            else (msg.get("thinking") if isinstance(msg.get("thinking"), str) else None)
        )
        if thinking:
            wire_msg["thinking"] = thinking
        raw_tcs = msg.get("tool_calls")
        if isinstance(raw_tcs, list) and raw_tcs:
            wire_tcs: list[dict[str, Any]] = []
            for tc in raw_tcs:
                if not isinstance(tc, dict):
                    continue
                fn = tc.get("function") if isinstance(tc.get("function"), dict) else tc
                entry: dict[str, Any] = {
                    "name": str(fn.get("name") or ""),
                    "arguments": _parse_json_arguments_object(fn.get("arguments")),
                }
                tc_id = tc.get("id")
                if isinstance(tc_id, str) and tc_id.strip():
                    entry["id"] = tc_id.strip()
                wire_tcs.append(entry)
            if wire_tcs:
                wire_msg["tool_calls"] = wire_tcs
        tool_call_id = msg.get("tool_call_id")
        if isinstance(tool_call_id, str) and tool_call_id.strip():
            wire_msg["tool_call_id"] = tool_call_id.strip()
        messages.append(wire_msg)

    if not messages:
        messages.append({"role": "user", "content": system_parts.pop(0) if system_parts else ""})

    doc: dict[str, Any] = {"version": 2, "messages": messages}
    if system_parts:
        doc["system"] = "\n\n".join(system_parts)

    raw_tools = parsed.get("tools")
    if isinstance(raw_tools, list) and raw_tools:
        wire_tools: list[dict[str, Any]] = []
        for tool in raw_tools:
            if not isinstance(tool, dict):
                continue
            fn = tool.get("function") if isinstance(tool.get("function"), dict) else tool
            params = fn.get("parameters")
            wire_tools.append(
                {
                    "name": str(fn.get("name") or ""),
                    "description": str(fn.get("description") or ""),
                    "parameters": sanitize_tool_parameters_schema(params),
                }
            )
        if wire_tools:
            doc["tools"] = wire_tools

    temp = parsed.get("temperature")
    if isinstance(temp, (int, float)) and not isinstance(temp, bool) and math.isfinite(temp):
        doc["temperature"] = float(temp)

    requested_out = parsed.get("max_tokens")
    if requested_out is None:
        requested_out = parsed.get("max_completion_tokens")
    if isinstance(requested_out, int) and not isinstance(requested_out, bool) and requested_out > 0:
        doc["max_tokens"] = requested_out
    else:
        doc["max_tokens"] = default_max_tokens

    effort = normalize_reasoning_effort(reasoning_effort or parsed.get("reasoning_effort"))
    if effort:
        doc["reasoning"] = {"effort": effort}

    return doc


def normalize_openai_finish_reason(finish_reason: Any, has_tool_calls: bool = False) -> str:
    raw = finish_reason.strip() if isinstance(finish_reason, str) else ""
    if not raw:
        return "tool_calls" if has_tool_calls else "stop"
    lower = raw.lower()
    if lower in ("tool_calls", "tool_use"):
        return "tool_calls"
    if lower in ("length", "max_tokens", "max_output_tokens"):
        return "length"
    if lower in ("content_filter", "safety", "recitation"):
        return "content_filter"
    if lower in ("stop", "end_turn", "completed", "stop_sequence"):
        return "tool_calls" if has_tool_calls else "stop"
    return raw


def assemble_openai_response_from_llmfs_events(
    events: list[dict[str, Any]],
    *,
    stream: bool = False,
    model: str = "gpt-5.4",
) -> dict[str, Any]:
    """Reassemble WireStreamEventV1 records from `/mnt/llm/.../events` into OpenAI JSON or SSE."""
    text_parts: list[str] = []
    thinking_parts: list[str] = []
    finish_reason: str | None = None
    response_id = "llmfs-gen"
    usage: dict[str, Any] | None = None
    saw_done = False
    tool_calls_by_index: dict[int, dict[str, Any]] = {}

    def has_billed_activity() -> bool:
        return bool(text_parts or thinking_parts or tool_calls_by_index or usage)

    for ev in events or []:
        if not isinstance(ev, dict):
            continue
        if ev.get("rejected"):
            return {
                "ok": False,
                "error": "llmfs generation rejected",
                "http_status": 429,
                "unbilled": not has_billed_activity(),
            }
        if ev.get("aborted"):
            return {
                "ok": False,
                "error": "llmfs generation aborted",
                "http_status": 502,
                "unbilled": False,
            }
        err = ev.get("error")
        if isinstance(err, str) and err.strip():
            msg = err.strip()
            if msg == "stream_error:rate_limit" or re.search(r"\b429\b|rate[-_ ]?limit|too many requests", msg, re.I):
                return {"ok": False, "error": msg, "http_status": 429, "unbilled": not has_billed_activity()}
            if msg in ("stream_error:authentication", "stream_error:unauthenticated") or re.search(
                r"\b401\b|unauthenticated|unauthorized|invalid_grant|invalid_api_key|authentication[-_ ]?(?:failed|error|required)",
                msg,
                re.I,
            ):
                return {"ok": False, "error": msg, "http_status": 401, "unbilled": not has_billed_activity()}
            if msg in ("stream_error:forbidden", "stream_error:permission_denied") or re.search(
                r"\b403\b|\bforbidden\b|permission[-_ ]?denied",
                msg,
                re.I,
            ):
                return {"ok": False, "error": msg, "http_status": 403, "unbilled": not has_billed_activity()}
            if msg == "stream_error:timeout" or re.search(r"\b408\b|timeout|timed out", msg, re.I):
                return {"ok": False, "error": msg, "http_status": 504, "unbilled": False}
            if msg == "stream_error:connect":
                return {"ok": False, "error": msg, "http_status": 502, "unbilled": False}
            if msg in ("stream_error:unavailable", "stream_error:closed", "stream_error:body") or re.search(
                r"\b(500|502|503|504)\b|overloaded|temporarily|connection reset", msg, re.I
            ):
                return {"ok": False, "error": msg, "http_status": 503, "unbilled": False}
            return {"ok": False, "error": msg, "http_status": 502, "unbilled": False}

        if ev.get("done") is True:
            saw_done = True
        if isinstance(ev.get("text"), str):
            text_parts.append(ev["text"])
        if isinstance(ev.get("thinking"), str):
            thinking_parts.append(ev["thinking"])
        if isinstance(ev.get("finish_reason"), str) and ev["finish_reason"]:
            finish_reason = ev["finish_reason"]
        if isinstance(ev.get("provider_response_id"), str) and ev["provider_response_id"]:
            response_id = ev["provider_response_id"]
        if isinstance(ev.get("usage"), dict):
            usage = ev["usage"]
        tc = ev.get("tool_call")
        if isinstance(tc, dict):
            raw_idx = tc.get("index")
            idx = raw_idx if (isinstance(raw_idx, int) and not isinstance(raw_idx, bool)) else len(tool_calls_by_index)
            cur = tool_calls_by_index.setdefault(idx, {"index": idx, "id": None, "name": "", "args": ""})
            if isinstance(tc.get("id"), str) and tc["id"]:
                cur["id"] = tc["id"]
            if isinstance(tc.get("name"), str) and tc["name"]:
                cur["name"] = tc["name"]
            if isinstance(tc.get("arguments_delta"), str):
                cur["args"] += tc["arguments_delta"]
            if isinstance(tc.get("arguments"), str):
                cur["args"] = tc["arguments"]

    if not saw_done:
        return {
            "ok": False,
            "error": "llmfs event stream ended without terminal done record",
            "http_status": 503,
            "unbilled": False,
        }

    text = "".join(text_parts)
    thinking = "".join(thinking_parts)
    tool_calls = [
        {
            "index": pos,
            "id": tc["id"] or f"call_llmfs_{pos}",
            "type": "function",
            "function": {
                "name": tc["name"],
                "arguments": tc["args"] if tc["args"] and tc["args"].strip() else "{}",
            },
        }
        for pos, (_, tc) in enumerate(sorted(tool_calls_by_index.items(), key=lambda item: item[0]))
    ]

    normalized_finish = normalize_openai_finish_reason(finish_reason, has_tool_calls=bool(tool_calls))
    openai_usage: dict[str, Any] | None = None
    if isinstance(usage, dict):
        p_tok = usage.get("prompt_tokens")
        c_tok = usage.get("completion_tokens")
        if (
            isinstance(p_tok, int)
            and not isinstance(p_tok, bool)
            and p_tok >= 0
            and isinstance(c_tok, int)
            and not isinstance(c_tok, bool)
            and c_tok >= 0
        ):
            openai_usage = {
                "prompt_tokens": p_tok,
                "completion_tokens": c_tok,
                "total_tokens": p_tok + c_tok,
            }
            cost = usage.get("cost_usd")
            if isinstance(cost, (int, float)) and not isinstance(cost, bool) and math.isfinite(cost):
                openai_usage["cost"] = float(cost)

    created = int(time.time())
    if stream:
        delta: dict[str, Any] = {"role": "assistant"}
        if text:
            delta["content"] = text
        if thinking:
            delta["reasoning_content"] = thinking
        if tool_calls:
            delta["tool_calls"] = tool_calls
        content_chunk = {
            "id": response_id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": None}],
        }
        final_chunk: dict[str, Any] = {
            "id": response_id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [{"index": 0, "delta": {}, "finish_reason": normalized_finish}],
        }
        if openai_usage:
            final_chunk["usage"] = openai_usage
        raw_sse = (
            f"data: {json.dumps(content_chunk)}\n\n"
            f"data: {json.dumps(final_chunk)}\n\n"
            "data: [DONE]\n\n"
        )
        return {"ok": True, "raw_text": raw_sse, "content_type": "text/event-stream", "usage": openai_usage}

    message: dict[str, Any] = {
        "role": "assistant",
        "content": text if text else (None if tool_calls else ""),
    }
    if thinking:
        message["reasoning_content"] = thinking
    if tool_calls:
        message["tool_calls"] = [{"id": tc["id"], "type": tc["type"], "function": tc["function"]} for tc in tool_calls]

    response: dict[str, Any] = {
        "id": response_id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{"index": 0, "message": message, "finish_reason": normalized_finish}],
    }
    if openai_usage:
        response["usage"] = openai_usage
    return {
        "ok": True,
        "raw_text": json.dumps(response),
        "content_type": "application/json",
        "usage": openai_usage,
    }


def invoke_llmfs_generation(
    *,
    socket_path: str,
    account: str,
    model: str,
    doc: dict[str, Any],
    timeout_seconds: float = 120.0,
    max_response_bytes: int = MAX_RESPONSE_BYTES,
) -> list[dict[str, Any]]:
    """Execute one generation over Alan OS Host's `/mnt/llm/accounts/<account>/call/<model>` `aP` socket."""
    if not hasattr(socket, "AF_UNIX"):
        raise RuntimeError("AF_UNIX sockets are unavailable on this platform")
    safe_account = assert_safe_ap_walk_component("account", account)
    safe_model = assert_safe_ap_walk_component("model", encode_llmfs_model_component(model))
    deadline = time.monotonic() + max(5.0, float(timeout_seconds))

    def remaining() -> float:
        rem = deadline - time.monotonic()
        if rem <= 0:
            raise TimeoutError("llmfs generation timed out")
        return max(0.05, rem)

    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    rfile = None
    open_fids: list[int] = []
    next_tag = 1
    next_fid = 1

    try:
        sock.settimeout(min(5.0, remaining()))
        sock.connect(socket_path)
        rfile = sock.makefile("rb")

        def rpc(request: dict[str, Any], *, op_timeout: float | None = None) -> Any:
            nonlocal next_tag
            tag = next_tag
            next_tag += 1
            sock.settimeout(op_timeout if op_timeout is not None else remaining())
            wire = (json.dumps({"tag": tag, "request": request}, separators=(",", ":")) + "\n").encode("utf-8")
            sock.sendall(wire)
            while True:
                raw_line = rfile.readline()
                if not raw_line:
                    raise ConnectionResetError("aP socket closed")
                line = raw_line.decode("utf-8").strip()
                if not line:
                    continue
                try:
                    frame = json.loads(line)
                except json.JSONDecodeError as exc:
                    raise RuntimeError(f"Malformed aP wire frame: {exc}") from exc
                if frame.get("tag") != tag:
                    continue
                if frame.get("status") == "ok":
                    return frame.get("response")
                raise ApRpcError(str(frame.get("code") or "unknown"))

        # 1. LocalAttachment handshake: 4-byte BE length + {"op":"attach_client"}
        hs_bytes = json.dumps({"op": "attach_client"}, separators=(",", ":")).encode("utf-8")
        sock.settimeout(min(5.0, remaining()))
        sock.sendall(struct.pack(">I", len(hs_bytes)) + hs_bytes)

        base_names = ["mnt", "llm", "accounts", safe_account, "call", safe_model]

        # 2. Allocate generation via `clone`
        clone_fid = next_fid
        next_fid += 1
        rpc({"op": "walk", "fid": 0, "newfid": clone_fid, "names": [*base_names, "clone"]})
        open_fids.append(clone_fid)
        rpc({"op": "open", "fid": clone_fid, "mode": "read_write"})
        clone_read = rpc({"op": "read", "fid": clone_fid, "offset": 0, "count": 4096})
        gen_raw = bytes(clone_read.get("data") or []).decode("utf-8").strip()
        gen_id = assert_safe_ap_walk_component("genId", gen_raw)

        # 3. Write WireRequestDocV2 to `<genId>/data` in 64 KiB chunks and commit on clunk.
        data_fid = next_fid
        next_fid += 1
        rpc({"op": "walk", "fid": 0, "newfid": data_fid, "names": [*base_names, gen_id, "data"]})
        open_fids.append(data_fid)
        rpc({"op": "open", "fid": data_fid, "mode": "write"})
        doc_bytes = json.dumps(doc, separators=(",", ":")).encode("utf-8")
        for offset in range(0, len(doc_bytes), WRITE_CHUNK_BYTES):
            chunk = doc_bytes[offset : offset + WRITE_CHUNK_BYTES]
            rpc({"op": "write", "fid": data_fid, "offset": offset, "data": list(chunk)})

        commit_err: ApRpcError | None = None
        try:
            rpc({"op": "clunk", "fid": data_fid})
        except ApRpcError as exc:
            commit_err = exc
        finally:
            if data_fid in open_fids:
                open_fids.remove(data_fid)

        # 4. Stream `<genId>/events` until terminal record (`done` / `error` / `aborted` / `rejected`).
        events: list[dict[str, Any]] = []
        try:
            events_fid = next_fid
            next_fid += 1
            rpc({"op": "walk", "fid": 0, "newfid": events_fid, "names": [*base_names, gen_id, "events"]})
            open_fids.append(events_fid)
            rpc({"op": "open", "fid": events_fid, "mode": "read"})

            decoder = codecs.getincrementaldecoder("utf-8")()
            read_offset = 0
            total_bytes = 0
            carry = ""
            finished = False
            while not finished:
                res = rpc({"op": "read", "fid": events_fid, "offset": read_offset, "count": 65536})
                raw_data = res.get("data") if isinstance(res, dict) else None
                if not isinstance(raw_data, list) or not raw_data:
                    break
                total_bytes += len(raw_data)
                if total_bytes > max_response_bytes:
                    raise RuntimeError("llmfs response exceeded max_response_bytes")
                read_offset += len(raw_data)
                carry += decoder.decode(bytes(raw_data))
                lines = carry.split("\n")
                carry = lines.pop()
                for line in lines:
                    if not line.strip():
                        continue
                    ev = json.loads(line)
                    events.append(ev)
                    if ev.get("done") or ev.get("error") or ev.get("aborted") or ev.get("rejected"):
                        finished = True
            carry += decoder.decode(b"", final=True)
            if carry.strip():
                events.append(json.loads(carry.strip()))
        except Exception:
            if commit_err is not None:
                raise commit_err
            raise

        if commit_err is not None and not any(
            isinstance(ev, dict) and (ev.get("done") or ev.get("error") or ev.get("aborted") or ev.get("rejected"))
            for ev in events
        ):
            raise commit_err
        return events
    finally:
        if rfile is not None:
            for fid in reversed(list(open_fids)):
                try:
                    sock.settimeout(0.5)
                    tag = next_tag
                    next_tag += 1
                    wire = (json.dumps({"tag": tag, "request": {"op": "clunk", "fid": fid}}, separators=(",", ":")) + "\n").encode("utf-8")
                    sock.sendall(wire)
                    rfile.readline()
                except Exception:
                    break
            try:
                rfile.close()
            except OSError:
                pass
        try:
            sock.close()
        except OSError:
            pass


def read_llmfs_account_json(
    *,
    socket_path: str,
    account: str,
    file_name: str,
    timeout_seconds: float = 5.0,
    max_bytes: int = 65536,
) -> dict[str, Any]:
    """Read one small non-secret JSON document from `/mnt/llm/accounts/<account>/<file_name>`."""
    if not hasattr(socket, "AF_UNIX"):
        raise RuntimeError("AF_UNIX sockets are unavailable on this platform")
    safe_account = assert_safe_ap_walk_component("account", account)
    safe_file = assert_safe_ap_walk_component("file", file_name)
    deadline = time.monotonic() + max(1.0, float(timeout_seconds))

    def remaining() -> float:
        rem = deadline - time.monotonic()
        if rem <= 0:
            raise TimeoutError("llmfs account read timed out")
        return max(0.05, rem)

    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    rfile = None
    open_fid: int | None = None
    next_tag = 1

    try:
        sock.settimeout(min(2.0, remaining()))
        sock.connect(socket_path)
        rfile = sock.makefile("rb")

        def rpc(request: dict[str, Any]) -> Any:
            nonlocal next_tag
            tag = next_tag
            next_tag += 1
            sock.settimeout(remaining())
            wire = (json.dumps({"tag": tag, "request": request}, separators=(",", ":")) + "\n").encode("utf-8")
            sock.sendall(wire)
            while True:
                raw_line = rfile.readline()
                if not raw_line:
                    raise ConnectionResetError("aP socket closed")
                line = raw_line.decode("utf-8").strip()
                if not line:
                    continue
                frame = json.loads(line)
                if frame.get("tag") != tag:
                    continue
                if frame.get("status") == "ok":
                    return frame.get("response")
                raise ApRpcError(str(frame.get("code") or "unknown"))

        hs_bytes = json.dumps({"op": "attach_client"}, separators=(",", ":")).encode("utf-8")
        sock.settimeout(min(2.0, remaining()))
        sock.sendall(struct.pack(">I", len(hs_bytes)) + hs_bytes)

        fid = 1
        rpc({"op": "walk", "fid": 0, "newfid": fid, "names": ["mnt", "llm", "accounts", safe_account, safe_file]})
        open_fid = fid
        rpc({"op": "open", "fid": fid, "mode": "read"})

        chunks: list[bytes] = []
        offset = 0
        while offset < max_bytes:
            res = rpc({"op": "read", "fid": fid, "offset": offset, "count": min(65536, max_bytes - offset)})
            raw_data = res.get("data") if isinstance(res, dict) else None
            if not isinstance(raw_data, list) or not raw_data:
                break
            chunks.append(bytes(raw_data))
            offset += len(raw_data)

        parsed = json.loads(b"".join(chunks).decode("utf-8"))
        if not isinstance(parsed, dict):
            raise RuntimeError(f"llmfs account document {safe_file} is not a JSON object")
        return parsed
    finally:
        if rfile is not None:
            if open_fid is not None:
                try:
                    sock.settimeout(0.3)
                    wire = (
                        json.dumps({"tag": next_tag, "request": {"op": "clunk", "fid": open_fid}}, separators=(",", ":"))
                        + "\n"
                    ).encode("utf-8")
                    sock.sendall(wire)
                    rfile.readline()
                except Exception:
                    pass
            try:
                rfile.close()
            except OSError:
                pass
        try:
            sock.close()
        except OSError:
            pass


class AlanLlmFsHttpBridge:
    """Ephemeral 127.0.0.1 OpenAI Chat Completions HTTP shim backed by Alan `/mnt/llm` `aP`."""

    def __init__(
        self,
        *,
        socket_path: str,
        account: str,
        default_model: str = "gpt-5.4",
        reasoning_effort: str | None = None,
        timeout_seconds: float = 120.0,
        invoke_impl: Callable[..., list[dict[str, Any]]] = invoke_llmfs_generation,
        read_account_json_impl: Callable[..., dict[str, Any]] = read_llmfs_account_json,
    ) -> None:
        self.socket_path = os.path.abspath(os.path.expanduser(socket_path))
        self.account = assert_safe_ap_walk_component("account", account)
        self.default_model = str(default_model or "").strip() or "gpt-5.4"
        self.reasoning_effort = normalize_reasoning_effort(reasoning_effort)
        self.timeout_seconds = float(timeout_seconds)
        self.invoke_impl = invoke_impl
        self.read_account_json_impl = read_account_json_impl
        self.auth_token = f"alan-llmfs-local-{secrets.token_hex(16)}"
        self._httpd: ThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None

    @property
    def base_url(self) -> str:
        if self._httpd is None:
            raise RuntimeError("AlanLlmFsHttpBridge has not been started")
        host, port = self._httpd.server_address[:2]
        return f"http://{host}:{port}/v1"

    def start(self) -> "AlanLlmFsHttpBridge":
        if self._httpd is not None:
            return self
        bridge = self

        class _Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                return

            def _send_bytes(self, status: int, content_type: str, payload: bytes) -> None:
                self.send_response(status)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(payload)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(payload)

            def _send_error_json(self, status: int, message: str) -> None:
                body = json.dumps({"error": {"message": message, "type": "llmfs_bridge_error"}}).encode("utf-8")
                self._send_bytes(status, "application/json", body)

            def do_POST(self) -> None:  # noqa: N802
                path = self.path.split("?", 1)[0]
                if path not in ("/v1/chat/completions", "/chat/completions"):
                    self._send_error_json(404, f"Unsupported path: {path}")
                    return

                auth_header = (self.headers.get("Authorization") or "").strip()
                expected = f"Bearer {bridge.auth_token}"
                if not hmac.compare_digest(auth_header, expected):
                    self._send_error_json(401, "Unauthorized local llmfs bridge request")
                    return

                try:
                    content_length = int(self.headers.get("Content-Length") or "0")
                except ValueError:
                    self._send_error_json(400, "Invalid Content-Length header")
                    return
                if content_length <= 0 or content_length > MAX_REQUEST_BYTES:
                    self._send_error_json(413, "Request body empty or exceeds limit")
                    return

                raw_body = self.rfile.read(content_length)
                try:
                    parsed = json.loads(raw_body.decode("utf-8"))
                    if not isinstance(parsed, dict):
                        raise ValueError("Request body must be a JSON object")
                    model = str(parsed.get("model") or "").strip() or bridge.default_model
                    stream = bool(parsed.get("stream"))
                    doc = build_llmfs_request_doc(parsed, reasoning_effort=bridge.reasoning_effort)
                except (UnicodeDecodeError, json.JSONDecodeError, ValueError) as exc:
                    self._send_error_json(400, f"Invalid Chat Completions request: {exc}")
                    return

                try:
                    events = bridge.invoke_impl(
                        socket_path=bridge.socket_path,
                        account=bridge.account,
                        model=model,
                        doc=doc,
                        timeout_seconds=bridge.timeout_seconds,
                    )
                except TimeoutError as exc:
                    self._send_error_json(504, str(exc))
                    return
                except (FileNotFoundError, ConnectionRefusedError, ConnectionResetError, OSError) as exc:
                    self._send_error_json(502, f"Alan aP socket error: {exc}")
                    return
                except ApRpcError as exc:
                    if exc.ap_code == "no_access":
                        try:
                            cooldown_doc = bridge.read_account_json_impl(
                                socket_path=bridge.socket_path,
                                account=bridge.account,
                                file_name="cooldown",
                                timeout_seconds=2.0,
                            )
                            cooldown = cooldown_doc.get("cooldown") if isinstance(cooldown_doc, dict) else None
                            if (
                                isinstance(cooldown, dict)
                                and cooldown.get("active") is True
                                and str(cooldown.get("kind") or "").strip().lower() == "auth_failed"
                            ):
                                reason = str(cooldown.get("reason") or "").strip()
                                detail = f" ({reason})" if reason else ""
                                self._send_error_json(
                                    401,
                                    f"Alan /mnt/llm account {bridge.account!r} auth_failed cooldown{detail}",
                                )
                                return
                        except Exception:
                            pass
                    self._send_error_json(502, f"Alan /mnt/llm invocation error: {exc}")
                    return
                except Exception as exc:
                    self._send_error_json(502, f"Alan /mnt/llm invocation error: {exc}")
                    return

                assembled = assemble_openai_response_from_llmfs_events(events, stream=stream, model=model)
                if not assembled.get("ok"):
                    self._send_error_json(int(assembled.get("http_status") or 502), str(assembled.get("error") or "llmfs error"))
                    return
                self._send_bytes(
                    200,
                    str(assembled.get("content_type") or "application/json"),
                    str(assembled["raw_text"]).encode("utf-8"),
                )

        self._httpd = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        self._httpd.daemon_threads = True
        self._thread = threading.Thread(target=self._httpd.serve_forever, daemon=True, name="cadio-alan-llmfs-bridge")
        self._thread.start()
        return self

    def close(self) -> None:
        if self._httpd is not None:
            try:
                self._httpd.shutdown()
            finally:
                self._httpd.server_close()
                self._httpd = None
        if self._thread is not None:
            self._thread.join(timeout=2.0)
            self._thread = None

    def __enter__(self) -> "AlanLlmFsHttpBridge":
        return self.start()

    def __exit__(self, _exc_type: Any, _exc: Any, _tb: Any) -> None:
        self.close()

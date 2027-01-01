#!/usr/bin/env python3
"""Offline unit and loopback-socket integration tests for scripts/eval_llmfs_bridge.py."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import socket
import struct
import sys
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPTS_DIR = REPO_ROOT / "scripts"
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import eval_llmfs_bridge as bridge  # noqa: E402
import run_eval_scorecard as sc  # noqa: E402


class FakeApServer:
    """Minimal local AF_UNIX Alan `aP` fileserver implementing the `/mnt/llm` clone/data/events protocol."""

    def __init__(
        self,
        sock_path: Path,
        *,
        events: list[dict] | None = None,
        clunk_data_error: str | None = None,
        gen_id: str = "gen-42",
    ) -> None:
        self.sock_path = sock_path
        self.events = events if events is not None else [{"text": "ok", "done": True}]
        self.clunk_data_error = clunk_data_error
        self.gen_id = gen_id
        self.captured_handshake: dict | None = None
        self.captured_walks: list[list[str]] = []
        self.captured_docs: list[dict] = []
        self.captured_write_chunks: list[int] = []
        self._stop = threading.Event()
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._sock.bind(str(sock_path))
        self._sock.listen(8)
        self._sock.settimeout(0.1)
        self._thread = threading.Thread(target=self._serve, daemon=True)

    def start(self) -> "FakeApServer":
        self._thread.start()
        return self

    def close(self) -> None:
        self._stop.set()
        try:
            self._sock.close()
        except OSError:
            pass
        self._thread.join(timeout=2.0)
        try:
            self.sock_path.unlink(missing_ok=True)
        except OSError:
            pass

    def __enter__(self) -> "FakeApServer":
        return self.start()

    def __exit__(self, _et, _ev, _tb) -> None:
        self.close()

    def _serve(self) -> None:
        while not self._stop.is_set():
            try:
                conn, _ = self._sock.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            threading.Thread(target=self._handle_conn, args=(conn,), daemon=True).start()

    def _handle_conn(self, conn: socket.socket) -> None:
        fids: dict[int, list[str]] = {}
        data_buf = bytearray()
        events_payload = ("\n".join(json.dumps(ev) for ev in self.events) + "\n").encode("utf-8") if self.events else b""
        try:
            rfile = conn.makefile("rb")
            len_hdr = rfile.read(4)
            if len(len_hdr) < 4:
                return
            hs_len = struct.unpack(">I", len_hdr)[0]
            self.captured_handshake = json.loads(rfile.read(hs_len).decode("utf-8"))

            while True:
                raw_line = rfile.readline()
                if not raw_line:
                    break
                frame = json.loads(raw_line.decode("utf-8"))
                tag = frame["tag"]
                req = frame["request"]
                op = req["op"]
                reply: dict
                if op == "walk":
                    names = list(req["names"])
                    self.captured_walks.append(names)
                    fids[int(req["newfid"])] = names
                    reply = {"tag": tag, "status": "ok", "response": {"qids": []}}
                elif op == "open":
                    reply = {"tag": tag, "status": "ok", "response": {}}
                elif op == "read":
                    fid = int(req["fid"])
                    offset = int(req.get("offset", 0))
                    count = int(req.get("count", 4096))
                    target = fids.get(fid, [])
                    if target and target[-1] == "clone":
                        blob = (self.gen_id + "\n").encode("utf-8") if offset == 0 else b""
                    elif target and target[-1] == "events":
                        blob = events_payload[offset : offset + count]
                    else:
                        blob = b""
                    reply = {"tag": tag, "status": "ok", "response": {"data": list(blob)}}
                elif op == "write":
                    chunk = bytes(req.get("data") or [])
                    self.captured_write_chunks.append(len(chunk))
                    offset = int(req.get("offset", 0))
                    if offset == len(data_buf):
                        data_buf.extend(chunk)
                    else:
                        end = offset + len(chunk)
                        if end > len(data_buf):
                            data_buf.extend(b"\x00" * (end - len(data_buf)))
                        data_buf[offset:end] = chunk
                    reply = {"tag": tag, "status": "ok", "response": {"count": len(chunk)}}
                elif op == "clunk":
                    fid = int(req["fid"])
                    target = fids.pop(fid, [])
                    if target and target[-1] == "data":
                        if data_buf:
                            self.captured_docs.append(json.loads(data_buf.decode("utf-8")))
                        if self.clunk_data_error:
                            reply = {"tag": tag, "status": "error", "code": self.clunk_data_error}
                        else:
                            reply = {"tag": tag, "status": "ok", "response": {}}
                    else:
                        reply = {"tag": tag, "status": "ok", "response": {}}
                else:
                    reply = {"tag": tag, "status": "error", "code": f"unsupported:{op}"}
                conn.sendall((json.dumps(reply) + "\n").encode("utf-8"))
        except Exception:
            pass
        finally:
            try:
                conn.close()
            except OSError:
                pass


class EvalLlmFsBridgeTests(unittest.TestCase):
    def setUp(self) -> None:
        clean = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("CADIO_EVAL_", "ALAN_", "OPENAI_"))
            and k.lower() not in ("http_proxy", "https_proxy", "all_proxy", "no_proxy")
        }
        patcher = mock.patch.dict(os.environ, clean, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_walk_validation_encoding_socket_discovery_and_finish_reason_normalization(self) -> None:
        for bad in ("", ".", "..", "a/b", "a\\b", "a\x00b", "a\nb", "a\rb"):
            with self.assertRaises(ValueError, msg=repr(bad)):
                bridge.assert_safe_ap_walk_component("account", bad)

        self.assertEqual(bridge.encode_llmfs_model_component("deepseek/deepseek-v4.1-flash"), "deepseek%2Fdeepseek-v4.1-flash")
        self.assertEqual(bridge.encode_llmfs_model_component("a%b/c"), "a%25b%2Fc")

        # Socket discovery precedence: ALAN_EVAL_AP_SOCKET > ALAN_AP_SOCKET > platform default.
        self.assertEqual(
            bridge.default_alan_ap_socket_path({"ALAN_AP_SOCKET": "/tmp/shared-ap.sock", "ALAN_EVAL_AP_SOCKET": "/tmp/eval-ap.sock"}),
            os.path.abspath("/tmp/eval-ap.sock"),
        )
        self.assertEqual(
            bridge.default_alan_ap_socket_path({"ALAN_AP_SOCKET": "/tmp/shared-ap.sock"}),
            os.path.abspath("/tmp/shared-ap.sock"),
        )
        self.assertTrue(
            bridge.default_alan_ap_socket_path({"XDG_RUNTIME_DIR": "/run/user/1000"}, platform_name="linux").endswith(
                "/run/user/1000/alan/run/namespace.ap.sock"
            )
        )

        # Gemini uppercase finish reasons & tool_calls normalization.
        self.assertEqual(bridge.normalize_openai_finish_reason("STOP", False), "stop")
        self.assertEqual(bridge.normalize_openai_finish_reason("STOP", True), "tool_calls")
        self.assertEqual(bridge.normalize_openai_finish_reason("MAX_TOKENS", False), "length")
        self.assertEqual(bridge.normalize_openai_finish_reason("SAFETY", False), "content_filter")
        self.assertEqual(bridge.normalize_openai_finish_reason("TOOL_USE", True), "tool_calls")

        # Invalid reasoning effort rejected fail-closed.
        with self.assertRaises(ValueError):
            bridge.normalize_reasoning_effort("ultra")

    def test_request_doc_translation_preserves_system_tools_tool_calls_and_reasoning(self) -> None:
        doc = bridge.build_llmfs_request_doc(
            {
                "model": "google-vertex/gemini-4-neon",
                "messages": [
                    {"role": "system", "content": "Be exact."},
                    {"role": "developer", "content": "Check bounds."},
                    {"role": "user", "content": [{"type": "text", "text": "Make a plate."}]},
                    {
                        "role": "assistant",
                        "content": "",
                        "reasoning_content": "plan",
                        "tool_calls": [
                            {
                                "id": "call_1",
                                "type": "function",
                                "function": {"name": "doc__create_body", "arguments": '{"w": 10}'},
                            }
                        ],
                    },
                    {"role": "tool", "tool_call_id": "call_1", "content": '{"ok": true}'},
                ],
                "tools": [
                    {
                        "type": "function",
                        "function": {
                            "name": "doc__create_body",
                            "description": "Create body",
                            "parameters": {"type": "object", "properties": {"w": {"type": "number"}}},
                        },
                    }
                ],
                "max_tokens": 1024,
                "temperature": 0.2,
            },
            reasoning_effort="high",
        )
        self.assertEqual(doc["version"], 2)
        self.assertEqual(doc["system"], "Be exact.\n\nCheck bounds.")
        self.assertEqual(len(doc["messages"]), 3)
        self.assertEqual(doc["messages"][1]["thinking"], "plan")
        self.assertEqual(doc["messages"][1]["tool_calls"][0]["arguments"], {"w": 10})
        self.assertEqual(doc["messages"][2]["tool_call_id"], "call_1")
        self.assertEqual(doc["tools"][0]["name"], "doc__create_body")
        self.assertEqual(doc["max_tokens"], 1024)
        self.assertEqual(doc["temperature"], 0.2)
        self.assertEqual(doc["reasoning"], {"effort": "high"})

    def test_loopback_bridge_roundtrip_over_fake_ap_unix_socket_with_tool_calls_and_chunked_write(self) -> None:
        if not hasattr(socket, "AF_UNIX"):
            self.skipTest("AF_UNIX unavailable")

        events = [
            {"provider_response_id": "resp-99", "thinking": "checking geometry"},
            {"tool_call": {"index": 0, "id": "tc_1", "name": "doc__create_body", "arguments_delta": '{"w":'}},
            {"tool_call": {"index": 0, "arguments_delta": "40}"}},
            {"usage": {"prompt_tokens": 120, "completion_tokens": 35, "cost_usd": 0.0042}},
            {"finish_reason": "STOP", "done": True},
        ]
        with tempfile.TemporaryDirectory(prefix="cadio-ap-test-") as tmp:
            sock_path = Path(tmp) / "namespace.ap.sock"
            with FakeApServer(sock_path, events=events) as ap_srv:
                verified = bridge.verify_ap_socket_ready(str(sock_path), "vertex-prod", "high")
                self.assertEqual(os.path.realpath(verified), os.path.realpath(str(sock_path)))

                with bridge.AlanLlmFsHttpBridge(
                    socket_path=str(sock_path),
                    account="vertex-prod",
                    default_model="google/gemini-4-neon",
                    reasoning_effort="high",
                ) as http_bridge:
                    url = http_bridge.base_url + "/chat/completions"

                    # 1. Unauthorized call rejected with 401.
                    bad_req = urllib.request.Request(
                        url,
                        data=json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8"),
                        headers={"Authorization": "Bearer wrong-token", "Content-Type": "application/json"},
                    )
                    with self.assertRaises(urllib.error.HTTPError) as unauth:
                        urllib.request.urlopen(bad_req, timeout=5.0)
                    self.assertEqual(unauth.exception.code, 401)
                    unauth.exception.close()

                    # 2. Authorized large (>64 KiB) request exercises chunked aP writes and tool_call reassembly.
                    big_prompt = "x" * (bridge.WRITE_CHUNK_BYTES + 1024)
                    req = urllib.request.Request(
                        url,
                        data=json.dumps(
                            {
                                "model": "google/gemini-4-neon",
                                "messages": [{"role": "user", "content": big_prompt}],
                                "max_tokens": 512,
                            }
                        ).encode("utf-8"),
                        headers={
                            "Authorization": f"Bearer {http_bridge.auth_token}",
                            "Content-Type": "application/json",
                        },
                    )
                    with urllib.request.urlopen(req, timeout=5.0) as resp:
                        self.assertEqual(resp.status, 200)
                        body = json.loads(resp.read().decode("utf-8"))

                    self.assertEqual(ap_srv.captured_handshake, {"op": "attach_client"})
                    self.assertIn(
                        ["mnt", "llm", "accounts", "vertex-prod", "call", "google%2Fgemini-4-neon", "clone"],
                        ap_srv.captured_walks,
                    )
                    self.assertGreaterEqual(len(ap_srv.captured_write_chunks), 2)
                    self.assertEqual(ap_srv.captured_docs[0]["reasoning"], {"effort": "high"})

                    choice = body["choices"][0]
                    self.assertEqual(choice["finish_reason"], "tool_calls")
                    self.assertEqual(choice["message"]["reasoning_content"], "checking geometry")
                    self.assertEqual(choice["message"]["tool_calls"][0]["id"], "tc_1")
                    self.assertEqual(choice["message"]["tool_calls"][0]["function"]["name"], "doc__create_body")
                    self.assertEqual(choice["message"]["tool_calls"][0]["function"]["arguments"], '{"w":40}')
                    self.assertEqual(body["usage"]["prompt_tokens"], 120)
                    self.assertEqual(body["usage"]["completion_tokens"], 35)
                    self.assertEqual(body["usage"]["total_tokens"], 155)
                    self.assertAlmostEqual(body["usage"]["cost"], 0.0042)

                    # 3. Streaming SSE mode returns chunked SSE + [DONE].
                    sse_req = urllib.request.Request(
                        url,
                        data=json.dumps({"messages": [{"role": "user", "content": "stream"}], "stream": True}).encode("utf-8"),
                        headers={
                            "Authorization": f"Bearer {http_bridge.auth_token}",
                            "Content-Type": "application/json",
                        },
                    )
                    with urllib.request.urlopen(sse_req, timeout=5.0) as resp:
                        self.assertEqual(resp.status, 200)
                        self.assertIn("text/event-stream", resp.headers.get("Content-Type", ""))
                        sse_text = resp.read().decode("utf-8")
                    self.assertIn("data: [DONE]", sse_text)
                    self.assertIn('"finish_reason": "tool_calls"', sse_text)

    def test_loopback_bridge_recovers_clunk_rate_limit_and_fails_closed_on_missing_done_or_socket(self) -> None:
        if not hasattr(socket, "AF_UNIX"):
            self.skipTest("AF_UNIX unavailable")

        with tempfile.TemporaryDirectory(prefix="cadio-ap-err-") as tmp:
            root = Path(tmp)
            # Missing socket fails closed.
            with self.assertRaises(RuntimeError):
                bridge.verify_ap_socket_ready(str(root / "missing.sock"), "vertex-prod")

            # Startup rejection on data clunk recovers terminal stream_error:rate_limit -> HTTP 429.
            rl_sock = root / "rl.sock"
            with FakeApServer(rl_sock, events=[{"error": "stream_error:rate_limit"}], clunk_data_error="io"):
                with bridge.AlanLlmFsHttpBridge(socket_path=str(rl_sock), account="vertex-prod") as http_bridge:
                    req = urllib.request.Request(
                        http_bridge.base_url + "/chat/completions",
                        data=json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8"),
                        headers={"Authorization": f"Bearer {http_bridge.auth_token}", "Content-Type": "application/json"},
                    )
                    with self.assertRaises(urllib.error.HTTPError) as err:
                        urllib.request.urlopen(req, timeout=5.0)
                    self.assertEqual(err.exception.code, 429)
                    err.exception.close()

            # Truncated event stream without done=True fails closed with HTTP 503.
            trunc_sock = root / "trunc.sock"
            with FakeApServer(trunc_sock, events=[{"text": "partial"}]):
                with bridge.AlanLlmFsHttpBridge(socket_path=str(trunc_sock), account="vertex-prod") as http_bridge:
                    req = urllib.request.Request(
                        http_bridge.base_url + "/chat/completions",
                        data=json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8"),
                        headers={"Authorization": f"Bearer {http_bridge.auth_token}", "Content-Type": "application/json"},
                    )
                    with self.assertRaises(urllib.error.HTTPError) as err:
                        urllib.request.urlopen(req, timeout=5.0)
                    self.assertEqual(err.exception.code, 503)
                    err.exception.close()

    def test_native_eval_runner_wires_zero_api_key_alan_bridge_end_to_end(self) -> None:
        if not hasattr(socket, "AF_UNIX"):
            self.skipTest("AF_UNIX unavailable")

        sha = "a" * 40
        with tempfile.TemporaryDirectory(prefix="cadio-native-ap-") as tmp:
            root = Path(tmp)
            bin_path = root / "cadio"
            bin_path.write_text("#!/bin/sh\necho 'cadio 0.1.2 (aaaaaaa)'\n", encoding="utf-8")
            bin_path.chmod(0o755)
            sock_path = root / "namespace.ap.sock"

            with FakeApServer(
                sock_path,
                events=[
                    {"text": "done", "usage": {"prompt_tokens": 10, "completion_tokens": 5}},
                    {"finish_reason": "STOP", "done": True},
                ],
            ) as ap_srv:
                runner = sc.NativeCadioEvalRunner(
                    mode="live",
                    binary_path=bin_path,
                    candidate_sha=sha,
                    live_model="google/gemini-4-neon",
                    alan_account="vertex-prod",
                    alan_ap_socket=str(sock_path),
                    reasoning_effort="medium",
                )
                observed_env: dict[str, str] = {}

                def fake_agent_bench_invoke(cmd, *, cwd, env, timeout_sec):
                    observed_env.update(env)
                    # Simulate eval_live.py talking to OPENAI_BASE_URL with dummy local key,
                    # using child_env so any unstripped HTTP_PROXY would hijack loopback traffic!
                    with mock.patch.dict(os.environ, env, clear=True):
                        req = urllib.request.Request(
                            env["OPENAI_BASE_URL"] + "/chat/completions",
                            data=json.dumps({"model": "google/gemini-4-neon", "messages": [{"role": "user", "content": "ping"}]}).encode("utf-8"),
                            headers={"Authorization": f"Bearer {env['OPENAI_API_KEY']}", "Content-Type": "application/json"},
                        )
                        with urllib.request.urlopen(req, timeout=5.0) as resp:
                            data = json.loads(resp.read().decode("utf-8"))
                    self.assertEqual(data["choices"][0]["message"]["content"], "done")
                    out_idx = cmd.index("--json-out") + 1
                    Path(cmd[out_idx]).write_text(
                        json.dumps({"metadata": {"estimated_spend_usd": 0.01, "budget_exhausted": False}, "tasks": []}),
                        encoding="utf-8",
                    )
                    return {"returncode": 0, "stdout": "", "stderr": "", "timed_out": False, "spawn_error": False, "latency_ms": 15}

                res = runner._run_agent_bench(
                    5.0,
                    invoke=fake_agent_bench_invoke,
                    base_env={
                        "OPENAI_API_KEY": "sk-ambient-must-not-override-alan-account",
                        "HTTP_PROXY": "http://127.0.0.1:7890",
                        "HTTPS_PROXY": "http://127.0.0.1:7890",
                        "http_proxy": "http://127.0.0.1:7890",
                        "ALL_PROXY": "socks5://127.0.0.1:7890",
                    },
                )
                self.assertTrue(res["ok"], res)
                for proxy_key in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
                    self.assertNotIn(proxy_key, observed_env)
                self.assertEqual(observed_env.get("NO_PROXY"), "127.0.0.1,localhost")
                self.assertEqual(observed_env.get("no_proxy"), "127.0.0.1,localhost")
                self.assertTrue(observed_env["OPENAI_BASE_URL"].startswith("http://127.0.0.1:"))
                self.assertTrue(observed_env["OPENAI_API_KEY"].startswith("alan-llmfs-local-"))
                self.assertEqual(ap_srv.captured_docs[0]["reasoning"], {"effort": "medium"})

            # Missing Alan socket fails closed cleanly with zero unknown spend.
            missing_runner = sc.NativeCadioEvalRunner(
                mode="live",
                binary_path=bin_path,
                candidate_sha=sha,
                alan_account="vertex-prod",
                alan_ap_socket=str(root / "gone.sock"),
            )
            fail_res = missing_runner._run_agent_bench(5.0, base_env={})
            self.assertFalse(fail_res["ok"])
            self.assertFalse(fail_res["unknown_spend"])
            self.assertEqual(fail_res["cost_usd"], 0.0)
            self.assertIn("preflight failed", fail_res["error"])

    def test_sanitize_tool_parameters_schema_inlines_defs_and_breaks_recursive_cycles(self) -> None:
        raw_schema = {
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "ShellParams",
            "type": "object",
            "properties": {
                "id": {"type": "string"},
                "selector": {
                    "description": "Face selector",
                    "anyOf": [{"$ref": "#/$defs/FaceSelector"}, {"type": "null"}],
                },
                "axis": {"$ref": "#/$defs/Axis", "description": "World axis"},
                "dangling": {"$ref": "#/$defs/DoesNotExist"},
            },
            "required": ["id"],
            "$defs": {
                "Axis": {"type": "string", "enum": ["x", "y", "z"]},
                "FaceSelector": {
                    "oneOf": [
                        {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "const": "bore"},
                            },
                            "required": ["kind"],
                        },
                        {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "const": "and"},
                                "selectors": {
                                    "type": "array",
                                    "items": {"$ref": "#/$defs/FaceSelector"},
                                },
                            },
                            "required": ["kind", "selectors"],
                        },
                        {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "const": "not"},
                                "selector": {"$ref": "#/$defs/FaceSelector"},
                            },
                            "required": ["kind", "selector"],
                        },
                    ]
                },
            },
        }
        snapshot = json.dumps(raw_schema, sort_keys=True)
        doc = bridge.build_llmfs_request_doc(
            {
                "model": "gemini-4-neon",
                "messages": [{"role": "user", "content": "Shell body"}],
                "tools": [
                    {
                        "type": "function",
                        "function": {
                            "name": "doc__shell",
                            "description": "Shell a body",
                            "parameters": raw_schema,
                        },
                    }
                ],
            }
        )
        # Caller schema must not be mutated.
        self.assertEqual(json.dumps(raw_schema, sort_keys=True), snapshot)

        params = doc["tools"][0]["parameters"]
        serialized = json.dumps(params)
        self.assertNotIn("$ref", serialized)
        self.assertNotIn("$defs", serialized)
        self.assertNotIn("$schema", serialized)
        # Non-recursive ref inlined with sibling description preserved.
        self.assertEqual(params["properties"]["axis"]["enum"], ["x", "y", "z"])
        self.assertEqual(params["properties"]["axis"]["description"], "World axis")
        # Recursive self-ref expanded once and broken on cycle.
        first_selector = params["properties"]["selector"]["anyOf"][0]
        self.assertEqual(len(first_selector["oneOf"]), 3)
        nested_and_item = first_selector["oneOf"][1]["properties"]["selectors"]["items"]
        self.assertEqual(nested_and_item["type"], "object")
        self.assertIn("FaceSelector", nested_and_item["description"])
        # Unresolvable ref degrades safely to object.
        self.assertEqual(params["properties"]["dangling"], {"type": "object"})

    def test_auth_errors_map_to_http_401_403_and_no_access_auth_cooldown_maps_to_401(self) -> None:
        if not hasattr(socket, "AF_UNIX"):
            self.skipTest("AF_UNIX unavailable")

        # 1. Direct event-stream classification: authentication -> 401, forbidden -> 403.
        auth_res = bridge.assemble_openai_response_from_llmfs_events([{"error": "stream_error:authentication"}])
        self.assertFalse(auth_res["ok"])
        self.assertEqual(auth_res["http_status"], 401)
        self.assertTrue(auth_res["unbilled"])

        forb_res = bridge.assemble_openai_response_from_llmfs_events([{"error": "stream_error:permission_denied"}])
        self.assertFalse(forb_res["ok"])
        self.assertEqual(forb_res["http_status"], 403)
        self.assertTrue(forb_res["unbilled"])

        # 2. Loopback HTTP bridge returns 401 for stream_error:authentication.
        with tempfile.TemporaryDirectory(prefix="cadio-ap-auth-") as tmp:
            root = Path(tmp)
            auth_sock = root / "auth.sock"
            with FakeApServer(auth_sock, events=[{"error": "stream_error:authentication"}]):
                with bridge.AlanLlmFsHttpBridge(socket_path=str(auth_sock), account="chatgpt-main") as http_bridge:
                    req = urllib.request.Request(
                        http_bridge.base_url + "/chat/completions",
                        data=json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8"),
                        headers={"Authorization": f"Bearer {http_bridge.auth_token}", "Content-Type": "application/json"},
                    )
                    with self.assertRaises(urllib.error.HTTPError) as err:
                        urllib.request.urlopen(req, timeout=5.0)
                    self.assertEqual(err.exception.code, 401)
                    body = json.loads(err.exception.read().decode("utf-8"))
                    self.assertIn("stream_error:authentication", body["error"]["message"])
                    err.exception.close()

            # 3. ApRpcError("no_access") with active auth_failed cooldown -> HTTP 401.
            def raise_no_access(**_kwargs):
                raise bridge.ApRpcError("no_access")

            with bridge.AlanLlmFsHttpBridge(
                socket_path=str(root / "unused.sock"),
                account="chatgpt-main",
                invoke_impl=raise_no_access,
                read_account_json_impl=lambda **_kw: {
                    "cooldown": {"active": True, "kind": "auth_failed", "reason": "stream_error:authentication"}
                },
            ) as http_bridge:
                req = urllib.request.Request(
                    http_bridge.base_url + "/chat/completions",
                    data=json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8"),
                    headers={"Authorization": f"Bearer {http_bridge.auth_token}", "Content-Type": "application/json"},
                )
                with self.assertRaises(urllib.error.HTTPError) as err:
                    urllib.request.urlopen(req, timeout=5.0)
                self.assertEqual(err.exception.code, 401)
                body = json.loads(err.exception.read().decode("utf-8"))
                self.assertIn("auth_failed", body["error"]["message"])
                err.exception.close()

            # 4. ApRpcError("no_access") with active rate_limited cooldown stays HTTP 502 (quota fallback path).
            with bridge.AlanLlmFsHttpBridge(
                socket_path=str(root / "unused.sock"),
                account="chatgpt-main",
                invoke_impl=raise_no_access,
                read_account_json_impl=lambda **_kw: {
                    "cooldown": {"active": True, "kind": "rate_limited", "reason": "429"}
                },
            ) as http_bridge:
                req = urllib.request.Request(
                    http_bridge.base_url + "/chat/completions",
                    data=json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8"),
                    headers={"Authorization": f"Bearer {http_bridge.auth_token}", "Content-Type": "application/json"},
                )
                with self.assertRaises(urllib.error.HTTPError) as err:
                    urllib.request.urlopen(req, timeout=5.0)
                self.assertEqual(err.exception.code, 502)
                err.exception.close()


if __name__ == "__main__":
    unittest.main()

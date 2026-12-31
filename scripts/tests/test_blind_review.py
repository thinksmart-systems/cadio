#!/usr/bin/env python3
"""Behavior-driven unit and local Unix-socket `aP` tests for Engine-A `scripts/blind_review.py`."""

from __future__ import annotations

import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import blind_review as br  # noqa: E402
import eval_llmfs_bridge as llmfs_bridge  # noqa: E402

SCRIPT_PATH = SCRIPTS_DIR / "blind_review.py"


def _clean_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("GIT_", "CADIO_BLIND_REVIEW_", "ALAN_EVAL_AP_SOCKET", "ALAN_AP_SOCKET"))
    }
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env["GIT_CONFIG_GLOBAL"] = "/dev/null"
    if extra:
        env.update(extra)
    return env


def _git(repo: Path, *args: str) -> str:
    res = subprocess.run(
        ["git", "-C", str(repo), "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args],
        env=_clean_env(),
        capture_output=True,
        text=True,
        check=True,
    )
    return res.stdout.strip()


def _create_temp_repo(base_dir: Path) -> tuple[Path, str, str]:
    repo = base_dir / "repo"
    repo.mkdir()
    _git(repo, "init", "-q", "-b", "main")
    _git(repo, "config", "user.name", "Test Builder")
    _git(repo, "config", "user.email", "builder@cadio.local")
    (repo / "kernel.rs").write_text(
        "\n".join([f"const CTX_{i}: i32 = {i};" for i in range(1, 10)])
        + "\npub fn volume(a: f64, b: f64) -> f64 { a * b }\n"
        + "\n".join([f"const AFTER_{i}: i32 = {i};" for i in range(1, 10)])
        + "\n",
        encoding="utf-8",
    )
    _git(repo, "add", ".")
    _git(repo, "commit", "-qm", "initial commit")
    base_sha = _git(repo, "rev-parse", "HEAD")

    _git(repo, "checkout", "-qb", "feat/volume-guard")
    text = (repo / "kernel.rs").read_text(encoding="utf-8")
    (repo / "kernel.rs").write_text(
        text.replace("a * b", "(a.abs()) * (b.abs())"),
        encoding="utf-8",
    )
    _git(repo, "add", ".")
    _git(repo, "commit", "-qm", "fix: clamp volume inputs")
    head_sha = _git(repo, "rev-parse", "HEAD")
    return repo, base_sha, head_sha


def _run_cli(args: list[str], *, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-B", str(SCRIPT_PATH), *args],
        env=env if env is not None else _clean_env(),
        capture_output=True,
        text=True,
    )


class _MockApLlmFsServer:
    """Real AF_UNIX mock implementing Alan's `/mnt/llm` `aP` clone/data/events protocol."""

    def __init__(self, sock_path: str, *, on_generation, on_clone=None, get_account_state=None) -> None:
        self.sock_path = sock_path
        self.on_generation = on_generation
        self.on_clone = on_clone
        self.get_account_state = get_account_state
        self._stop = threading.Event()
        self._srv: socket.socket | None = None
        self._thread: threading.Thread | None = None
        self._gen_seq = 0
        self._lock = threading.Lock()

    def __enter__(self) -> "_MockApLlmFsServer":
        srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        srv.bind(self.sock_path)
        srv.listen(16)
        srv.settimeout(0.1)
        self._srv = srv
        self._thread = threading.Thread(target=self._serve, daemon=True)
        self._thread.start()
        return self

    def __exit__(self, *_exc) -> None:
        self._stop.set()
        if self._srv is not None:
            try:
                self._srv.close()
            except OSError:
                pass
        if self._thread is not None:
            self._thread.join(timeout=2.0)

    def _serve(self) -> None:
        assert self._srv is not None
        while not self._stop.is_set():
            try:
                conn, _ = self._srv.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            threading.Thread(target=self._handle_conn, args=(conn,), daemon=True).start()

    def _handle_conn(self, conn: socket.socket) -> None:
        with conn:
            rfile = conn.makefile("rb")
            len_hdr = rfile.read(4)
            if len(len_hdr) < 4:
                return
            hs_len = struct.unpack(">I", len_hdr)[0]
            hs = json.loads(rfile.read(hs_len).decode("utf-8"))
            if hs != {"op": "attach_client"}:
                return

            fid_info: dict[int, dict] = {}
            generations: dict[str, dict] = {}

            while True:
                raw_line = rfile.readline()
                if not raw_line:
                    break
                line = raw_line.decode("utf-8").strip()
                if not line:
                    continue
                frame = json.loads(line)
                tag = frame["tag"]
                req = frame["request"]
                op = req.get("op")

                def reply_ok(resp: dict) -> None:
                    conn.sendall((json.dumps({"tag": tag, "status": "ok", "response": resp}) + "\n").encode("utf-8"))

                def reply_err(code: str) -> None:
                    conn.sendall((json.dumps({"tag": tag, "status": "err", "code": code}) + "\n").encode("utf-8"))

                if op == "walk":
                    names = req["names"]
                    kind = names[-1]
                    account = names[3]
                    if len(names) == 5 and kind in ("info", "cooldown"):
                        fid_info[req["newfid"]] = {"kind": kind, "account": account, "doc_sent": False}
                        reply_ok({"qids": []})
                        continue
                    encoded_model = names[5]
                    gen_id = None if kind == "clone" else names[6]
                    if kind == "clone" and self.on_clone is not None:
                        err_code = self.on_clone(account=account, encoded_model=encoded_model)
                        if err_code:
                            reply_err(err_code)
                            continue
                    fid_info[req["newfid"]] = {
                        "kind": kind,
                        "account": account,
                        "encoded_model": encoded_model,
                        "gen_id": gen_id,
                        "events_sent": False,
                    }
                    reply_ok({"qids": []})
                elif op == "open":
                    reply_ok({"iounit": 65536})
                elif op == "write":
                    info = fid_info[req["fid"]]
                    generations[info["gen_id"]]["doc_chunks"].append(bytes(req["data"]))
                    reply_ok({"count": len(req["data"])})
                elif op == "clunk":
                    info = fid_info.pop(req["fid"], None)
                    if info and info["kind"] == "data":
                        gen = generations[info["gen_id"]]
                        doc = json.loads(b"".join(gen["doc_chunks"]).decode("utf-8"))
                        result = self.on_generation(
                            account=info["account"],
                            encoded_model=info["encoded_model"],
                            doc=doc,
                        )
                        if isinstance(result, dict) and result.get("ap_err"):
                            reply_err(result["ap_err"])
                            continue
                        gen["events"] = result
                    reply_ok({})
                elif op == "read":
                    info = fid_info[req["fid"]]
                    if info["kind"] in ("info", "cooldown"):
                        if not info["doc_sent"]:
                            info["doc_sent"] = True
                            st = (
                                self.get_account_state(info["account"])
                                if self.get_account_state is not None
                                else {"enabled": True, "cooldown": {"active": False}}
                            )
                            doc = (
                                {"version": 1, "account": info["account"], "enabled": st.get("enabled", True)}
                                if info["kind"] == "info"
                                else {"version": 1, "account": info["account"], "cooldown": st.get("cooldown", {"active": False})}
                            )
                            reply_ok({"data": list((json.dumps(doc) + "\n").encode("utf-8"))})
                        else:
                            reply_ok({"data": []})
                    elif info["kind"] == "clone":
                        with self._lock:
                            self._gen_seq += 1
                            gen_id = f"gen-{self._gen_seq}"
                        generations[gen_id] = {"doc_chunks": [], "events": []}
                        reply_ok({"data": list(f"{gen_id}\n".encode("utf-8"))})
                    elif info["kind"] == "events":
                        gen = generations[info["gen_id"]]
                        if not info["events_sent"]:
                            info["events_sent"] = True
                            payload = "\n".join(json.dumps(ev) for ev in gen["events"]) + "\n"
                            reply_ok({"data": list(payload.encode("utf-8"))})
                        else:
                            reply_ok({"data": []})
                    else:
                        reply_err("NotFound")
                else:
                    reply_err("Unsupported")


class BlindReviewEngineATests(unittest.TestCase):
    def setUp(self) -> None:
        patcher = mock.patch.dict(os.environ, _clean_env(), clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_policy_and_auto_selection_enforce_heterogeneous_flagship(self) -> None:
        self.assertEqual(br.resolve_model_family("gpt-6.3-astra"), "openai")
        self.assertEqual(br.resolve_model_family("gemini-4-neon"), "gemini")
        self.assertEqual(br.resolve_model_family("deepseek/deepseek-v4.1-flash"), "deepseek")
        self.assertEqual(br.resolve_model_family("anthropic/claude-opus-4-6"), "anthropic")
        self.assertIsNone(br.resolve_model_family("openai/gemini-4-neon"))

        # Same-family rejected.
        for builder, reviewer in (
            ("gpt-6.2-sol", "gpt-6.3-astra"),
            ("gemini-3.8-flash", "gemini-4-neon"),
            ("claude-haiku-4-5", "claude-opus-4-6"),
        ):
            res = br.validate_reviewer_policy(builder, reviewer)
            self.assertFalse(res["ok"])
            self.assertTrue(any("same-family review forbidden" in e for e in res["errors"]))

        # Non-flagship / builder-only rejected (no downgrade).
        for builder, reviewer in (
            ("gemini-4-neon", "gpt-6.2-sol"),
            ("gpt-6.3-astra", "gemini-3.8-flash"),
            ("gpt-6.3-astra", "deepseek/deepseek-v4-pro"),
            ("gpt-6.3-astra", "deepseek/deepseek-v4.1-flash"),
        ):
            res = br.validate_reviewer_policy(builder, reviewer)
            self.assertFalse(res["ok"])
            self.assertFalse(res["reviewer_flagship"])

        # Lightweight builder -> heterogeneous flagship accepted.
        ok = br.validate_reviewer_policy("deepseek/deepseek-v4.1-flash", "gpt-6.3-astra")
        self.assertTrue(ok["ok"])
        self.assertEqual(ok["builder_family"], "deepseek")
        self.assertEqual(ok["reviewer_family"], "openai")
        self.assertTrue(ok["reviewer_flagship"])

        # Auto-selection defaults.
        self.assertEqual(br.select_flagship_reviewer("deepseek/deepseek-v4.1-flash")["id"], "gpt-6.3-astra")
        self.assertEqual(br.select_flagship_reviewer("gemini-4-neon")["id"], "gpt-6.3-astra")
        self.assertEqual(br.select_flagship_reviewer("gpt-6.3-astra")["id"], "gemini-4-neon")
        self.assertEqual(br.select_flagship_reviewer("gpt-6.2-sol")["id"], "gemini-4-neon")

    def test_engine_a_helpers_calibrate_defaults_and_classify_quota_errors(self) -> None:
        self.assertEqual(br.VALID_ISOLATION_BACKENDS, frozenset({"llmfs-tool-free"}))
        self.assertEqual(br.resolve_default_account_for_family("openai"), "chatgpt-main")
        self.assertEqual(br.resolve_default_account_for_family("gemini"), "vertex-main")
        self.assertIsNone(br.resolve_default_account_for_family("anthropic"))

        self.assertEqual(br.resolve_llmfs_reasoning_effort("gpt-6.3-astra"), "high")
        self.assertEqual(br.resolve_llmfs_reasoning_effort("gpt-6.3-astra@low"), "low")
        self.assertEqual(br.resolve_llmfs_reasoning_effort("gemini-4-neon"), "medium")
        self.assertEqual(br.resolve_llmfs_reasoning_effort("gemini-4-neon@high"), "high")
        self.assertEqual(br.resolve_llmfs_reasoning_effort("vertex/gemini-4-neon"), "medium")
        self.assertEqual(br.resolve_llmfs_reasoning_effort("gemini-4-neon@high", "low"), "low")
        self.assertIsNone(br.resolve_llmfs_reasoning_effort("claude-opus-4-6"))
        with self.assertRaisesRegex(ValueError, "invalid --reasoning-effort"):
            br.resolve_llmfs_reasoning_effort("gemini-4-neon", "ultra")
        with self.assertRaisesRegex(ValueError, "invalid model reasoning effort suffix"):
            br.resolve_llmfs_reasoning_effort("gemini-4-neon@ultra")

        self.assertEqual(br.resolve_llmfs_model_id("vertex/gemini-4-neon"), "gemini-4-neon")
        self.assertEqual(br.resolve_llmfs_model_id("google-vertex/gemini-4-neon@medium"), "gemini-4-neon")
        self.assertEqual(br.resolve_llmfs_model_id("anthropic/claude-opus-4-6"), "anthropic/claude-opus-4-6")

        # ALAN_EVAL_AP_SOCKET must never hijack blind-review socket resolution.
        sock = br.resolve_blind_review_ap_socket_path(
            env={"ALAN_EVAL_AP_SOCKET": "/tmp/eval-only.sock", "XDG_RUNTIME_DIR": "/tmp/xdg-rt"},
            platform_name="linux",
            uid=501,
        )
        self.assertEqual(sock, os.path.join("/tmp/xdg-rt", "alan", "run", "namespace.ap.sock"))

        # Strict explicit quota/rate-limit classification (ambiguous refusals require account state confirmation).
        self.assertTrue(br.is_quota_or_rate_limit_error(br.LlmFsReviewError("429", http_status=429)))
        self.assertTrue(br.is_quota_or_rate_limit_error(RuntimeError("blind review llmfs generation failed: stream_error:rate_limit")))
        self.assertTrue(br.is_quota_or_rate_limit_error(RuntimeError("blind review llmfs generation failed: stream_error:usage_limit")))
        self.assertTrue(br.is_quota_or_rate_limit_error(RuntimeError("blind review llmfs generation failed: stream_error:credit_exhausted")))
        self.assertTrue(br.is_quota_or_rate_limit_error(RuntimeError("HTTP 429 Too Many Requests")))

        self.assertFalse(br.is_quota_or_rate_limit_error(br.LlmFsReviewError("llmfs generation rejected", llmfs_refusal=True)))
        self.assertFalse(br.is_quota_or_rate_limit_error(RuntimeError("llmfs generation rejected")))
        self.assertFalse(br.is_quota_or_rate_limit_error(llmfs_bridge.ApRpcError("no_access")))
        self.assertFalse(br.is_quota_or_rate_limit_error(llmfs_bridge.ApRpcError("NoAccess")))
        self.assertFalse(br.is_quota_or_rate_limit_error(RuntimeError("blind review llmfs generation failed: stream_error:authentication")))
        self.assertFalse(br.is_quota_or_rate_limit_error(RuntimeError("blind review llmfs generation failed: stream_error:bad_request")))
        self.assertFalse(br.is_quota_or_rate_limit_error(llmfs_bridge.ApRpcError("NotFound")))
        self.assertFalse(br.is_quota_or_rate_limit_error(TimeoutError("llmfs generation timed out")))
        self.assertFalse(br.is_quota_or_rate_limit_error(RuntimeError("finish_reason=length")))

        doc = br.build_llmfs_review_doc(prompt="diff --git a/x b/x\n+1", reviewer_model="gpt-6.3-astra")
        self.assertEqual(doc["version"], 2)
        self.assertNotIn("tools", doc)
        self.assertEqual(doc["reasoning"], {"effort": "high"})
        self.assertIn("zero tools", doc["system"].lower())

    def test_invoke_llmfs_review_enforces_stop_and_tool_free_guards(self) -> None:
        ok = br.invoke_llmfs_review(
            account="vertex-main",
            reviewer_model="gemini-4-neon",
            prompt="Review diff",
            socket_path="/tmp/mock.sock",
            invoke_impl=lambda **_kw: [
                {"text": '{"decision":"approve","summary":"ok","findings":[]}', "finish_reason": "STOP"},
                {"done": True, "usage": {"prompt_tokens": 50, "completion_tokens": 10}},
            ],
        )
        self.assertEqual(ok["backend"], "llmfs-tool-free")
        self.assertEqual(ok["finish_reason"], "stop")

        for label, events, pattern in (
            ("missing done", [{"text": '{"decision":"approve","findings":[]}'}], "without terminal done record"),
            ("MAX_TOKENS", [{"text": '{"decision":"approve","findings":[]}', "finish_reason": "MAX_TOKENS"}, {"done": True}], "finish_reason=length"),
            ("PROHIBITED_CONTENT", [{"text": '{"decision":"approve","findings":[]}', "finish_reason": "PROHIBITED_CONTENT"}, {"done": True}], "finish_reason=PROHIBITED_CONTENT"),
            ("tool_calls", [{"tool_call": {"index": 0, "id": "t1", "name": "bash", "arguments": "{}"}}, {"done": True}], "unexpected tool_calls"),
        ):
            with self.assertRaisesRegex(RuntimeError, pattern, msg=label):
                br.invoke_llmfs_review(
                    account="vertex-main",
                    reviewer_model="gemini-4-neon",
                    prompt="Review diff",
                    socket_path="/tmp/mock.sock",
                    invoke_impl=lambda _ev=events, **_kw: _ev,
                )

        with self.assertRaisesRegex(ValueError, "Invalid aP walk component"):
            br.invoke_llmfs_review(
                account="../evil",
                reviewer_model="gemini-4-neon",
                prompt="Review diff",
                socket_path="/tmp/mock.sock",
                invoke_impl=lambda **_kw: [],
            )

    def test_prompt_u8_context_dry_run_defaults_and_retired_engine_b_flags(self) -> None:
        with self.assertRaisesRegex(ValueError, "builder chat history is strictly excluded"):
            br.build_blind_review_prompt(diff="+a", goal="test", chat_history=[{"role": "user", "content": "leak"}])

        with tempfile.TemporaryDirectory(prefix="cadio-br-dry-") as tmp:
            repo, base_sha, head_sha = _create_temp_repo(Path(tmp))

            # 1. DeepSeek builder -> default chatgpt-main/gpt-6.3-astra@high + eligible vertex-main fallback + -U8 context.
            ds = br.run_blind_review(
                repo=str(repo),
                base="main",
                head="feat/volume-guard",
                builder_model="deepseek/deepseek-v4.1-flash",
                journeys="C1,C3",
                dry_run=True,
                env=_clean_env(),
            )
            self.assertTrue(ds["dry_run"])
            self.assertEqual(ds["base_sha"], base_sha)
            self.assertEqual(ds["head_sha"], head_sha)
            self.assertEqual(ds["llmfs"]["account"], "chatgpt-main")
            self.assertEqual(ds["llmfs"]["model"], "gpt-6.3-astra")
            self.assertEqual(ds["llmfs"]["reasoning_effort"], "high")
            self.assertEqual(
                ds["llmfs"]["fallback"],
                {"account": "vertex-main", "model": "gemini-4-neon", "reasoning_effort": "medium", "eligible": True},
            )
            self.assertIn("CTX_2", ds["prompt_preview"])
            self.assertIn("AFTER_8", ds["prompt_preview"])

            # 2. OpenAI builder -> vertex-main/gemini-4-neon@medium + fallback None.
            oa = br.run_blind_review(
                repo=str(repo),
                base="main",
                head="feat/volume-guard",
                builder_model="gpt-6.3-astra",
                dry_run=True,
                env=_clean_env(),
            )
            self.assertEqual(oa["llmfs"]["account"], "vertex-main")
            self.assertEqual(oa["llmfs"]["model"], "gemini-4-neon")
            self.assertEqual(oa["llmfs"]["reasoning_effort"], "medium")
            self.assertIsNone(oa["llmfs"]["fallback"])

            # 3. Gemini builder -> primary chatgpt-main, default vertex-main fallback marked ineligible (no self-review).
            gm = br.run_blind_review(
                repo=str(repo),
                base="main",
                head="feat/volume-guard",
                builder_model="gemini-3.8-flash",
                dry_run=True,
                env=_clean_env(),
            )
            self.assertEqual(gm["llmfs"]["account"], "chatgpt-main")
            self.assertFalse(gm["llmfs"]["fallback"]["eligible"])
            self.assertIn("same-family review forbidden", gm["llmfs"]["fallback"]["reason"])

            # 4. --fallback-account "" disables fallback cleanly.
            disabled = _run_cli([
                "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                "--builder-model", "deepseek/deepseek-v4.1-flash", "--fallback-account", "", "--dry-run",
            ])
            self.assertEqual(disabled.returncode, 0, disabled.stdout + disabled.stderr)
            self.assertIsNone(json.loads(disabled.stdout)["llmfs"]["fallback"])

            # 5. Retired Engine B CLI flags rejected fail-closed.
            for retired in (["--runner", "codex exec"], ["--grant-ro", "/tmp"], ["--pass-env", "FOO"], ["--allow-network"]):
                res = _run_cli([
                    "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                    "--builder-model", "deepseek/deepseek-v4.1-flash", *retired, "--dry-run",
                ])
                self.assertNotEqual(res.returncode, 0, f"retired flag {retired[0]} must be rejected")

    def test_end_to_end_unix_ap_socket_rounds_and_openrouter_prefix(self) -> None:
        with tempfile.TemporaryDirectory(prefix="cadio-br-e2e-") as tmp, tempfile.TemporaryDirectory(prefix="ap-") as sdir:
            tmp_path = Path(tmp)
            repo, base_sha, head_sha = _create_temp_repo(tmp_path)
            sock_path = os.path.join(sdir, "s.sock")

            seen: list[dict] = []
            mode = {"value": "approve-r1"}

            def on_gen(*, account: str, encoded_model: str, doc: dict):
                seen.append({"account": account, "encoded_model": encoded_model, "doc": doc})
                m = mode["value"]
                if m == "approve-r1":
                    return [
                        {"text": '```json\n{"decision":"approve","summary":"clean","findings":[]}\n```', "finish_reason": "STOP"},
                        {"done": True, "usage": {"prompt_tokens": 120, "completion_tokens": 20}},
                    ]
                if m == "r1-reject-r2-approve":
                    if len(seen) == 1:
                        return [
                            {
                                "text": json.dumps({
                                    "decision": "reject",
                                    "summary": "NaN input",
                                    "findings": [{"id": "F1", "severity": "blocker", "blocking": True, "description": "nan guard missing"}],
                                }),
                                "finish_reason": "STOP",
                            },
                            {"done": True},
                        ]
                    assert "nan guard missing" in doc["messages"][0]["content"]
                    return [
                        {
                            "text": json.dumps({
                                "decision": "approve",
                                "summary": "Fixed",
                                "findings": [{"id": "F1", "severity": "blocker", "blocking": True, "resolved": True, "description": "nan guard missing"}],
                            }),
                            "finish_reason": "STOP",
                        },
                        {"done": True},
                    ]
                if m == "always-reject":
                    assert len(seen) <= 2, "round 3 must never run"
                    return [
                        {
                            "text": json.dumps({
                                "decision": "reject",
                                "summary": f"broken R{len(seen)}",
                                "findings": [{"id": f"F{len(seen)}", "severity": "blocker", "blocking": True, "description": "still broken"}],
                            }),
                            "finish_reason": "STOP",
                        },
                        {"done": True},
                    ]
                return [
                    {
                        "text": json.dumps({
                            "decision": "approve",
                            "summary": "contradictory",
                            "findings": [{"id": "F1", "severity": "blocker", "blocking": True, "description": "still panics"}],
                        }),
                        "finish_reason": "STOP",
                    },
                    {"done": True},
                ]

            with _MockApLlmFsServer(sock_path, on_generation=on_gen):
                # 1. CLI round-1 approve with zero-config default chatgpt-main/gpt-6.3-astra@high.
                r1_path = tmp_path / "r1.json"
                r1 = _run_cli([
                    "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                    "--builder-model", "deepseek/deepseek-v4.1-flash",
                    "--ap-socket", sock_path, "--receipt-out", str(r1_path),
                ])
                self.assertEqual(r1.returncode, 0, r1.stdout + r1.stderr)
                receipt1 = json.loads(r1_path.read_text(encoding="utf-8"))
                self.assertEqual(receipt1["base_sha"], base_sha)
                self.assertEqual(receipt1["head_sha"], head_sha)
                self.assertEqual(receipt1["reviewer_model"], "gpt-6.3-astra")
                self.assertEqual(receipt1["isolation"], {"mode": "ro", "backend": "llmfs-tool-free"})
                self.assertNotIn("fallback", receipt1)
                self.assertEqual(seen[0]["account"], "chatgpt-main")
                self.assertEqual(seen[0]["doc"]["reasoning"], {"effort": "high"})
                self.assertNotIn("tools", seen[0]["doc"])
                verify1 = _run_cli(["verify-receipt", "--receipt", str(r1_path), "--head-sha", head_sha])
                self.assertEqual(verify1.returncode, 0, verify1.stdout + verify1.stderr)

                # 2. Reject R1 -> Approve R2 for OpenAI builder (vertex-main/gemini-4-neon@medium).
                seen.clear()
                mode["value"] = "r1-reject-r2-approve"
                r2 = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="gpt-6.3-astra", ap_socket=sock_path, max_rounds=2, env=_clean_env(),
                )
                self.assertTrue(r2["ok"])
                self.assertEqual(r2["receipt"]["rounds"], 2)
                self.assertEqual(r2["receipt"]["reviewer_model"], "gemini-4-neon")
                self.assertEqual(seen[0]["account"], "vertex-main")
                self.assertEqual(seen[0]["doc"]["reasoning"], {"effort": "medium"})
                self.assertTrue(br.verify_blind_review_receipt(r2["receipt"], head_sha)["ok"])

                # 3. Round 2 cap fails closed without calling round 3.
                seen.clear()
                mode["value"] = "always-reject"
                cap = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="gpt-6.3-astra", ap_socket=sock_path, max_rounds=2, env=_clean_env(),
                )
                self.assertFalse(cap["ok"])
                self.assertEqual(len(seen), 2)
                self.assertEqual(cap["receipt"]["decision"], "reject")
                self.assertFalse(br.verify_blind_review_receipt(cap["receipt"], head_sha)["ok"])

                # 4. Contradictory approve + unresolved blocker forced to reject.
                seen.clear()
                mode["value"] = "approve-with-blocker"
                contra = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="gpt-6.3-astra", ap_socket=sock_path, max_rounds=1, env=_clean_env(),
                )
                self.assertFalse(contra["ok"])
                self.assertEqual(contra["receipt"]["decision"], "reject")

                # 5b. Reviewer model @effort suffix is preserved over defaults and stripped on the wire.
                seen.clear()
                mode["value"] = "approve-r1"
                suf_res = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="gpt-6.3-astra", reviewer_model="gemini-4-neon@high",
                    account="vertex-main", ap_socket=sock_path, env=_clean_env(),
                )
                self.assertTrue(suf_res["ok"])
                self.assertEqual(seen[0]["encoded_model"], "gemini-4-neon")
                self.assertEqual(seen[0]["doc"]["reasoning"], {"effort": "high"})

                # 5. OpenRouter prefixed model preserves anthropic%2Fclaude-opus-4-6 on wire & canonical ID in receipt.
                seen.clear()
                mode["value"] = "approve-r1"
                or_res = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="gpt-6.3-astra", reviewer_model="anthropic/claude-opus-4-6",
                    account="openrouter-main", ap_socket=sock_path, env=_clean_env(),
                )
                self.assertTrue(or_res["ok"])
                self.assertEqual(seen[0]["account"], "openrouter-main")
                self.assertEqual(seen[0]["encoded_model"], "anthropic%2Fclaude-opus-4-6")
                self.assertEqual(or_res["receipt"]["reviewer_model"], "claude-opus-4-6")
                self.assertEqual(or_res["receipt"]["reviewer_family"], "anthropic")
                self.assertTrue(br.verify_blind_review_receipt(or_res["receipt"], head_sha)["ok"])

    def test_quota_fallback_and_strict_fail_closed_guardrails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="cadio-br-fb-") as tmp, tempfile.TemporaryDirectory(prefix="ap-") as sdir:
            tmp_path = Path(tmp)
            repo, _, head_sha = _create_temp_repo(tmp_path)
            sock_path = os.path.join(sdir, "s.sock")

            seen: list[dict] = []
            state: dict = {
                "behavior": "rate_limit",
                "clone_err": None,
                "forbid_fallback": False,
                "chatgpt_account": {"enabled": True, "cooldown": {"active": False}},
            }

            def get_acct_state(account: str):
                if account == "chatgpt-main":
                    return state["chatgpt_account"]
                return {"enabled": True, "cooldown": {"active": False}}

            def on_clone(*, account: str, encoded_model: str):
                if account == "chatgpt-main" and state["clone_err"]:
                    seen.append({"phase": "clone", "account": account, "encoded_model": encoded_model})
                    return state["clone_err"]
                return None

            def on_gen(*, account: str, encoded_model: str, doc: dict):
                seen.append({"phase": "gen", "account": account, "encoded_model": encoded_model, "doc": doc})
                if account != "chatgpt-main" and state["forbid_fallback"]:
                    raise AssertionError(f"fallback {account} must NEVER be called")
                if account == "chatgpt-main":
                    b = state["behavior"]
                    if b == "rate_limit":
                        return [{"error": "stream_error:rate_limit"}]
                    if b == "usage_limit":
                        return [{"error": "stream_error:usage_limit"}]
                    if b == "credit_exhausted":
                        return [{"error": "stream_error:credit_exhausted"}]
                    if b == "rejected":
                        return [{"rejected": True}]
                    if b == "r1-reject-r2-429":
                        if sum(1 for s in seen if s["account"] == "chatgpt-main") == 1:
                            return [
                                {
                                    "text": json.dumps({
                                        "decision": "reject",
                                        "summary": "Need guard",
                                        "findings": [{"id": "F1", "severity": "blocker", "blocking": True, "description": "guard missing"}],
                                    }),
                                    "finish_reason": "STOP",
                                },
                                {"done": True},
                            ]
                        return [{"error": "stream_error:rate_limit"}]
                    if b == "reject-verdict":
                        return [
                            {
                                "text": json.dumps({
                                    "decision": "reject",
                                    "summary": "Real bug",
                                    "findings": [{"id": "F1", "severity": "blocker", "blocking": True, "description": "real bug"}],
                                }),
                                "finish_reason": "STOP",
                            },
                            {"done": True},
                        ]
                    if b == "bad-json":
                        return [{"text": "not json even mentioning 429 rate limit", "finish_reason": "STOP"}, {"done": True}]
                    if b == "max-tokens":
                        return [{"text": '{"decision":"approve","findings":[]}', "finish_reason": "MAX_TOKENS"}, {"done": True}]
                    if b == "auth-error":
                        return [{"error": "stream_error:authentication"}]
                return [
                    {"text": json.dumps({"decision": "approve", "summary": f"ok via {account}", "findings": []}), "finish_reason": "STOP"},
                    {"done": True},
                ]

            with _MockApLlmFsServer(sock_path, on_generation=on_gen, on_clone=on_clone, get_account_state=get_acct_state):
                # 1. Explicit stream quota errors and confirmed active quota cooldowns fall back chatgpt-main -> vertex-main.
                for label, beh, c_err, acct_state in (
                    ("stream_error:rate_limit", "rate_limit", None, {"enabled": True, "cooldown": {"active": False}}),
                    ("stream_error:usage_limit", "usage_limit", None, {"enabled": True, "cooldown": {"active": False}}),
                    ("stream_error:credit_exhausted", "credit_exhausted", None, {"enabled": True, "cooldown": {"active": False}}),
                    ("ev.rejected + quota_window_exhausted cooldown", "rejected", None, {"enabled": True, "cooldown": {"active": True, "kind": "quota_window_exhausted", "reason": "stream_error:usage_limit"}}),
                    ("aP no_access + rate_limited cooldown", "rate_limit", "no_access", {"enabled": True, "cooldown": {"active": True, "kind": "rate_limited", "reason": "stream_error:rate_limit"}}),
                    ("aP no_access + credit_exhausted cooldown", "rate_limit", "no_access", {"enabled": True, "cooldown": {"active": True, "kind": "credit_exhausted", "reason": "stream_error:credit_exhausted"}}),
                ):
                    seen.clear()
                    state.update({"behavior": beh, "clone_err": c_err, "forbid_fallback": False, "chatgpt_account": acct_state})
                    res = br.run_blind_review(
                        repo=str(repo), base="main", head="feat/volume-guard",
                        builder_model="deepseek/deepseek-v4.1-flash", ap_socket=sock_path, env=_clean_env(),
                    )
                    self.assertTrue(res["ok"], label)
                    rcpt = res["receipt"]
                    self.assertEqual(rcpt["reviewer_model"], "gemini-4-neon", label)
                    self.assertEqual(rcpt["reviewer_family"], "gemini", label)
                    self.assertEqual(rcpt["isolation"], {"mode": "ro", "backend": "llmfs-tool-free"}, label)
                    self.assertTrue(rcpt["fallback"]["used"], label)
                    self.assertEqual(rcpt["fallback"]["from_account"], "chatgpt-main", label)
                    self.assertEqual(rcpt["fallback"]["to_account"], "vertex-main", label)
                    self.assertTrue(br.verify_blind_review_receipt(rcpt, head_sha)["ok"], label)
                    self.assertEqual(len(seen), 2, label)
                    self.assertEqual(seen[1]["account"], "vertex-main", label)
                    self.assertEqual(seen[1]["doc"]["reasoning"], {"effort": "medium"}, label)

                # 2. Round 2 quota hit after round 1 reject falls back with prior blocker context.
                seen.clear()
                state.update({"behavior": "r1-reject-r2-429", "clone_err": None, "forbid_fallback": False})
                r2_fb = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="deepseek/deepseek-v4.1-flash", ap_socket=sock_path, max_rounds=2, env=_clean_env(),
                )
                self.assertTrue(r2_fb["ok"])
                self.assertEqual(r2_fb["receipt"]["rounds"], 2)
                self.assertEqual(r2_fb["receipt"]["reviewer_model"], "gemini-4-neon")
                self.assertIn("guard missing", seen[-1]["doc"]["messages"][0]["content"])

                # 3. NEVER fall back on reject verdict, malformed JSON, MAX_TOKENS, auth error, NotFound,
                # validation/schema `rejected`, disabled/revoked account, or non-quota (`auth_failed`/`upstream_unavailable`) cooldown.
                for label, beh, c_err, acct_state, expected_rc in (
                    ("reject verdict", "reject-verdict", None, {"enabled": True, "cooldown": {"active": False}}, 1),
                    ("bad JSON", "bad-json", None, {"enabled": True, "cooldown": {"active": False}}, 2),
                    ("MAX_TOKENS", "max-tokens", None, {"enabled": True, "cooldown": {"active": False}}, 2),
                    ("authentication error", "auth-error", None, {"enabled": True, "cooldown": {"active": False}}, 2),
                    ("aP NotFound", "rate_limit", "NotFound", {"enabled": True, "cooldown": {"active": False}}, 2),
                    ("validation rejected without cooldown", "rejected", None, {"enabled": True, "cooldown": {"active": False}}, 2),
                    ("disabled account no_access (even with cooldown)", "rate_limit", "no_access", {"enabled": False, "cooldown": {"active": True, "kind": "rate_limited"}}, 2),
                    ("disabled account rejected", "rejected", None, {"enabled": False, "cooldown": {"active": False}}, 2),
                    ("auth_failed cooldown no_access", "rate_limit", "no_access", {"enabled": True, "cooldown": {"active": True, "kind": "auth_failed", "reason": "stream_error:authentication"}}, 2),
                    ("upstream_unavailable cooldown no_access", "rate_limit", "no_access", {"enabled": True, "cooldown": {"active": True, "kind": "upstream_unavailable", "reason": "stream_error:unavailable"}}, 2),
                ):
                    seen.clear()
                    state.update({"behavior": beh, "clone_err": c_err, "forbid_fallback": True, "chatgpt_account": acct_state})
                    cli = _run_cli([
                        "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                        "--builder-model", "deepseek/deepseek-v4.1-flash", "--max-rounds", "1", "--ap-socket", sock_path,
                    ])
                    self.assertEqual(cli.returncode, expected_rc, f"{label}: {cli.stdout + cli.stderr}")
                    self.assertEqual(len(seen), 1, f"{label}: must NEVER call fallback")
                state["chatgpt_account"] = {"enabled": True, "cooldown": {"active": False}}

                # 4. Strict NO-SELF-REVIEW: Gemini builder + chatgpt-main quota hit refuses vertex-main (0 calls).
                seen.clear()
                state.update({"behavior": "rate_limit", "clone_err": None, "forbid_fallback": True})
                self_rev = _run_cli([
                    "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                    "--builder-model", "gemini-3.8-flash", "--ap-socket", sock_path,
                ])
                self.assertNotEqual(self_rev.returncode, 0)
                self.assertIn("same-family review forbidden", self_rev.stderr)
                self.assertEqual(len(seen), 1)
                self.assertEqual(seen[0]["account"], "chatgpt-main")

                # 5. Disable fallback via --fallback-account "" or env.
                seen.clear()
                dis_cli = _run_cli([
                    "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                    "--builder-model", "deepseek/deepseek-v4.1-flash", "--fallback-account", "", "--ap-socket", sock_path,
                ])
                self.assertNotEqual(dis_cli.returncode, 0)
                self.assertEqual(len(seen), 1)

                seen.clear()
                dis_env = _run_cli(
                    [
                        "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                        "--builder-model", "deepseek/deepseek-v4.1-flash", "--ap-socket", sock_path,
                    ],
                    env=_clean_env({"CADIO_BLIND_REVIEW_FALLBACK_ACCOUNT": ""}),
                )
                self.assertNotEqual(dis_env.returncode, 0)
                self.assertEqual(len(seen), 1)

                # 6. Explicit non-flagship --fallback-model rejected upfront before any aP call.
                seen.clear()
                for bad_model in ("gemini-3.8-flash", "gpt-6.2-sol", "deepseek/deepseek-v4-pro"):
                    res = _run_cli([
                        "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                        "--builder-model", "deepseek/deepseek-v4.1-flash",
                        "--fallback-account", "vertex-main", "--fallback-model", bad_model, "--ap-socket", sock_path,
                    ])
                    self.assertNotEqual(res.returncode, 0)
                    self.assertIn("not in the flagship reviewer allowlist", res.stderr)
                self.assertEqual(len(seen), 0)

                # 6b. Replacement allowlist excluding default fallback (gemini-4-neon) marks automatic fallback
                # ineligible instead of aborting valid primary reviews, and still refuses fallback on quota hit.
                replaced_allowlist = [
                    {"id": "gpt-5.4", "family": "openai"},
                    {"id": "claude-opus-4-6", "family": "anthropic"},
                ]
                dry_replaced = br.run_blind_review(
                    repo=str(repo), base="main", head="feat/volume-guard",
                    builder_model="deepseek/deepseek-v4.1-flash",
                    allowlist=replaced_allowlist,
                    dry_run=True,
                    env=_clean_env(),
                )
                self.assertTrue(dry_replaced["ok"])
                self.assertEqual(dry_replaced["llmfs"]["account"], "chatgpt-main")
                self.assertEqual(dry_replaced["llmfs"]["model"], "gpt-5.4")
                self.assertFalse(dry_replaced["llmfs"]["fallback"]["eligible"])
                self.assertIn("not in the flagship reviewer allowlist", dry_replaced["llmfs"]["fallback"]["reason"])

                seen.clear()
                state.update({"behavior": "rate_limit", "clone_err": None, "forbid_fallback": True})
                with self.assertRaisesRegex(RuntimeError, "refused fail-closed.*not in the flagship reviewer allowlist"):
                    br.run_blind_review(
                        repo=str(repo), base="main", head="feat/volume-guard",
                        builder_model="deepseek/deepseek-v4.1-flash",
                        allowlist=replaced_allowlist,
                        ap_socket=sock_path,
                        env=_clean_env(),
                    )
                self.assertEqual(len(seen), 1)
                self.assertEqual(seen[0]["account"], "chatgpt-main")

                # 7. Custom heterogeneous fallback for Gemini builder (openrouter-main/anthropic/claude-opus-4-6).
                seen.clear()
                state.update({"behavior": "rate_limit", "clone_err": None, "forbid_fallback": False})
                custom = _run_cli([
                    "review", "--repo", str(repo), "--base", "main", "--head", "feat/volume-guard",
                    "--builder-model", "gemini-3.8-flash",
                    "--fallback-account", "openrouter-main", "--fallback-model", "anthropic/claude-opus-4-6",
                    "--ap-socket", sock_path,
                ])
                self.assertEqual(custom.returncode, 0, custom.stdout + custom.stderr)
                c_rcpt = json.loads(custom.stdout)
                self.assertEqual(c_rcpt["reviewer_model"], "claude-opus-4-6")
                self.assertEqual(c_rcpt["reviewer_family"], "anthropic")
                self.assertEqual(seen[1]["encoded_model"], "anthropic%2Fclaude-opus-4-6")
                self.assertTrue(br.verify_blind_review_receipt(c_rcpt, head_sha)["ok"])

    def test_verify_receipt_requires_llmfs_tool_free_and_rejects_retired_backends(self) -> None:
        head_sha = "a" * 40
        valid = {
            "schema_version": 1,
            "head_sha": head_sha,
            "base_sha": "c" * 40,
            "builder_model": "deepseek/deepseek-v4.1-flash",
            "builder_family": "deepseek",
            "reviewer_model": "gpt-6.3-astra",
            "reviewer_family": "openai",
            "reviewer_flagship": True,
            "isolation": {"mode": "ro", "backend": "llmfs-tool-free"},
            "rounds": 1,
            "max_rounds": 2,
            "decision": "approve",
            "findings": [],
            "created_at": "2026-12-31T00:00:00Z",
        }
        self.assertTrue(br.verify_blind_review_receipt(valid, head_sha)["ok"])
        self.assertFalse(br.verify_blind_review_receipt(valid, "b" * 40)["ok"])
        self.assertFalse(br.verify_blind_review_receipt({**valid, "isolation": {"mode": "rw", "backend": "llmfs-tool-free"}}, head_sha)["ok"])
        without_iso = dict(valid)
        without_iso.pop("isolation")
        self.assertFalse(br.verify_blind_review_receipt(without_iso, head_sha)["ok"])
        for retired in ("seatbelt", "bwrap", "node-permission", "none"):
            self.assertFalse(
                br.verify_blind_review_receipt({**valid, "isolation": {"mode": "ro", "backend": retired}}, head_sha)["ok"],
                f"retired backend {retired} must fail closed",
            )


if __name__ == "__main__":
    unittest.main()

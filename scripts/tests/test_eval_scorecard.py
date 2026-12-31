#!/usr/bin/env python3
"""Offline unit tests for scripts/run_eval_scorecard.py (zero LLM calls, zero network)."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import shlex
import stat
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "scripts" / "run_eval_scorecard.py"

CLEAN_ENV = {
    k: v
    for k, v in os.environ.items()
    if not k.startswith(("GIT_", "CADIO_EVAL_", "OPENAI_", "ALAN_")) and k != "CANDIDATE_SHA"
}


def load_module():
    spec = importlib.util.spec_from_file_location("cadio_run_eval_scorecard", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


sc = load_module()


def _format_runner_cmd(script_path: Path) -> str:
    argv = [sys.executable, str(script_path)]
    return subprocess.list2cmdline(argv) if os.name == "nt" else shlex.join(argv)


def _write_exec_stub(path_stem: Path, stdout_line: str, exit_code: int = 0) -> Path:
    if os.name == "nt":
        target = path_stem.with_suffix(".cmd")
        lines = ["@echo off"]
        if stdout_line:
            lines.append(f"echo {stdout_line}")
        if exit_code != 0:
            lines.append(f"exit /b {exit_code}")
        target.write_text("\r\n".join(lines) + "\r\n", encoding="utf-8")
        return target
    target = path_stem
    body = "#!/bin/sh\n"
    if stdout_line:
        body += f"echo '{stdout_line}'\n"
    if exit_code != 0:
        body += f"exit {exit_code}\n"
    target.write_text(body, encoding="utf-8")
    target.chmod(0o755)
    return target


def make_stub_binary(root: Path, sha: str, beta_version: str = "0.1.2-beta.20261230.10") -> tuple[Path, str]:
    bin_path = _write_exec_stub(root / "cadio", f"cadio {beta_version.split('-')[0]} ({sha[:7]})")
    bin_sha = hashlib.sha256(bin_path.read_bytes()).hexdigest()
    (root / "manifest.json").write_text(
        json.dumps(
            {
                "version": beta_version,
                "commit": sha[:7],
                "target_sha": sha,
                "binary_sha256": bin_sha,
            }
        ),
        encoding="utf-8",
    )
    return bin_path, bin_sha


def passing_results() -> list[dict]:
    return [
        {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.05, "tool_steps": 3}
        for t in sc.EVAL_CATALOG
    ]


class EvalScorecardUnitTest(unittest.TestCase):
    def test_catalog_covers_all_six_journeys_and_unique_ids(self):
        self.assertEqual(len(sc.EVAL_CATALOG), 12)
        ids = [t["id"] for t in sc.EVAL_CATALOG]
        self.assertEqual(len(ids), len(set(ids)))
        covered = {t["journey"] for t in sc.EVAL_CATALOG}
        self.assertEqual(covered, set(sc.JOURNEYS))

    def test_next_patch_semver_calculation_and_beta_base_validation(self):
        self.assertEqual(sc.compute_next_patch_semver("0.1.1", "0.1.1"), {"version": "0.1.2", "tag": "v0.1.2"})
        self.assertEqual(sc.compute_next_patch_semver("0.1.2", "0.1.1"), {"version": "0.1.3", "tag": "v0.1.3"})
        self.assertEqual(sc.compute_next_patch_semver("0.1.2", "0.2.0"), {"version": "0.2.0", "tag": "v0.2.0"})
        self.assertEqual(sc.compute_next_patch_semver(None, "0.1.0"), {"version": "0.1.0", "tag": "v0.1.0"})

        ok = subprocess.run(
            [
                sys.executable,
                str(SCRIPT_PATH),
                "next-version",
                "--stable-version",
                "0.1.1",
                "--cargo-version",
                "0.1.1",
                "--beta-version",
                "0.1.2-beta.20261230.308",
            ],
            env=CLEAN_ENV,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(ok.returncode, 0, ok.stderr)
        self.assertEqual(json.loads(ok.stdout), {"version": "0.1.2", "tag": "v0.1.2"})

        mismatch = subprocess.run(
            [
                sys.executable,
                str(SCRIPT_PATH),
                "next-version",
                "--stable-version",
                "0.1.1",
                "--cargo-version",
                "0.1.1",
                "--beta-version",
                "0.1.3-beta.20261230.308",
            ],
            env=CLEAN_ENV,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertNotEqual(mismatch.returncode, 0)
        self.assertIn("does not match computed next stable version", mismatch.stderr)

    def test_verify_binary_exact_sha_requires_affirmative_provenance_and_supports_cadio_bundles(self):
        sha = "a" * 40
        other_sha = "b" * 40
        with tempfile.TemporaryDirectory(prefix="cadio-eval-prov-") as tmp:
            root = Path(tmp)
            bin_path, bin_sha = make_stub_binary(root, sha)

            good = sc.verify_binary_exact_sha(
                binary_path=bin_path,
                candidate_sha=sha,
                beta_version="0.1.2-beta.20261230.10",
                expected_binary_sha256=bin_sha,
            )
            self.assertTrue(good["ok"], good["errors"])
            self.assertEqual(good["binary_sha256"], bin_sha)

            # Wrong candidate SHA fails closed.
            bad_sha = sc.verify_binary_exact_sha(binary_path=bin_path, candidate_sha=other_sha)
            self.assertFalse(bad_sha["ok"])

            # Binary without commit output or manifest fails closed (no affirmative provenance).
            bare_dir = root / "bare"
            bare_dir.mkdir()
            bare_bin = _write_exec_stub(bare_dir / "cadio", "cadio 0.1.2")
            no_prov = sc.verify_binary_exact_sha(binary_path=bare_bin, candidate_sha=sha)
            self.assertFalse(no_prov["ok"])
            self.assertTrue(any("No affirmative provenance" in e for e in no_prov["errors"]))

            # Non-zero `--version` exit fails closed even if expected_binary_sha256 matches.
            crash_bin = _write_exec_stub(bare_dir / "cadio-crash", "boom", exit_code=2)
            crash_sha = hashlib.sha256(crash_bin.read_bytes()).hexdigest()
            crashed = sc.verify_binary_exact_sha(
                binary_path=crash_bin,
                candidate_sha=sha,
                expected_binary_sha256=crash_sha,
            )
            self.assertFalse(crashed["ok"])
            self.assertTrue(any("exited with status 2" in e for e in crashed["errors"]))

            # Native macOS Cadio.app bundle Info.plist proves commit even with skip_version_probe.
            app_macos = root / "Cadio.app" / "Contents" / "MacOS"
            app_macos.mkdir(parents=True)
            app_bin = app_macos / "cadio"
            app_bin.write_text("#!/bin/sh\necho 'cadio 0.1.2'\n", encoding="utf-8")
            app_bin.chmod(0o755)
            (root / "Cadio.app" / "Contents" / "Info.plist").write_bytes(
                plistlib.dumps(
                    {
                        "CFBundleIdentifier": "systems.thinksmart.cadio",
                        "CFBundleShortVersionString": "0.1.2",
                        "CadioBuildCommit": sha[:7],
                    }
                )
            )
            mac_ok = sc.verify_binary_exact_sha(
                binary_path=app_bin,
                candidate_sha=sha,
                beta_version="0.1.2-beta.20261230.10",
                skip_version_probe=True,
            )
            self.assertTrue(mac_ok["ok"], mac_ok["errors"])

    def test_scorecard_hard_redlines_thresholds_baseline_delta_and_receipt_verification(self):
        sha = "c" * 40
        baseline = sc.evaluate_scorecard(
            candidate_sha="1" * 40,
            beta_version="0.1.1-beta.20261229.1",
            task_results=passing_results(),
        )
        self.assertTrue(baseline["passed"])
        self.assertEqual(baseline["summary"]["pass_rate"], 1.0)
        self.assertTrue(sc.verify_eval_receipt(baseline, expected_candidate_sha="1" * 40)["ok"])

        # 11/12 = 0.916667 passes >= 0.90 alone, but delta vs 1.0 baseline is 0.083333 > 0.05 -> FAIL!
        one_fail = passing_results()
        one_fail[0]["status"] = "fail"
        one_fail[0]["failure_reason"] = "blend_mismatch"
        regressed = sc.evaluate_scorecard(
            candidate_sha=sha,
            beta_version="0.1.2-beta.20261230.1",
            task_results=one_fail,
            baseline_receipt=baseline,
            min_pass_rate=0.90,
            max_regression_delta=0.05,
        )
        self.assertFalse(regressed["passed"])
        self.assertTrue(any("regression_exceeded" in r for r in regressed["failure_reasons"]))

        # Any single hard redline (e.g. confinement_breach or step_corruption) has zero tolerance.
        redline_tasks = passing_results()
        redline_tasks[4]["hard_redlines"] = ["confinement_breach"]
        redline_receipt = sc.evaluate_scorecard(
            candidate_sha=sha,
            beta_version="0.1.2-beta.20261230.1",
            task_results=redline_tasks,
            min_pass_rate=0.50,
        )
        self.assertFalse(redline_receipt["passed"])
        self.assertFalse(redline_receipt["hard_redlines_passed"])
        self.assertIn("hard_redlines_failed:confinement_breach", redline_receipt["failure_reasons"])

        # Regression candidates map directly to Layer B C1-C6 commands.
        candidates = sc.extract_regression_candidates(redline_receipt)
        self.assertTrue(candidates["has_candidates"])
        self.assertEqual(candidates["kind"], "cadio-e2e-regression-candidates")
        self.assertEqual(candidates["candidates"][0]["journey"], "C3")
        self.assertEqual(candidates["candidates"][0]["suggested_e2e_command"], "just e2e --journey C3")
        self.assertEqual(candidates["candidates"][0]["severity"], "hard_redline")

        # Tampering with receipt_sha256 or summary fails verify_eval_receipt.
        tampered = json.loads(json.dumps(baseline))
        tampered["summary"]["passed_tasks"] = 11
        verdict = sc.verify_eval_receipt(tampered)
        self.assertFalse(verdict["ok"])
        self.assertTrue(any("SHA-256 mismatch" in e for e in verdict["errors"]))

        # Red cross-OS CI triggers ci_not_green hard redline.
        ci_red = sc.evaluate_scorecard(
            candidate_sha=sha,
            ci_green=False,
            task_results=passing_results(),
        )
        self.assertFalse(ci_red["passed"])
        self.assertIn("hard_redlines_failed:ci_not_green", ci_red["failure_reasons"])

    def test_bounded_retry_never_retries_hard_redlines_and_enforces_budget_cap(self):
        attempts_by_task: dict[str, int] = {}

        def runner(task, ctx):
            attempts_by_task[task["id"]] = attempts_by_task.get(task["id"], 0) + 1
            if task["id"] == "c1-blend-lab-housing":
                # Transient error succeeds on retry #2 (retries=1 <= cap 1).
                if ctx["attempt"] == 1:
                    return {"status": "transient_error", "failure_reason": "http_429", "cost_usd": 0.1}
                return {"status": "pass", "cost_usd": 0.1}
            if task["id"] == "c2-agent-bench-step-local-edit":
                # Hard redline must NEVER be retried.
                return {"status": "transient_error", "hard_redlines": ["step_corruption"], "cost_usd": 0.1}
            if task["id"] == "c3-agent-demo-confinement":
                # Always transient -> stops after 2 attempts (1 retry).
                return {"status": "transient_error", "failure_reason": "http_503", "cost_usd": 0.1}
            return {"status": "pass", "cost_usd": 0.05}

        selected = [sc.EVAL_CATALOG[0], sc.EVAL_CATALOG[2], sc.EVAL_CATALOG[4], sc.EVAL_CATALOG[6]]
        results, budget_exceeded = sc.execute_catalog_with_runner(
            catalog=selected,
            runner=runner,
            binary_path="/tmp/cadio",
            candidate_sha="d" * 40,
            max_budget_usd=5.0,
        )
        self.assertFalse(budget_exceeded)
        self.assertEqual(attempts_by_task["c1-blend-lab-housing"], 2)
        self.assertEqual(results[0]["status"], "pass")
        self.assertEqual(results[0]["retries"], 1)
        self.assertEqual(attempts_by_task["c2-agent-bench-step-local-edit"], 1)
        self.assertEqual(results[1]["status"], "fail")
        self.assertEqual(attempts_by_task["c3-agent-demo-confinement"], 2)
        self.assertIn("transient_error_exhausted_retries", results[2]["failure_reason"])

        # Hard budget cap stops subsequent tasks once reached.
        seen_budget = []

        def pricey_runner(task, ctx):
            seen_budget.append(task["id"])
            return {"status": "pass", "cost_usd": 0.6}

        b_results, b_exceeded = sc.execute_catalog_with_runner(
            catalog=sc.EVAL_CATALOG[:4],
            runner=pricey_runner,
            binary_path="/tmp/cadio",
            candidate_sha="d" * 40,
            max_budget_usd=1.0,
        )
        self.assertTrue(b_exceeded)
        self.assertEqual(len(seen_budget), 2)
        self.assertEqual(b_results[2]["attempts"], 0)
        self.assertIn("budget_exceeded_before_task", b_results[2]["failure_reason"])

    def test_cli_refuses_unopted_paid_spend_and_supports_dry_run_and_external_runner(self):
        sha = "e" * 40
        with tempfile.TemporaryDirectory(prefix="cadio-eval-cli-") as tmp:
            root = Path(tmp)
            bin_path, _ = make_stub_binary(root, sha)

            # 1. Refuses accidental live spend without explicit opt-in.
            no_opt = subprocess.run(
                [sys.executable, str(SCRIPT_PATH), "--candidate-sha", sha, "--binary", str(bin_path)],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(no_opt.returncode, 0)
            self.assertIn("Refusing to run paid LLM evaluation", no_opt.stderr)

            # 2. `--live` alone without `--i-accept-live-api-spend` STILL refuses.
            live_no_flag = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--candidate-sha",
                    sha,
                    "--binary",
                    str(bin_path),
                    "--live",
                ],
                env={**CLEAN_ENV, "OPENAI_API_KEY": "sk-dummy"},
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(live_no_flag.returncode, 0)
            self.assertIn("Refusing to run paid LLM evaluation", live_no_flag.stderr)

            # 3. `--dry-run` succeeds and writes a non-passing receipt (cannot pass verify-receipt).
            dry_receipt = root / "dry-receipt.json"
            dry = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--candidate-sha",
                    sha,
                    "--binary",
                    str(bin_path),
                    "--beta-version",
                    "0.1.2-beta.20261230.10",
                    "--dry-run",
                    "--receipt-out",
                    str(dry_receipt),
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(dry.returncode, 0, dry.stderr)
            dry_data = json.loads(dry.stdout)
            self.assertTrue(dry_data["dry_run"])
            self.assertTrue(dry_data["sha_binding_ok"])
            self.assertEqual(dry_data["catalog_size"], 12)
            dry_verify = sc.verify_eval_receipt(json.loads(dry_receipt.read_text(encoding="utf-8")))
            self.assertFalse(dry_verify["ok"])

            # 4. External runner nonzero exit cannot spoof status="pass".
            spoof = root / "spoof.py"
            spoof.write_text('import json, sys; print(json.dumps({"status": "pass"})); sys.exit(2)\n', encoding="utf-8")
            spoof_out = root / "spoof-receipt.json"
            spoof_run = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--candidate-sha",
                    sha,
                    "--binary",
                    str(bin_path),
                    "--runner",
                    _format_runner_cmd(spoof),
                    "--journeys",
                    "C1",
                    "--receipt-out",
                    str(spoof_out),
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(spoof_run.returncode, 0)
            spoof_rec = json.loads(spoof_out.read_text(encoding="utf-8"))
            self.assertFalse(spoof_rec["passed"])
            self.assertIn("process_crash", spoof_rec["tasks"][0]["hard_redlines"])

            # 5. Passing external runner produces valid receipt accepted by verify-receipt.
            good_runner = root / "pass_runner.py"
            good_runner.write_text(
                'import json; print(json.dumps({"status": "pass", "cost_usd": 0.01, "tool_steps": 2}))\n',
                encoding="utf-8",
            )
            receipt_out = root / "pass-receipt.json"
            reg_out = root / "regressions.json"
            ok_run = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--candidate-sha",
                    sha,
                    "--binary",
                    str(bin_path),
                    "--beta-version",
                    "0.1.2-beta.20261230.10",
                    "--runner",
                    _format_runner_cmd(good_runner),
                    "--receipt-out",
                    str(receipt_out),
                    "--regression-out",
                    str(reg_out),
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(ok_run.returncode, 0, ok_run.stderr)
            self.assertFalse(json.loads(reg_out.read_text(encoding="utf-8"))["has_candidates"])

            verify_ok = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "verify-receipt",
                    "--receipt",
                    str(receipt_out),
                    "--expected-sha",
                    sha,
                    "--expected-beta-version",
                    "0.1.2-beta.20261230.10",
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(verify_ok.returncode, 0, verify_ok.stderr)
            self.assertTrue(json.loads(verify_ok.stdout)["ok"])

    def test_native_runner_fails_closed_on_missing_blend_lab_forwards_api_key_and_propagates_budget_exhausted(self):
        sha = "f" * 40
        with tempfile.TemporaryDirectory(prefix="cadio-native-runner-") as tmp:
            root = Path(tmp)
            bin_path, _ = make_stub_binary(root, sha)

            # 1. Missing blend_lab_bin MUST fail closed (never silently pass via unit tests).
            runner = sc.NativeCadioEvalRunner(
                mode="offline",
                binary_path=bin_path,
                candidate_sha=sha,
                blend_lab_bin=None,
            )
            kres = runner._run_kernel_eval()
            self.assertFalse(kres["ok"])
            self.assertIn("sha_mismatch", kres["hard_redlines"])
            self.assertIn("blend_lab", kres["error"])

            # 2. build_agent_bench_env forwards CADIO_EVAL_API_KEY -> OPENAI_API_KEY when unset,
            #    without overwriting an explicit OPENAI_API_KEY; empty/blank live_model preserves
            #    DEFAULT_LIVE_MODEL ("gpt-5.4") instead of emitting `--model ""`.
            fwd = sc.build_agent_bench_env({"CADIO_EVAL_API_KEY": "sk-eval-only"})
            self.assertEqual(fwd.get("OPENAI_API_KEY"), "sk-eval-only")
            keep = sc.build_agent_bench_env({"OPENAI_API_KEY": "sk-direct", "CADIO_EVAL_API_KEY": "sk-eval-only"})
            self.assertEqual(keep.get("OPENAI_API_KEY"), "sk-direct")

            blank_model_runner = sc.NativeCadioEvalRunner(
                mode="live",
                binary_path=bin_path,
                candidate_sha=sha,
                live_model="   ",
            )
            self.assertEqual(blank_model_runner.live_model, "gpt-5.4")
            seen_live_cmd: list[str] = []

            def capture_model_invoke(cmd, *, cwd, env, timeout_sec):
                seen_live_cmd.extend(cmd)
                return {"returncode": 2, "stdout": "", "stderr": "stop", "timed_out": False, "spawn_error": False, "latency_ms": 1}

            blank_model_runner._run_agent_bench(5.0, invoke=capture_model_invoke, base_env={"OPENAI_API_KEY": "sk-k"})
            self.assertEqual(seen_live_cmd[seen_live_cmd.index("--model") + 1], "gpt-5.4")

            # 3. _run_agent_bench fails closed on unexpected exit code (e.g. 2) even if JSON exists.
            def exit2_invoke(cmd, *, cwd, env, timeout_sec):
                out_idx = cmd.index("--json-out") + 1
                Path(cmd[out_idx]).write_text(json.dumps({"tasks": [], "metadata": {}}), encoding="utf-8")
                return {"returncode": 2, "stdout": "", "stderr": "bad args", "timed_out": False, "spawn_error": False, "latency_ms": 5}

            runner2 = sc.NativeCadioEvalRunner(mode="live", binary_path=bin_path, candidate_sha=sha)
            res2 = runner2._run_agent_bench(5.0, invoke=exit2_invoke, base_env={"CADIO_EVAL_API_KEY": "sk-k"})
            self.assertFalse(res2["ok"])
            self.assertIn("process_crash", res2["hard_redlines"])
            self.assertIn("unexpected code 2", res2["error"])

            # 4. metadata.budget_exhausted propagates to budget_exceeded even if spend <= max_budget_usd.
            def exhausted_invoke(cmd, *, cwd, env, timeout_sec):
                self.assertEqual(env.get("OPENAI_API_KEY"), "sk-forwarded")
                out_idx = cmd.index("--json-out") + 1
                payload = {
                    "metadata": {"estimated_spend_usd": 0.40, "budget_exhausted": True},
                    "tasks": [
                        {
                            "id": "np_01_bored_plate",
                            "group": "new_part",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [{"passed": True, "turns": 2, "tokens": 100}],
                        }
                    ],
                }
                Path(cmd[out_idx]).write_text(json.dumps(payload), encoding="utf-8")
                return {"returncode": 0, "stdout": "", "stderr": "", "timed_out": False, "spawn_error": False, "latency_ms": 10}

            runner3 = sc.NativeCadioEvalRunner(mode="live", binary_path=bin_path, candidate_sha=sha)
            bench3 = runner3._run_agent_bench(5.0, invoke=exhausted_invoke, base_env={"CADIO_EVAL_API_KEY": "sk-forwarded"})
            self.assertTrue(bench3["ok"])
            self.assertTrue(bench3["budget_exhausted"])
            c3_task = next(t for t in sc.EVAL_CATALOG if t["id"] == "c3-agent-bench-new-part")
            results, budget_exceeded = sc.execute_catalog_with_runner(
                catalog=[c3_task],
                runner=lambda t, _ctx: runner3._slice_agent_bench(t, bench3),
                binary_path=bin_path,
                candidate_sha=sha,
                max_budget_usd=5.0,
            )
            self.assertTrue(budget_exceeded)
            self.assertEqual(results[0]["status"], "fail")

            # 5. Blend Lab geometric mismatch (e.g. volume=False) triggers geometry_corruption redline
            #    on BOTH C1 tasks, while expected negative-control refusals still pass.
            mismatch_runner = sc.NativeCadioEvalRunner(mode="offline", binary_path=bin_path, candidate_sha=sha)
            mismatch_runner._kernel_cache = {
                "ok": True,
                "latency_ms": 12,
                "report": {
                    "results": [
                        {
                            "case": "nom_box",
                            "strategy": "joint_overlap",
                            "negative": False,
                            "outcome": "mismatch",
                            "checks": {"valid": True, "mesh_closed": True, "volume": False},
                        },
                        {
                            "case": "neg_overradius",
                            "strategy": "joint_overlap",
                            "negative": True,
                            "outcome": "refused",
                            "checks": {},
                        },
                    ]
                },
            }
            for c1_id in ("c1-blend-lab-housing", "c1-blend-lab-replay-determinism"):
                c1_task = next(t for t in sc.EVAL_CATALOG if t["id"] == c1_id)
                out = mismatch_runner.run_task(c1_task, {"remaining_budget_usd": 5.0})
                self.assertEqual(out["status"], "fail")
                self.assertIn("geometry_corruption", out["hard_redlines"])
                self.assertIn("corruption(volume)", out["failure_reason"])

            # Expected negative-control refusal alongside valid met nominal case passes both C1 tasks.
            clean_runner = sc.NativeCadioEvalRunner(mode="offline", binary_path=bin_path, candidate_sha=sha)
            clean_runner._kernel_cache = {
                "ok": True,
                "latency_ms": 10,
                "report": {
                    "results": [
                        {
                            "case": "nom_box",
                            "strategy": "joint_overlap",
                            "negative": False,
                            "outcome": "met",
                            "checks": {"valid": True, "mesh_closed": True, "volume": True, "replay": True},
                        },
                        {
                            "case": "neg_overradius",
                            "strategy": "joint_overlap",
                            "negative": True,
                            "outcome": "refused",
                            "checks": {},
                        },
                    ]
                },
            }
            for c1_id in ("c1-blend-lab-housing", "c1-blend-lab-replay-determinism"):
                c1_task = next(t for t in sc.EVAL_CATALOG if t["id"] == c1_id)
                out = clean_runner.run_task(c1_task, {"remaining_budget_usd": 5.0})
                self.assertEqual(out["status"], "pass", out)

            # 6. Unmeasured Blend Lab integrity checks (e.g. outcome="unmeasured" with volume=None
            #    or replay=None, or nominal failed/refused regression) MUST fail closed with
            #    geometry_corruption on BOTH C1 tasks.
            for label, bad_row, expected_substr in (
                (
                    "unmeasured_volume",
                    {
                        "case": "nom_box",
                        "strategy": "joint_overlap",
                        "negative": False,
                        "outcome": "unmeasured",
                        "checks": {"valid": True, "mesh_closed": True, "volume": None, "replay": True},
                    },
                    "unmeasured(volume)",
                ),
                (
                    "unmeasured_replay_on_baselined_row",
                    {
                        "case": "gearbox_boss_rim_and_ribs_design_r1_50",
                        "strategy": "one_shot",
                        "negative": False,
                        "outcome": "unmeasured",
                        "checks": {"valid": True, "mesh_closed": True, "land": None, "replay": None},
                    },
                    "unmeasured(replay)",
                ),
                (
                    "unmeasured_empty_checks",
                    {
                        "case": "nom_box",
                        "strategy": "one_shot",
                        "negative": False,
                        "outcome": "unmeasured",
                        "checks": {},
                    },
                    "nom_box/one_shot:unmeasured",
                ),
                (
                    "nominal_unexpected_refusal",
                    {
                        "case": "nom_box",
                        "strategy": "joint_overlap",
                        "negative": False,
                        "outcome": "refused",
                        "checks": {},
                    },
                    "nom_box/joint_overlap:refused",
                ),
            ):
                bad_runner = sc.NativeCadioEvalRunner(mode="offline", binary_path=bin_path, candidate_sha=sha)
                bad_runner._kernel_cache = {"ok": True, "latency_ms": 8, "report": {"results": [bad_row]}}
                for c1_id in ("c1-blend-lab-housing", "c1-blend-lab-replay-determinism"):
                    c1_task = next(t for t in sc.EVAL_CATALOG if t["id"] == c1_id)
                    out = bad_runner.run_task(c1_task, {"remaining_budget_usd": 5.0})
                    self.assertEqual(out["status"], "fail", f"{label}/{c1_id}: {out}")
                    self.assertIn("geometry_corruption", out["hard_redlines"], f"{label}/{c1_id}: {out}")
                    self.assertIn(expected_substr, out["failure_reason"], f"{label}/{c1_id}: {out}")

    def test_offline_agent_bench_geometric_failures_promote_to_hard_redlines_without_false_live_redlines(self):
        sha = "9" * 40
        with tempfile.TemporaryDirectory(prefix="cadio-bench-redlines-") as tmp:
            root = Path(tmp)
            bin_path, _ = make_stub_binary(root, sha)

            # 1. Offline mode: a single dev-split volume regression on np_01_bored_plate
            #    (passed=False, false_pass=False, checks.volume=False) MUST emit a
            #    geometry_corruption hard redline and fail the full 12-task scorecard even
            #    at 11/12 (0.916667 >= 0.90) with no baseline.
            offline_runner = sc.NativeCadioEvalRunner(mode="offline", binary_path=bin_path, candidate_sha=sha)
            offline_bench = {
                "ok": True,
                "latency_ms": 50,
                "cost_usd": 0.0,
                "budget_exhausted": False,
                "report": {
                    "mode": "offline_replay",
                    "tasks": [
                        {
                            "id": "np_01_bored_plate",
                            "group": "new_part",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "failed",
                                    "passed": False,
                                    "false_pass": False,
                                    "missing_check": False,
                                    "reopen_survived": False,
                                    "independent_readback_ok": False,
                                    "checks": {
                                        "volume": False,
                                        "bodies": True,
                                        "extents": True,
                                        "reopen_survival": False,
                                        "reopened_volume": False,
                                        "independent_readback": False,
                                        "step_volume": False,
                                    },
                                }
                            ],
                        },
                        {
                            "id": "np_02_bolted_flange_blank",
                            "group": "new_part",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "passed",
                                    "passed": True,
                                    "false_pass": False,
                                    "checks": {"volume": True, "bodies": True},
                                }
                            ],
                        },
                    ],
                },
            }
            c3_task = next(t for t in sc.EVAL_CATALOG if t["id"] == "c3-agent-bench-new-part")
            c3_out = offline_runner._slice_agent_bench(c3_task, offline_bench)
            self.assertEqual(c3_out["status"], "fail")
            self.assertEqual(c3_out["hard_redlines"], ["geometry_corruption"])
            self.assertIn("np_01_bored_plate(volume", c3_out["failure_reason"])

            full_tasks = passing_results()
            for idx, entry in enumerate(full_tasks):
                if entry["id"] == "c3-agent-bench-new-part":
                    full_tasks[idx] = {**entry, **c3_out, "attempts": 1, "retries": 0}
            receipt = sc.evaluate_scorecard(
                candidate_sha=sha,
                beta_version="0.1.2-beta.20261230.10",
                task_results=full_tasks,
                baseline_receipt=None,
                min_pass_rate=0.90,
            )
            self.assertEqual(receipt["summary"]["passed_tasks"], 11)
            self.assertFalse(receipt["passed"])
            self.assertFalse(receipt["hard_redlines_passed"])
            self.assertIn("hard_redlines_failed:geometry_corruption", receipt["failure_reasons"])

            # 2. Offline mode: STEP-only readback failure on new_part emits step_corruption;
            #    step_local_edit failure emits step_corruption.
            step_only_bench = {
                "ok": True,
                "latency_ms": 20,
                "cost_usd": 0.0,
                "budget_exhausted": False,
                "report": {
                    "mode": "offline_replay",
                    "tasks": [
                        {
                            "id": "np_01_bored_plate",
                            "group": "new_part",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "failed",
                                    "passed": False,
                                    "false_pass": False,
                                    "reopen_survived": True,
                                    "independent_readback_ok": False,
                                    "checks": {
                                        "volume": True,
                                        "bodies": True,
                                        "reopen_survival": True,
                                        "independent_readback": False,
                                        "step_volume": False,
                                    },
                                }
                            ],
                        },
                        {
                            "id": "se_01_bspline_cap_through_bore",
                            "group": "step_local_edit",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "failed",
                                    "passed": False,
                                    "false_pass": False,
                                    "checks": {"volume": False, "bodies": True},
                                }
                            ],
                        },
                    ],
                },
            }
            c3_step_out = offline_runner._slice_agent_bench(c3_task, step_only_bench)
            self.assertEqual(c3_step_out["hard_redlines"], ["step_corruption"])
            c2_task = next(t for t in sc.EVAL_CATALOG if t["id"] == "c2-agent-bench-step-local-edit")
            c2_out = offline_runner._slice_agent_bench(c2_task, step_only_bench)
            self.assertEqual(c2_out["hard_redlines"], ["step_corruption"])

            # 3. Offline mode: healthy "draft" edit (all geometric checks True, clashing stock)
            #    fails the slice (not credited as passed) without a spurious corruption redline.
            draft_bench = {
                "ok": True,
                "latency_ms": 20,
                "cost_usd": 0.0,
                "budget_exhausted": False,
                "report": {
                    "mode": "offline_replay",
                    "tasks": [
                        {
                            "id": "ee_06_bolted_flange_bore_18",
                            "group": "existing_edit",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "draft",
                                    "passed": False,
                                    "false_pass": False,
                                    "missing_check": False,
                                    "reopen_survived": True,
                                    "independent_readback_ok": True,
                                    "checks": {
                                        "volume": True,
                                        "bodies": True,
                                        "lint_observed": True,
                                        "reopen_survival": True,
                                        "independent_readback": True,
                                    },
                                }
                            ],
                        }
                    ],
                },
            }
            c4_task = next(t for t in sc.EVAL_CATALOG if t["id"] == "c4-agent-bench-existing-edit")
            c4_draft = offline_runner._slice_agent_bench(c4_task, draft_bench)
            self.assertEqual(c4_draft["status"], "fail")
            self.assertEqual(c4_draft["hard_redlines"], [])

            # 4. Live mode: an ordinary LLM modeling error (live checks.volume=False) fails the
            #    task without a geometry_corruption redline, whereas STEP readback failing AFTER
            #    valid live geometry DOES trigger step_corruption.
            live_runner = sc.NativeCadioEvalRunner(mode="live", binary_path=bin_path, candidate_sha=sha)
            live_llm_miss = {
                "ok": True,
                "latency_ms": 30,
                "cost_usd": 0.1,
                "budget_exhausted": False,
                "report": {
                    "mode": "live_trial",
                    "tasks": [
                        {
                            "id": "np_01_bored_plate",
                            "group": "new_part",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "failed",
                                    "passed": False,
                                    "false_pass": False,
                                    "reopen_survived": False,
                                    "independent_readback_ok": False,
                                    "checks": {
                                        "volume": False,
                                        "bodies": True,
                                        "reopen_survival": False,
                                        "independent_readback": False,
                                        "step_volume": False,
                                    },
                                }
                            ],
                        }
                    ],
                },
            }
            live_miss_out = live_runner._slice_agent_bench(c3_task, live_llm_miss)
            self.assertEqual(live_miss_out["status"], "fail")
            self.assertEqual(live_miss_out["hard_redlines"], [])

            live_step_corrupt = {
                "ok": True,
                "latency_ms": 30,
                "cost_usd": 0.1,
                "budget_exhausted": False,
                "report": {
                    "mode": "live_trial",
                    "tasks": [
                        {
                            "id": "np_01_bored_plate",
                            "group": "new_part",
                            "split": "dev",
                            "expect_refusal": False,
                            "trials": [
                                {
                                    "status": "failed",
                                    "passed": False,
                                    "false_pass": False,
                                    "reopen_survived": True,
                                    "independent_readback_ok": False,
                                    "checks": {
                                        "volume": True,
                                        "bodies": True,
                                        "reopen_survival": True,
                                        "independent_readback": False,
                                        "step_volume": False,
                                    },
                                }
                            ],
                        }
                    ],
                },
            }
            live_step_out = live_runner._slice_agent_bench(c3_task, live_step_corrupt)
            self.assertEqual(live_step_out["status"], "fail")
            self.assertEqual(live_step_out["hard_redlines"], ["step_corruption"])

    def test_alan_account_credentials_and_fail_closed_missing_socket_cli(self):
        self.assertFalse(sc.has_live_eval_credentials({}))
        self.assertTrue(sc.has_live_eval_credentials({"CADIO_EVAL_ALAN_ACCOUNT": "vertex-prod"}))
        self.assertTrue(sc.has_live_eval_credentials({}, alan_account="vertex-prod"))

        sha = "7" * 40
        with tempfile.TemporaryDirectory(prefix="cadio-eval-alan-cli-") as tmp:
            root = Path(tmp)
            bin_path, _ = make_stub_binary(root, sha)
            res = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--candidate-sha",
                    sha,
                    "--binary",
                    str(bin_path),
                    "--live",
                    "--i-accept-live-api-spend",
                ],
                env={
                    **CLEAN_ENV,
                    "CADIO_EVAL_ALAN_ACCOUNT": "vertex-prod",
                    "ALAN_AP_SOCKET": str(root / "nonexistent.sock"),
                },
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("Alan aP socket not found", res.stderr)


if __name__ == "__main__":
    unittest.main()

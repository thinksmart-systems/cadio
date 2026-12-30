#!/usr/bin/env python3
"""Behavior-driven unit and OS-sandbox tests for scripts/blind_review.py."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import blind_review as br  # noqa: E402


def _git_env() -> dict[str, str]:
    env = dict(os.environ)
    for key in br.GIT_ENV_OVERRIDES:
        env.pop(key, None)
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env["GIT_CONFIG_GLOBAL"] = "/dev/null"
    return env


def _git(repo: Path, *args: str) -> str:
    res = subprocess.run(
        ["git", "-C", str(repo), *args],
        env=_git_env(),
        capture_output=True,
        text=True,
        check=True,
    )
    return res.stdout.strip()


def _make_repo(tmp_dir: Path) -> tuple[Path, str, str]:
    repo = tmp_dir / "repo"
    repo.mkdir()
    _git(repo, "init", "--initial-branch=main")
    _git(repo, "config", "user.name", "Cadio Test")
    _git(repo, "config", "user.email", "test@cadio.local")
    lines = [f"line {i}" for i in range(1, 31)]
    (repo / "lib.rs").write_text("\n".join(lines) + "\n", encoding="utf-8")
    _git(repo, "add", ".")
    _git(repo, "commit", "-m", "initial")
    base_sha = _git(repo, "rev-parse", "HEAD")

    _git(repo, "checkout", "-b", "feat/sample")
    lines[14] = "line 15 changed"
    (repo / "lib.rs").write_text("\n".join(lines) + "\n", encoding="utf-8")
    _git(repo, "add", "lib.rs")
    _git(repo, "commit", "-m", "feat: update line 15")
    head_sha = _git(repo, "rev-parse", "HEAD")
    return repo, base_sha, head_sha


class BlindReviewPolicyTests(unittest.TestCase):
    def setUp(self):
        clean = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith("CADIO_BLIND_REVIEW_")
        }
        patcher = mock.patch.dict(os.environ, clean, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_calibrated_flagship_allowlist_and_downgrade_exclusions(self):
        # Valid heterogeneous flagship pairs pass.
        for builder, reviewer in (
            ("deepseek/deepseek-v4.1-flash", "gpt-6.3-astra"),
            ("gpt-6.3-astra", "gemini-4-neon"),
            ("gemini-4-neon@medium", "claude-opus-4-6"),
            ("claude-sonnet-4-6", "openai/gpt-6.3-astra@high"),
        ):
            res = br.validate_reviewer_policy(builder, reviewer)
            self.assertTrue(res["ok"], f"{builder} -> {reviewer}: {res}")
            self.assertTrue(res["reviewer_flagship"])
            self.assertNotEqual(res["builder_family"], res["reviewer_family"])

        # Calibrated exclusions: fast/Sol/Flash/DeepSeek models MUST be rejected as reviewers.
        for forbidden_reviewer in (
            "gpt-6.2-sol",
            "gemini-3.8-flash",
            "deepseek/deepseek-v4.1-flash",
            "deepseek-r1",
            "gpt-5-mini",
            "claude-haiku-4-5",
            "unknown-model-x",
        ):
            res = br.validate_reviewer_policy("claude-opus-4-6", forbidden_reviewer)
            self.assertFalse(res["ok"], forbidden_reviewer)
            self.assertFalse(res["reviewer_flagship"], forbidden_reviewer)

    def test_same_family_and_conflicting_provider_prefix_fail_closed(self):
        same = br.validate_reviewer_policy("openai/gpt-6.2-sol", "gpt-6.3-astra")
        self.assertFalse(same["ok"])
        self.assertTrue(any("same-family" in e for e in same["errors"]))

        conflict = br.validate_reviewer_policy("deepseek/deepseek-v4.1-flash", "openai/gemini-4-neon")
        self.assertFalse(conflict["ok"])

        auto = br.select_flagship_reviewer("gpt-6.3-astra")
        self.assertNotEqual(auto["family"], "openai")
        self.assertEqual(auto["id"], "gemini-4-neon")

    def test_prompt_excludes_chat_history_and_uses_u8_context(self):
        with self.assertRaises(ValueError):
            br.build_blind_review_prompt(diff="+a", goal="test", chat_history=[{"role": "user", "content": "leak"}])

        with tempfile.TemporaryDirectory(prefix="cadio-br-u8-") as tmp:
            repo, base_sha, head_sha = _make_repo(Path(tmp))
            dry = br.run_blind_review(
                repo=str(repo),
                base=base_sha,
                head=head_sha,
                builder_model="deepseek/deepseek-v4.1-flash",
                reviewer_model="gpt-6.3-astra",
                dry_run=True,
            )
            self.assertTrue(dry["ok"])
            preview = dry["prompt_preview"]
            self.assertIn("line 7", preview)
            self.assertIn("line 23", preview)
            self.assertIn("C1", preview)
            self.assertIn("C6", preview)

    def test_shell_metacharacters_and_repo_runner_overlap_rejected(self):
        for bad_cmd in (
            "python3 foo.py | cat",
            "python3 foo.py; rm -rf /",
            "python3 $(echo foo.py)",
            "python3 -c 'print(1)'",
            "/usr/bin/python3 -c 'print(1)'",
        ):
            with self.assertRaises(ValueError, msg=bad_cmd):
                if bad_cmd.endswith("'print(1)'"):
                    if bad_cmd.startswith("/") and not os.access(bad_cmd.split()[0], os.X_OK):
                        raise ValueError("skip unavailable system python")
                    br.build_isolated_runner_plan(runner=bad_cmd, repo=str(SCRIPTS_DIR.parent), workdir="/tmp")
                else:
                    br.parse_runner_command(bad_cmd)

        with tempfile.TemporaryDirectory(prefix="cadio-br-overlap-") as tmp:
            repo, _, _ = _make_repo(Path(tmp))
            in_repo_script = repo / "runner.py"
            in_repo_script.write_text("print('{}')\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                br.build_isolated_runner_plan(
                    runner=f"{sys.executable} {in_repo_script}",
                    repo=str(repo),
                    workdir=tmp,
                )

    def test_os_ro_sandbox_end_to_end_and_write_denial(self):
        if sys.platform == "darwin" and not os.access("/usr/bin/sandbox-exec", os.X_OK):
            self.skipTest("sandbox-exec unavailable")
        if sys.platform.startswith("linux") and not br._detect_working_bwrap():
            self.skipTest("bwrap unavailable")

        with tempfile.TemporaryDirectory(prefix="cadio-br-e2e-") as tmp:
            tmp_path = Path(tmp)
            repo, base_sha, head_sha = _make_repo(tmp_path)

            # 1. Clean approving runner under real OS :ro sandbox
            approve_runner = tmp_path / "approve_runner.py"
            approve_runner.write_text(
                "import json, os, sys\n"
                "prompt = sys.stdin.read()\n"
                "assert os.environ.get('CADIO_REVIEW_MODE') == 'ro'\n"
                "assert 'line 15 changed' in prompt\n"
                "print(json.dumps({'decision': 'approve', 'summary': 'clean', 'findings': []}))\n",
                encoding="utf-8",
            )
            receipt_path = tmp_path / "receipt.json"
            result = br.run_blind_review(
                repo=str(repo),
                base=base_sha,
                head=head_sha,
                builder_model="deepseek/deepseek-v4.1-flash",
                reviewer_model="gpt-6.3-astra",
                runner=f"{sys.executable} {approve_runner}",
                receipt_out=str(receipt_path),
                max_rounds=1,
            )
            self.assertTrue(result["ok"], result)
            self.assertTrue(receipt_path.exists())
            receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
            self.assertEqual(receipt["schema_version"], 1)
            self.assertEqual(receipt["head_sha"], head_sha)
            self.assertEqual(receipt["base_sha"], base_sha)
            self.assertEqual(receipt["isolation"]["mode"], "ro")
            self.assertIn(receipt["isolation"]["backend"], br.VALID_ISOLATION_BACKENDS)

            verified = br.verify_blind_review_receipt(receipt, head_sha)
            self.assertTrue(verified["ok"], verified)

            # SHA mismatch fails closed.
            mismatch = br.verify_blind_review_receipt(receipt, base_sha)
            self.assertFalse(mismatch["ok"])

            # 2. Runner attempting to read or write inside repo MUST fail closed under OS sandbox.
            evil_runner = tmp_path / "evil_runner.py"
            evil_runner.write_text(
                "import json, pathlib, sys\n"
                "sys.stdin.read()\n"
                f"p = pathlib.Path({str(repo / 'lib.rs')!r})\n"
                "p.write_text('pwned', encoding='utf-8')\n"
                "print(json.dumps({'decision': 'approve', 'findings': []}))\n",
                encoding="utf-8",
            )
            with self.assertRaises(RuntimeError):
                br.run_blind_review(
                    repo=str(repo),
                    base=base_sha,
                    head=head_sha,
                    builder_model="deepseek/deepseek-v4.1-flash",
                    reviewer_model="gpt-6.3-astra",
                    runner=f"{sys.executable} {evil_runner}",
                    max_rounds=1,
                )
            self.assertIn("line 15 changed", (repo / "lib.rs").read_text(encoding="utf-8"))

            # 3. Approve with unresolved blocker fails closed to reject across bounded rounds.
            blocker_runner = tmp_path / "blocker_runner.py"
            blocker_runner.write_text(
                "import json, sys\n"
                "sys.stdin.read()\n"
                "print(json.dumps({'decision': 'approve', 'findings': [{'severity': 'blocker', 'description': 'real bug'}]}))\n",
                encoding="utf-8",
            )
            rejected = br.run_blind_review(
                repo=str(repo),
                base=base_sha,
                head=head_sha,
                builder_model="deepseek/deepseek-v4.1-flash",
                reviewer_model="gpt-6.3-astra",
                runner=f"{sys.executable} {blocker_runner}",
                max_rounds=2,
            )
            self.assertFalse(rejected["ok"])
            self.assertEqual(rejected["receipt"]["decision"], "reject")
            self.assertEqual(rejected["receipt"]["rounds"], 2)

            # 4. Round 1 blocker -> Round 2 resolved blocker + approve passes run_blind_review & verify_blind_review_receipt.
            self.assertEqual(
                br.find_unresolved_blockers([{"id": "F1", "severity": "blocker", "blocking": True, "resolved": True}]),
                [],
            )
            resolve_runner = tmp_path / "resolve_runner.py"
            resolve_runner.write_text(
                "import json, os, sys\n"
                "sys.stdin.read()\n"
                "rnd = int(os.environ.get('CADIO_REVIEW_ROUND', '1'))\n"
                "if rnd == 1:\n"
                "    print(json.dumps({'decision': 'reject', 'findings': [{'id': 'F1', 'severity': 'blocker', 'blocking': True, 'description': 'fix me'}]}))\n"
                "else:\n"
                "    print(json.dumps({'decision': 'approve', 'findings': [{'id': 'F1', 'severity': 'blocker', 'blocking': True, 'resolved': True, 'description': 'fixed'}]}))\n",
                encoding="utf-8",
            )
            r2_ok = br.run_blind_review(
                repo=str(repo),
                base=base_sha,
                head=head_sha,
                builder_model="deepseek/deepseek-v4.1-flash",
                reviewer_model="gpt-6.3-astra",
                runner=f"{sys.executable} {resolve_runner}",
                max_rounds=2,
            )
            self.assertTrue(r2_ok["ok"], r2_ok)
            self.assertEqual(r2_ok["receipt"]["rounds"], 2)
            self.assertEqual(r2_ok["receipt"]["decision"], "approve")
            self.assertTrue(br.verify_blind_review_receipt(r2_ok["receipt"], head_sha)["ok"])


if __name__ == "__main__":
    unittest.main()

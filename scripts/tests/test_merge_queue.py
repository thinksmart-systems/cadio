#!/usr/bin/env python3
"""Behavior-driven integration tests for scripts/merge_queue.py against real bare git remotes."""

from __future__ import annotations

import base64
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

import github_app_auth as gh_auth  # noqa: E402
import merge_queue as mq  # noqa: E402


def _git_env() -> dict[str, str]:
    env = mq.clean_git_env(os.environ)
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


def _create_fixture(tmp_dir: Path) -> dict[str, Path]:
    bare = tmp_dir / "origin.git"
    work = tmp_dir / "work"
    state_dir = tmp_dir / "state"
    receipts = tmp_dir / "receipts"
    receipts.mkdir(parents=True)

    subprocess.run(["git", "init", "--bare", "--initial-branch=main", str(bare)], env=_git_env(), check=True, capture_output=True)
    subprocess.run(["git", "clone", str(bare), str(work)], env=_git_env(), check=True, capture_output=True)
    _git(work, "config", "user.name", "Cadio Test")
    _git(work, "config", "user.email", "test@cadio.local")
    (work / "README.md").write_text("# Cadio Test Repo\n", encoding="utf-8")
    (work / "crates" / "cadio-kernel" / "src").mkdir(parents=True)
    (work / "crates" / "cadio-kernel" / "src" / "lib.rs").write_text("pub fn v() -> i32 { 1 }\n", encoding="utf-8")
    (work / "crates" / "cadio-viewer" / "src").mkdir(parents=True)
    (work / "crates" / "cadio-viewer" / "src" / "lib.rs").write_text("pub fn ui() -> i32 { 1 }\n", encoding="utf-8")
    _git(work, "add", ".")
    _git(work, "commit", "-m", "initial")
    _git(work, "push", "-u", "origin", "main")
    return {"bare": bare, "work": work, "state_dir": state_dir, "receipts": receipts}


def _commit_branch(work: Path, branch: str, files: dict[str, str], *, base: str = "main", msg: str | None = None) -> str:
    _git(work, "checkout", "-B", branch, base)
    for rel, content in files.items():
        path = work / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
    _git(work, "add", ".")
    _git(work, "commit", "-m", msg or f"change on {branch}")
    sha = _git(work, "rev-parse", "HEAD")
    _git(work, "checkout", "main")
    return sha


def _write_receipt(
    receipts_dir: Path,
    name: str,
    *,
    head_sha: str,
    base_sha: str,
    builder_model: str = "deepseek/deepseek-v4.1-flash",
    builder_family: str = "deepseek",
    reviewer_model: str = "gpt-6.3-astra",
    reviewer_family: str = "openai",
    reviewer_flagship: bool = True,
    decision: str = "approve",
    rounds: int = 1,
) -> Path:
    path = receipts_dir / f"{name}.json"
    path.write_text(
        json.dumps({
            "schema_version": 1,
            "head_sha": head_sha,
            "base_sha": base_sha,
            "builder_model": builder_model,
            "builder_family": builder_family,
            "reviewer_model": reviewer_model,
            "reviewer_family": reviewer_family,
            "reviewer_flagship": reviewer_flagship,
            "isolation": {"mode": "ro", "backend": "llmfs-tool-free"},
            "rounds": rounds,
            "max_rounds": 2,
            "decision": decision,
            "findings": [],
            "created_at": "2026-12-30T00:00:00Z",
        }),
        encoding="utf-8",
    )
    return path


class MergeQueueIntegrationTests(unittest.TestCase):
    def setUp(self):
        clean = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("CADIO_BLIND_REVIEW_", "CADIO_MQ_", "MERGE_QUEUE_"))
        }
        clean["MERGE_QUEUE_APP_ENV_FILE"] = ""
        patcher = mock.patch.dict(os.environ, clean, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_admission_rejects_invalid_mismatched_downgraded_and_partial_receipts(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-admit-") as tmp:
            fx = _create_fixture(Path(tmp))
            base = _git(fx["work"], "rev-parse", "main")
            c1 = _commit_branch(fx["work"], "feat/a", {"docs/a.md": "a\n"})
            c2 = _commit_branch(fx["work"], "feat/a", {"docs/b.md": "b\n"}, base=c1)

            # Missing receipt fails closed.
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(fx["receipts"] / "missing.json"), state_dir=str(fx["state_dir"]))

            # SHA mismatch fails closed.
            bad_sha = _write_receipt(fx["receipts"], "bad-sha", head_sha=c1, base_sha=base)
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(bad_sha), state_dir=str(fx["state_dir"]))

            # Same-family receipt fails closed.
            same_fam = _write_receipt(
                fx["receipts"], "same-fam", head_sha=c2, base_sha=base,
                builder_model="gpt-6.2-sol", builder_family="openai",
                reviewer_model="gpt-6.3-astra", reviewer_family="openai",
            )
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(same_fam), state_dir=str(fx["state_dir"]))

            # Downgraded non-flagship reviewer fails closed.
            downgraded = _write_receipt(
                fx["receipts"], "downgraded", head_sha=c2, base_sha=base,
                reviewer_model="gemini-3.8-flash", reviewer_family="gemini",
            )
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(downgraded), state_dir=str(fx["state_dir"]))

            # Partial-range receipt (base_sha=c1 missing c1 itself) fails closed.
            partial = _write_receipt(fx["receipts"], "partial", head_sha=c2, base_sha=c1)
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(partial), state_dir=str(fx["state_dir"]))

            # Valid full-range receipt succeeds and deduplicates on repeat enqueue.
            good = _write_receipt(fx["receipts"], "good", head_sha=c2, base_sha=base)
            # Nonexistent branch with valid --sha fails closed.
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(
                    repo=str(fx["work"]), branch="feat/does-not-exist", sha=c2, receipt_path=str(good), state_dir=str(fx["state_dir"])
                )
            # Unrelated --sha not an ancestor of --branch fails closed.
            other_sha = _commit_branch(fx["work"], "feat/other", {"docs/other.md": "other\n"})
            with self.assertRaises(mq.AdmissionError):
                mq.enqueue_item(
                    repo=str(fx["work"]), branch="feat/other", sha=c2, receipt_path=str(good), state_dir=str(fx["state_dir"])
                )
            # Merge commit in branch range fails closed at admission time.
            _git(fx["work"], "checkout", "-B", "feat/merge-branch", c2)
            _git(fx["work"], "merge", "--no-ff", other_sha, "-m", "merge commit")
            merge_sha = _git(fx["work"], "rev-parse", "HEAD")
            _git(fx["work"], "checkout", "main")
            merge_rec = _write_receipt(fx["receipts"], "merge", head_sha=merge_sha, base_sha=base)
            with self.assertRaises(mq.AdmissionError) as merge_err:
                mq.enqueue_item(
                    repo=str(fx["work"]), branch="feat/merge-branch", receipt_path=str(merge_rec), state_dir=str(fx["state_dir"])
                )
            self.assertIn("merge commit", str(merge_err.exception).lower())

            first = mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(good), state_dir=str(fx["state_dir"]))
            self.assertEqual(first["action"], "enqueued")
            second = mq.enqueue_item(repo=str(fx["work"]), branch="feat/a", receipt_path=str(good), state_dir=str(fx["state_dir"]))
            self.assertEqual(second["action"], "already_queued")

    def test_batch_of_three_non_core_commits_lands_linearly_in_one_gate_run(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-batch3-") as tmp:
            fx = _create_fixture(Path(tmp))
            base = _git(fx["work"], "rev-parse", "main")
            for idx in (1, 2, 3):
                sha = _commit_branch(fx["work"], f"feat/doc-{idx}", {f"docs/note-{idx}.md": f"note {idx}\n"})
                rec = _write_receipt(fx["receipts"], f"doc-{idx}", head_sha=sha, base_sha=base)
                mq.enqueue_item(repo=str(fx["work"]), branch=f"feat/doc-{idx}", receipt_path=str(rec), state_dir=str(fx["state_dir"]))

            res = mq.drain_queue(repo=str(fx["work"]), state_dir=str(fx["state_dir"]), gate_cmd="true")
            self.assertEqual(len(res["landed"]), 3)
            self.assertEqual(len(res["bounced"]), 0)
            self.assertEqual(res["gate_runs"], 1)
            self.assertEqual(_git(fx["bare"], "rev-list", "--merges", f"{base}..main"), "")
            commits = _git(fx["bare"], "rev-list", f"{base}..main").splitlines()
            self.assertEqual(len(commits), 3)
            # Re-enqueuing an already-landed SHA deduplicates cleanly.
            rec1 = fx["receipts"] / "doc-1.json"
            again = mq.enqueue_item(repo=str(fx["work"]), branch="feat/doc-1", receipt_path=str(rec1), state_dir=str(fx["state_dir"]))
            self.assertEqual(again["action"], "already_landed")

    def test_core_paths_isolate_solo_even_with_non_core_items_behind(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-core-") as tmp:
            fx = _create_fixture(Path(tmp))
            base = _git(fx["work"], "rev-parse", "main")
            core_sha = _commit_branch(
                fx["work"], "feat/kernel-fix", {"crates/cadio-kernel/src/lib.rs": "pub fn v() -> i32 { 2 }\n"}
            )
            doc_sha = _commit_branch(fx["work"], "feat/doc", {"docs/x.md": "x\n"})

            rec_core = _write_receipt(fx["receipts"], "core", head_sha=core_sha, base_sha=base)
            rec_doc = _write_receipt(fx["receipts"], "doc", head_sha=doc_sha, base_sha=base)
            mq.enqueue_item(repo=str(fx["work"]), branch="feat/kernel-fix", receipt_path=str(rec_core), state_dir=str(fx["state_dir"]))
            mq.enqueue_item(repo=str(fx["work"]), branch="feat/doc", receipt_path=str(rec_doc), state_dir=str(fx["state_dir"]))

            res = mq.drain_queue(repo=str(fx["work"]), state_dir=str(fx["state_dir"]), gate_cmd="true")
            self.assertEqual(len(res["batches"]), 2)
            self.assertTrue(res["batches"][0]["is_core"])
            self.assertEqual(res["batches"][0]["batch_size"], 1)
            self.assertFalse(res["batches"][1]["is_core"])
            self.assertEqual(res["batches"][1]["batch_size"], 1)

    def test_drain_reclassifies_stacked_branch_touching_core_as_solo(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-stacked-") as tmp:
            fx = _create_fixture(Path(tmp))
            base = _git(fx["work"], "rev-parse", "main")
            core_parent = _commit_branch(
                fx["work"], "feat/parent-core", {"crates/cadio-exchange/src/lib.rs": "pub fn ex() {}\n"}
            )
            stacked_head = _commit_branch(
                fx["work"], "feat/stacked-doc", {"docs/stacked.md": "stacked\n"}, base=core_parent
            )
            sibling_doc = _commit_branch(fx["work"], "feat/sibling-doc", {"docs/sib.md": "sib\n"})

            # Enqueue stacked branch with --base=core_parent (looks non-core at enqueue time,
            # while full receipt covers main..stacked_head). Drain MUST reclassify against main as core-solo!
            rec_stacked = _write_receipt(fx["receipts"], "stacked", head_sha=stacked_head, base_sha=base)
            rec_sib = _write_receipt(fx["receipts"], "sib", head_sha=sibling_doc, base_sha=base)
            enq = mq.enqueue_item(
                repo=str(fx["work"]),
                branch="feat/stacked-doc",
                base=core_parent,
                receipt_path=str(rec_stacked),
                state_dir=str(fx["state_dir"]),
            )
            self.assertFalse(enq["item"]["classification"]["is_core"])
            mq.enqueue_item(
                repo=str(fx["work"]),
                branch="feat/sibling-doc",
                receipt_path=str(rec_sib),
                state_dir=str(fx["state_dir"]),
            )

            res = mq.drain_queue(repo=str(fx["work"]), state_dir=str(fx["state_dir"]), gate_cmd="true")
            self.assertEqual(len(res["batches"]), 2)
            self.assertTrue(res["batches"][0]["is_core"])
            self.assertEqual(res["batches"][0]["batch_size"], 1)
            self.assertFalse(res["batches"][1]["is_core"])

    def test_faulty_commit_triggers_bisect_bounces_only_faulty_and_lands_clean(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-bisect-") as tmp:
            fx = _create_fixture(Path(tmp))
            base = _git(fx["work"], "rev-parse", "main")
            s1 = _commit_branch(fx["work"], "feat/clean-1", {"docs/c1.md": "ok\n"})
            s2 = _commit_branch(fx["work"], "feat/faulty-2", {"docs/BAD_SENTINEL.txt": "boom\n"})
            s3 = _commit_branch(fx["work"], "feat/clean-3", {"docs/c3.md": "ok\n"})

            for name, br_name, sha in (("c1", "feat/clean-1", s1), ("f2", "feat/faulty-2", s2), ("c3", "feat/clean-3", s3)):
                rec = _write_receipt(fx["receipts"], name, head_sha=sha, base_sha=base)
                mq.enqueue_item(repo=str(fx["work"]), branch=br_name, receipt_path=str(rec), state_dir=str(fx["state_dir"]))

            refresh_marker = Path(tmp) / "refreshed.txt"
            gate_cmd = "test ! -f docs/BAD_SENTINEL.txt || (echo 'BAD_SENTINEL detected' >&2; exit 1)"
            res = mq.drain_queue(
                repo=str(fx["work"]),
                state_dir=str(fx["state_dir"]),
                gate_cmd=gate_cmd,
                refresh_dev_cmd=f'printf "%s" "$CADIO_MQ_LANDED_SHA" > "{refresh_marker}"',
            )
            self.assertEqual([i["branch"] for i in res["landed"]], ["feat/clean-1", "feat/clean-3"])
            self.assertEqual([i["branch"] for i in res["bounced"]], ["feat/faulty-2"])
            self.assertEqual(res["bounced"][0]["bounce_reason"], "gate_failed")
            self.assertIn("BAD_SENTINEL detected", res["bounced"][0]["failure_summary"])
            self.assertEqual(res["gate_runs"], 4)
            # Zero merge commits and faulty file NEVER touched bare origin/main.
            self.assertEqual(_git(fx["bare"], "rev-list", "--merges", f"{base}..main"), "")
            tree_files = _git(fx["bare"], "ls-tree", "-r", "--name-only", "main").splitlines()
            self.assertIn("docs/c1.md", tree_files)
            self.assertIn("docs/c3.md", tree_files)
            self.assertNotIn("docs/BAD_SENTINEL.txt", tree_files)
            # --refresh-dev-cmd ran with final landed SHA.
            self.assertTrue(res["refresh_dev"]["invoked"])
            self.assertTrue(res["refresh_dev"]["ok"])
            self.assertEqual(refresh_marker.read_text(encoding="utf-8"), _git(fx["bare"], "rev-parse", "main"))

    def test_merge_conflict_isolates_only_conflicting_item_and_dry_run_skips_refresh(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-conflict-") as tmp:
            fx = _create_fixture(Path(tmp))
            base = _git(fx["work"], "rev-parse", "main")
            s1 = _commit_branch(fx["work"], "feat/readme-a", {"README.md": "# Version A\n"})
            s2 = _commit_branch(fx["work"], "feat/readme-b", {"README.md": "# Version B\n"})
            s3 = _commit_branch(fx["work"], "feat/clean-doc", {"docs/clean.md": "clean\n"})

            for name, br_name, sha in (("a", "feat/readme-a", s1), ("b", "feat/readme-b", s2), ("c", "feat/clean-doc", s3)):
                rec = _write_receipt(fx["receipts"], name, head_sha=sha, base_sha=base)
                mq.enqueue_item(repo=str(fx["work"]), branch=br_name, receipt_path=str(rec), state_dir=str(fx["state_dir"]))

            refresh_marker = Path(tmp) / "dry-refresh.txt"
            dry = mq.drain_queue(
                repo=str(fx["work"]),
                state_dir=str(fx["state_dir"]),
                gate_cmd="true",
                refresh_dev_cmd=f'touch "{refresh_marker}"',
                dry_run=True,
                max_batches=1,
            )
            self.assertFalse(dry["refresh_dev"]["invoked"])
            self.assertFalse(refresh_marker.exists())
            self.assertEqual(_git(fx["bare"], "rev-parse", "main"), base)

            real = mq.drain_queue(repo=str(fx["work"]), state_dir=str(fx["state_dir"]), gate_cmd="true")
            self.assertEqual([i["branch"] for i in real["landed"]], ["feat/readme-a", "feat/clean-doc"])
            self.assertEqual([i["branch"] for i in real["bounced"]], ["feat/readme-b"])
            self.assertEqual(real["bounced"][0]["bounce_reason"], "merge_conflict")

    def test_concurrent_fcntl_lock_contention_fails_closed(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-lock-") as tmp:
            state_dir = Path(tmp) / "state"
            with mq.queue_lock(str(state_dir), "holder-op"):
                with self.assertRaises(mq.LockContentionError) as ctx:
                    with mq.queue_lock(str(state_dir), "contender-op"):
                        pass
                self.assertIn("holder-op", str(ctx.exception))

    def test_workflow_dot_paths_classify_core_and_cargo_kernel_target_name_matches(self):
        for rel in (".github/workflows/ci.yml", "./.github/workflows/ci.yml"):
            self.assertTrue(mq.is_core_path(rel), rel)
            cls = mq.classify_changed_paths([rel])
            self.assertTrue(cls["is_core"], cls)
            self.assertEqual(cls["batch_limit"], 1)
            self.assertEqual(cls["core_paths"], [".github/workflows/ci.yml"])

        cargo_json = "\n".join([
            json.dumps({
                "reason": "compiler-artifact",
                "target": {"name": "cadio_kernel", "kind": ["lib"]},
                "profile": {"test": False},
                "executable": None,
            }),
            json.dumps({
                "reason": "compiler-artifact",
                "target": {"name": "cadio_kernel", "kind": ["lib"]},
                "profile": {"test": True},
                "executable": "/tmp/target/debug/deps/cadio_kernel-abcdef",
            }),
        ])
        self.assertEqual(
            mq._extract_kernel_test_executable(cargo_json),
            "/tmp/target/debug/deps/cadio_kernel-abcdef",
        )

    def test_stacked_branch_excludes_already_landed_rewritten_parent_commits(self):
        with tempfile.TemporaryDirectory(prefix="cadio-mq-stacked-rewritten-") as tmp:
            fx = _create_fixture(Path(tmp))
            m0 = _git(fx["work"], "rev-parse", "main")

            # Parent branch has 2 commits modifying the same file (v1 -> v2).
            p1 = _commit_branch(fx["work"], "feat/parent", {"docs/shared.md": "value 1\n"}, base=m0, msg="parent v1")
            p2 = _commit_branch(fx["work"], "feat/parent", {"docs/shared.md": "value 2\n"}, base=p1, msg="parent v2")
            # Child branch stacks cleanly on top of parent with an unrelated file.
            c1 = _commit_branch(fx["work"], "feat/child", {"docs/child.md": "child ok\n"}, base=p2, msg="child add")

            # Main advances independently on an unrelated file, forcing cherry-pick rewrite of parent.
            _git(fx["work"], "checkout", "main")
            (fx["work"] / "docs").mkdir(exist_ok=True)
            (fx["work"] / "docs" / "upstream.md").write_text("main moved\n", encoding="utf-8")
            _git(fx["work"], "add", ".")
            _git(fx["work"], "commit", "-m", "main advanced")
            _git(fx["work"], "push", "origin", "main")
            m1 = _git(fx["work"], "rev-parse", "main")

            rec_parent = _write_receipt(fx["receipts"], "parent", head_sha=p2, base_sha=m0)
            rec_child = _write_receipt(fx["receipts"], "child", head_sha=c1, base_sha=m0)
            mq.enqueue_item(
                repo=str(fx["work"]), branch="feat/parent", base=m0, receipt_path=str(rec_parent), state_dir=str(fx["state_dir"])
            )
            mq.enqueue_item(
                repo=str(fx["work"]), branch="feat/child", base=m0, receipt_path=str(rec_child), state_dir=str(fx["state_dir"])
            )

            # Drain parent in batch 1 (via max_batches=1 after making parent solo or same batch);
            # first test separate drains (parent lands and gets rewritten onto m1, then child lands cleanly!).
            first = mq.drain_queue(repo=str(fx["work"]), state_dir=str(fx["state_dir"]), gate_cmd="true")
            self.assertEqual([i["branch"] for i in first["landed"]], ["feat/parent", "feat/child"])
            self.assertEqual(first["bounced"], [])
            self.assertEqual(_git(fx["bare"], "rev-list", "--merges", f"{m1}..main"), "")
            self.assertEqual(_git(fx["bare"], "show", "main:docs/shared.md"), "value 2")
            self.assertEqual(_git(fx["bare"], "show", "main:docs/child.md"), "child ok")

            # Also verify cross-drain case: another child stacked on c1 after first drain already landed & rewrote c1!
            c2 = _commit_branch(fx["work"], "feat/grandchild", {"docs/grandchild.md": "grandchild ok\n"}, base=c1, msg="grandchild")
            rec_gc = _write_receipt(fx["receipts"], "gc", head_sha=c2, base_sha=m0)
            mq.enqueue_item(
                repo=str(fx["work"]), branch="feat/grandchild", base=m0, receipt_path=str(rec_gc), state_dir=str(fx["state_dir"])
            )
            second = mq.drain_queue(repo=str(fx["work"]), state_dir=str(fx["state_dir"]), gate_cmd="true")
            self.assertEqual([i["branch"] for i in second["landed"]], ["feat/grandchild"])
            self.assertEqual(second["bounced"], [])
            self.assertEqual(_git(fx["bare"], "show", "main:docs/grandchild.md"), "grandchild ok")

    def test_github_app_auth_config_jwt_token_askpass_and_push_redaction(self):
        self.assertTrue(mq.is_core_path("scripts/github_app_auth.py"))

        # 1. Remote URL parser recognizes GitHub SSH/HTTPS and ignores local bare paths.
        self.assertEqual(
            gh_auth.parse_github_repo_from_remote_url("git@github.com:thinksmart-systems/cadio.git"),
            ("thinksmart-systems", "cadio"),
        )
        self.assertEqual(
            gh_auth.parse_github_repo_from_remote_url("https://github.com/thinksmart-systems/cadio.git"),
            ("thinksmart-systems", "cadio"),
        )
        self.assertEqual(
            gh_auth.parse_github_repo_from_remote_url("ssh://git@github.com/thinksmart-systems/cadio"),
            ("thinksmart-systems", "cadio"),
        )
        self.assertIsNone(gh_auth.parse_github_repo_from_remote_url("/tmp/origin.git"))
        self.assertIsNone(gh_auth.parse_github_repo_from_remote_url("file:///tmp/origin.git"))

        with tempfile.TemporaryDirectory(prefix="cadio-ghapp-") as tmp:
            root = Path(tmp)
            key_path = root / "app.pem"
            key_path.write_text("DUMMY PEM\n", encoding="utf-8")
            env_file = root / "merge-queue.env"
            env_file.write_text(
                "# ThinkSmart Merge Queue GitHub App\n"
                'export MERGE_QUEUE_APP_ID="123456"\n'
                f"MERGE_QUEUE_APP_PRIVATE_KEY_PATH='{key_path}'\n",
                encoding="utf-8",
            )

            # Unconfigured returns None; explicit MERGE_QUEUE_APP_ENV_FILE="" and MERGE_QUEUE_APP_AUTH=0
            # MUST NOT fall back to ~/.config/thinksmart/merge-queue.env even when populated!
            fake_home = root / "fake-home"
            default_cfg_path = fake_home / ".config" / "thinksmart" / "merge-queue.env"
            default_cfg_path.parent.mkdir(parents=True)
            default_cfg_path.write_text(
                f'MERGE_QUEUE_APP_ID="555555"\nMERGE_QUEUE_APP_PRIVATE_KEY_PATH="{key_path}"\n',
                encoding="utf-8",
            )
            with mock.patch.dict(os.environ, {"HOME": str(fake_home)}):
                self.assertIsNone(gh_auth.load_github_app_push_config({"MERGE_QUEUE_APP_ENV_FILE": ""}))
                self.assertIsNone(gh_auth.load_github_app_push_config({"MERGE_QUEUE_ENV_FILE": ""}))
                self.assertIsNone(gh_auth.load_github_app_push_config({"MERGE_QUEUE_APP_AUTH": "0"}))
                loaded_default = gh_auth.load_github_app_push_config({})
                assert loaded_default is not None
                self.assertEqual(loaded_default["app_id"], "555555")

            self.assertIsNone(gh_auth.load_github_app_push_config({}, env_file=root / "absent.env"))
            with self.assertRaises(ValueError):
                gh_auth.load_github_app_push_config({"MERGE_QUEUE_APP_ID": "123"}, env_file=root / "absent.env")
            with self.assertRaises(ValueError):
                gh_auth.load_github_app_push_config(
                    {"MERGE_QUEUE_APP_ID": "123", "MERGE_QUEUE_APP_PRIVATE_KEY_PATH": str(root / "missing.pem")},
                    env_file=root / "absent.env",
                )

            # Loads dotenv cleanly and lets explicit env override dotenv.
            cfg = gh_auth.load_github_app_push_config({}, env_file=env_file)
            assert cfg is not None
            self.assertEqual(cfg["app_id"], "123456")
            self.assertEqual(os.path.realpath(cfg["private_key_path"]), os.path.realpath(str(key_path)))
            cfg_override = gh_auth.load_github_app_push_config({"MERGE_QUEUE_APP_ID": "999999"}, env_file=env_file)
            assert cfg_override is not None
            self.assertEqual(cfg_override["app_id"], "999999")

            # 2. JWT builder invokes openssl dgst -sha256 -sign and emits 3-segment RS256 JWT.
            seen_openssl_cmd: list[str] = []

            def fake_openssl(cmd, *, input, capture_output, check):
                seen_openssl_cmd.extend(cmd)
                self.assertIn(b".", input)
                return subprocess.CompletedProcess(cmd, 0, stdout=b"raw-sig-bytes", stderr=b"")

            jwt = gh_auth.build_github_app_jwt(
                app_id="123456",
                private_key_path=str(key_path),
                now_ts=1_700_000_000,
                run_cmd=fake_openssl,
            )
            self.assertEqual(seen_openssl_cmd[:4], ["openssl", "dgst", "-sha256", "-sign"])
            parts = jwt.split(".")
            self.assertEqual(len(parts), 3)

            # 2b. Real openssl RSA-2048 sign + verify roundtrip when openssl is on PATH.
            if shutil.which("openssl"):
                real_key = root / "real.pem"
                real_pub = root / "real.pub"
                subprocess.run(
                    ["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-out", str(real_key)],
                    check=True,
                    capture_output=True,
                )
                subprocess.run(
                    ["openssl", "pkey", "-in", str(real_key), "-pubout", "-out", str(real_pub)],
                    check=True,
                    capture_output=True,
                )
                real_jwt = gh_auth.build_github_app_jwt(app_id="123456", private_key_path=str(real_key), now_ts=1_700_000_000)
                h_b64, p_b64, sig_b64 = real_jwt.split(".")
                padded = sig_b64 + "=" * (-len(sig_b64) % 4)
                sig_file = root / "jwt.sig"
                sig_file.write_bytes(base64.urlsafe_b64decode(padded))
                verify_res = subprocess.run(
                    ["openssl", "dgst", "-sha256", "-verify", str(real_pub), "-signature", str(sig_file)],
                    input=f"{h_b64}.{p_b64}".encode("ascii"),
                    capture_output=True,
                    check=False,
                )
                self.assertEqual(verify_res.returncode, 0, verify_res.stderr.decode("utf-8", errors="replace"))

            # 3. Installation lookup + single-repo token minting via mocked urllib.request.urlopen.
            seen_requests: list[tuple[str, str, dict | None]] = []

            class _FakeResp:
                def __init__(self, payload: object) -> None:
                    self._raw = json.dumps(payload).encode("utf-8")

                def read(self) -> bytes:
                    return self._raw

                def __enter__(self):
                    return self

                def __exit__(self, _et, _ev, _tb):
                    return False

            def fake_urlopen(req, timeout=20.0):
                body = json.loads(req.data.decode("utf-8")) if req.data else None
                seen_requests.append((req.get_method(), req.full_url, body))
                self.assertEqual(req.get_header("Authorization"), f"Bearer {jwt}")
                if req.full_url.endswith("/repos/thinksmart-systems/cadio/installation"):
                    return _FakeResp({"id": 778899, "account": {"login": "thinksmart-systems"}})
                if req.full_url.endswith("/app/installations/778899/access_tokens"):
                    return _FakeResp({"token": "ghs_secret+install/token_987654321"})
                raise AssertionError(f"unexpected URL {req.full_url}")

            with mock.patch.object(gh_auth, "build_github_app_jwt", return_value=jwt):
                minted = gh_auth.mint_github_app_installation_token(
                    app_id="123456",
                    private_key_path=str(key_path),
                    owner="thinksmart-systems",
                    repo="cadio",
                    urlopen_fn=fake_urlopen,
                )
            self.assertEqual(minted, "ghs_secret+install/token_987654321")
            self.assertEqual(seen_requests[0][1], "https://api.github.com/repos/thinksmart-systems/cadio/installation")
            self.assertEqual(seen_requests[1][0], "POST")
            self.assertEqual(
                seen_requests[1][2],
                {"repositories": ["cadio"], "permissions": {"contents": "write"}},
            )

            # Workflow-touching push requests least-privilege workflows: write alongside contents: write.
            seen_requests.clear()
            with mock.patch.object(gh_auth, "build_github_app_jwt", return_value=jwt):
                gh_auth.mint_github_app_installation_token(
                    app_id="123456",
                    private_key_path=str(key_path),
                    owner="thinksmart-systems",
                    repo="cadio",
                    include_workflows=True,
                    urlopen_fn=fake_urlopen,
                )
            self.assertEqual(
                seen_requests[1][2],
                {"repositories": ["cadio"], "permissions": {"contents": "write", "workflows": "write"}},
            )

            # Redaction scrubs BOTH raw and URL-encoded forms of secrets.
            self.assertEqual(
                gh_auth.redact_secrets("raw ghs_secret+install/token_987654321 enc ghs_secret%2Binstall%2Ftoken_987654321", [minted]),
                "raw [REDACTED] enc [REDACTED]",
            )

            # 4. Ephemeral GIT_ASKPASS serves x-access-token + token and deletes files on exit.
            with gh_auth.ephemeral_git_askpass(minted) as ask_env:
                askpass = Path(ask_env["GIT_ASKPASS"])
                self.assertTrue(askpass.is_file())
                self.assertEqual(ask_env["GIT_TERMINAL_PROMPT"], "0")
                u_out = subprocess.check_output([str(askpass), "Username for 'https://github.com':"], text=True).strip()
                p_out = subprocess.check_output([str(askpass), "Password for 'https://x-access-token@github.com':"], text=True).strip()
                self.assertEqual(u_out, "x-access-token")
                self.assertEqual(p_out, minted)
                ask_dir = askpass.parent
            self.assertFalse(ask_dir.exists())

            # 5. _push_linear_ff clears credential.helper + global/URL-scoped http.extraheader,
            #    requests workflows:write when .github/workflows/ changed, redacts raw & URL-encoded
            #    tokens from stderr on failure, and syncs refs/remotes/<remote>/<branch> on success.
            captured_git_calls: list[tuple[list[str], dict | None]] = []
            seen_mint_kwargs: list[dict] = []

            def fake_mint(**kwargs):
                seen_mint_kwargs.append(kwargs)
                return minted

            def make_fake_run_git(push_ok: bool):
                def _run(repo_dir, args, *, allow_fail=False, env=None):
                    captured_git_calls.append((list(args), dict(env) if env else None))
                    if args[:2] == ["remote", "get-url"]:
                        return {"ok": True, "returncode": 0, "stdout": "git@github.com:thinksmart-systems/cadio.git\n", "stderr": ""}
                    if args[:2] == ["diff", "--name-only"]:
                        return {"ok": True, "returncode": 0, "stdout": ".github/workflows/ci.yml\0", "stderr": ""}
                    if args[:1] == ["update-ref"]:
                        return {"ok": True, "returncode": 0, "stdout": "", "stderr": ""}
                    if push_ok:
                        return {"ok": True, "returncode": 0, "stdout": "", "stderr": ""}
                    return {
                        "ok": False,
                        "returncode": 1,
                        "stdout": "",
                        "stderr": f"fatal: auth failed with leaked {minted} and ghs_secret%2Binstall%2Ftoken_987654321",
                    }
                return _run

            with mock.patch.dict(
                os.environ,
                {"MERGE_QUEUE_APP_ID": "123456", "MERGE_QUEUE_APP_PRIVATE_KEY_PATH": str(key_path)},
            ):
                with mock.patch.object(gh_auth, "mint_github_app_installation_token", side_effect=fake_mint):
                    with mock.patch.object(mq, "run_git", side_effect=make_fake_run_git(push_ok=False)):
                        push_res = mq._push_linear_ff(str(root), "origin", "main", "a" * 40, base_sha="b" * 40)

            self.assertFalse(push_res["ok"])
            self.assertTrue(seen_mint_kwargs[0]["include_workflows"])
            self.assertNotIn(minted, push_res["stderr"])
            self.assertNotIn("ghs_secret%2B", push_res["stderr"])
            self.assertIn("[REDACTED]", push_res["stderr"])
            push_args, push_env = captured_git_calls[-1]
            self.assertIn("credential.helper=", push_args)
            self.assertIn("http.extraheader=", push_args)
            self.assertIn("http.https://github.com/.extraheader=", push_args)
            self.assertIn("https://github.com/thinksmart-systems/cadio.git", push_args)
            self.assertNotIn(minted, " ".join(push_args))
            assert push_env is not None
            self.assertIn("GIT_ASKPASS", push_env)
            self.assertNotIn(minted, " ".join(push_env.values()))

            # Successful URL push updates refs/remotes/origin/main to candidate_sha.
            captured_git_calls.clear()
            with mock.patch.dict(
                os.environ,
                {"MERGE_QUEUE_APP_ID": "123456", "MERGE_QUEUE_APP_PRIVATE_KEY_PATH": str(key_path)},
            ):
                with mock.patch.object(gh_auth, "mint_github_app_installation_token", side_effect=fake_mint):
                    with mock.patch.object(mq, "run_git", side_effect=make_fake_run_git(push_ok=True)):
                        ok_push = mq._push_linear_ff(str(root), "origin", "main", "a" * 40, base_sha="b" * 40)
            self.assertTrue(ok_push["ok"])
            self.assertEqual(captured_git_calls[-1][0], ["update-ref", "refs/remotes/origin/main", "a" * 40])

    def test_macos_keychain_app_auth_precedence_decoding_signing_cleanup_and_fail_closed(self):
        with tempfile.TemporaryDirectory(prefix="cadio-ghapp-kc-") as tmp:
            root = Path(tmp)
            pem_file = root / "file-key.pem"
            pem_file.write_text("-----BEGIN PRIVATE KEY-----\nDUMMY\n-----END PRIVATE KEY-----\n", encoding="utf-8")

            # 1. Config parsing: keychain service + default account = app_id, explicit account override,
            #    explicit MERGE_QUEUE_APP_PRIVATE_KEY_PATH > MERGE_QUEUE_APP_KEYCHAIN_SERVICE precedence,
            #    and fail-closed on non-macOS / incomplete / flag-like inputs.
            kc_env_file = root / "mq-kc.env"
            kc_env_file.write_text(
                "MERGE_QUEUE_APP_ID=6476349\n"
                "MERGE_QUEUE_APP_KEYCHAIN_SERVICE=thinksmart-merge-queue-app\n",
                encoding="utf-8",
            )
            kc_cfg = gh_auth.load_merge_queue_app_config({}, env_file=kc_env_file, platform_name="darwin")
            assert kc_cfg is not None
            self.assertEqual(kc_cfg["key_source"], "keychain")
            self.assertEqual(kc_cfg["app_id"], "6476349")
            self.assertEqual(kc_cfg["keychain_service"], "thinksmart-merge-queue-app")
            self.assertEqual(kc_cfg["keychain_account"], "6476349")
            self.assertEqual(kc_cfg["private_key_path"], "")

            kc_custom_acct = gh_auth.load_merge_queue_app_config(
                {"MERGE_QUEUE_APP_KEYCHAIN_ACCOUNT": "custom-acct"},
                env_file=kc_env_file,
                platform_name="darwin",
            )
            assert kc_custom_acct is not None
            self.assertEqual(kc_custom_acct["keychain_account"], "custom-acct")

            # File path takes precedence over keychain service (works on Linux too!).
            file_over_kc = gh_auth.load_merge_queue_app_config(
                {"MERGE_QUEUE_APP_PRIVATE_KEY_PATH": str(pem_file)},
                env_file=kc_env_file,
                platform_name="linux",
            )
            assert file_over_kc is not None
            self.assertEqual(file_over_kc["key_source"], "file")
            self.assertEqual(os.path.realpath(file_over_kc["private_key_path"]), os.path.realpath(str(pem_file)))
            self.assertEqual(file_over_kc["keychain_service"], "")

            # Keychain-only config MUST fail closed on non-macOS, missing app_id, or flag-like args.
            with self.assertRaises(ValueError):
                gh_auth.load_merge_queue_app_config({}, env_file=kc_env_file, platform_name="linux")
            with self.assertRaises(ValueError):
                gh_auth.load_merge_queue_app_config(
                    {"MERGE_QUEUE_APP_KEYCHAIN_SERVICE": "svc"}, env_file=root / "absent.env", platform_name="darwin"
                )
            with self.assertRaises(ValueError):
                gh_auth.load_merge_queue_app_config(
                    {"MERGE_QUEUE_APP_ID": "6476349", "MERGE_QUEUE_APP_KEYCHAIN_SERVICE": "-bad-flag"},
                    env_file=root / "absent.env",
                    platform_name="darwin",
                )

            # 2. decode_private_key_pem accepts single-line base64 PEM and raw PEM, fails closed on junk without leaking.
            sample_pem = "-----BEGIN PRIVATE KEY-----\nMIIBVQIBADANBgkqhkiG9w0BAQEFAASC\n-----END PRIVATE KEY-----\n"
            b64_single = base64.b64encode(sample_pem.encode("utf-8")).decode("ascii")
            self.assertEqual(gh_auth.decode_private_key_pem(b64_single).decode("utf-8"), sample_pem)
            self.assertEqual(gh_auth.decode_private_key_pem(sample_pem).decode("utf-8"), sample_pem)

            secret_junk = "SUPER_SECRET_RAW_MATERIAL_12345"
            with self.assertRaises(ValueError) as bad_b64:
                gh_auth.decode_private_key_pem(secret_junk)
            self.assertNotIn(secret_junk, str(bad_b64.exception))
            not_pem_b64 = base64.b64encode(secret_junk.encode("utf-8")).decode("ascii")
            with self.assertRaises(ValueError) as bad_pem:
                gh_auth.decode_private_key_pem(not_pem_b64)
            self.assertNotIn(secret_junk, str(bad_pem.exception))

            # 3. End-to-end Keychain lookup via fake `security` stub on PATH + real openssl RSA-2048 JWT sign/verify!
            if not shutil.which("openssl"):
                self.skipTest("openssl unavailable")

            real_key = root / "kc-real.pem"
            real_pub = root / "kc-real.pub"
            subprocess.run(
                ["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-out", str(real_key)],
                check=True,
                capture_output=True,
            )
            subprocess.run(
                ["openssl", "pkey", "-in", str(real_key), "-pubout", "-out", str(real_pub)],
                check=True,
                capture_output=True,
            )
            real_pem_bytes = real_key.read_bytes()
            real_b64 = base64.b64encode(real_pem_bytes).decode("ascii")
            real_key.unlink()  # Prove zero plaintext .pem needed on disk!

            fake_bin = root / "fake-bin"
            fake_bin.mkdir()
            fake_secret_file = root / "kc-secret.txt"
            fake_secret_file.write_text(real_b64 + "\n", encoding="utf-8")
            fake_security = fake_bin / "security"
            fake_security.write_text(
                "#!/bin/sh\n"
                'if [ "$1" = "find-generic-password" ] && [ "$2" = "-s" ] && [ "$3" = "thinksmart-merge-queue-app" ] '
                '&& [ "$4" = "-a" ] && [ "$5" = "6476349" ] && [ "$6" = "-w" ]; then\n'
                f'  cat "{fake_secret_file}"\n'
                "  exit 0\n"
                "fi\n"
                "echo 'security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain.' >&2\n"
                "exit 44\n",
                encoding="utf-8",
            )
            fake_security.chmod(0o755)

            orig_path = os.environ.get("PATH", "")
            with mock.patch.dict(os.environ, {"PATH": f"{fake_bin}{os.pathsep}{orig_path}"}):
                # Single-line base64 PEM from fake `security` on PATH -> valid RS256 JWT.
                kc_jwt = gh_auth.build_github_app_jwt(
                    app_id="6476349",
                    keychain_service="thinksmart-merge-queue-app",
                    keychain_account="6476349",
                    now_ts=1_700_000_000,
                    platform_name="darwin",
                )
                h_b64, p_b64, sig_b64 = kc_jwt.split(".")
                sig_bytes = base64.urlsafe_b64decode(sig_b64 + "=" * (-len(sig_b64) % 4))
                sig_file = root / "kc-jwt.sig"
                sig_file.write_bytes(sig_bytes)
                verify_res = subprocess.run(
                    ["openssl", "dgst", "-sha256", "-verify", str(real_pub), "-signature", str(sig_file)],
                    input=f"{h_b64}.{p_b64}".encode("ascii"),
                    capture_output=True,
                    check=False,
                )
                self.assertEqual(verify_res.returncode, 0, verify_res.stderr.decode("utf-8", errors="replace"))

                # Raw PEM stored directly in Keychain also decodes and signs cleanly.
                fake_secret_file.write_bytes(real_pem_bytes)
                raw_jwt = gh_auth.build_github_app_jwt(
                    app_id="6476349",
                    keychain_service="thinksmart-merge-queue-app",
                    keychain_account="6476349",
                    now_ts=1_700_000_000,
                    platform_name="darwin",
                )
                self.assertEqual(len(raw_jwt.split(".")), 3)

                # Missing Keychain item fails closed cleanly.
                with self.assertRaises(RuntimeError) as missing_kc:
                    gh_auth.build_github_app_jwt(
                        app_id="6476349",
                        keychain_service="nonexistent-service",
                        platform_name="darwin",
                    )
                self.assertIn("not found or unreadable", str(missing_kc.exception))

                # Non-macOS platform fails closed even if fake `security` exists on PATH.
                with self.assertRaises(RuntimeError):
                    gh_auth.read_keychain_private_key_pem(
                        "thinksmart-merge-queue-app", "6476349", platform_name="linux"
                    )

                # End-to-end mint + _push_linear_ff wiring with keychain_service (zero private_key_path).
                class _FakeResp:
                    def __init__(self, payload: object) -> None:
                        self._raw = json.dumps(payload).encode("utf-8")

                    def read(self) -> bytes:
                        return self._raw

                    def __enter__(self):
                        return self

                    def __exit__(self, _et, _ev, _tb):
                        return False

                def fake_urlopen(req, timeout=20.0):
                    if req.full_url.endswith("/repos/thinksmart-systems/cadio/installation"):
                        return _FakeResp({"id": 778899})
                    if req.full_url.endswith("/app/installations/778899/access_tokens"):
                        return _FakeResp({"token": "ghs_keychain_minted_token_123456"})
                    raise AssertionError(f"unexpected URL {req.full_url}")

                minted = gh_auth.mint_github_app_installation_token(
                    app_id="6476349",
                    keychain_service="thinksmart-merge-queue-app",
                    keychain_account="6476349",
                    owner="thinksmart-systems",
                    repo="cadio",
                    platform_name="darwin",
                    urlopen_fn=fake_urlopen,
                )
                self.assertEqual(minted, "ghs_keychain_minted_token_123456")

            # 4. Verify ephemeral_private_key_file sets 0600 inside 0700 dir and cleans up completely on exit.
            with gh_auth.ephemeral_private_key_file(real_pem_bytes) as ephem_path:
                p = Path(ephem_path)
                self.assertTrue(p.is_file())
                self.assertEqual(p.stat().st_mode & 0o777, 0o600)
                self.assertEqual(p.parent.stat().st_mode & 0o777, 0o700)
                ephem_dir = p.parent
            self.assertFalse(ephem_dir.exists())

            # 5. _push_linear_ff passes keychain_service + keychain_account from load_merge_queue_app_config.
            seen_kwargs: list[dict] = []

            def fake_mint_kc(**kwargs):
                seen_kwargs.append(kwargs)
                return "ghs_kc_push_token_999"

            def fake_run_git_kc(_repo, args, *, allow_fail=False, env=None):
                if args[:2] == ["remote", "get-url"]:
                    return {"ok": True, "returncode": 0, "stdout": "git@github.com:thinksmart-systems/cadio.git\n", "stderr": ""}
                return {"ok": True, "returncode": 0, "stdout": "", "stderr": ""}

            with mock.patch.object(gh_auth.sys, "platform", "darwin"):
                with mock.patch.dict(
                    os.environ,
                    {
                        "MERGE_QUEUE_APP_ID": "6476349",
                        "MERGE_QUEUE_APP_KEYCHAIN_SERVICE": "thinksmart-merge-queue-app",
                        "MERGE_QUEUE_APP_KEYCHAIN_ACCOUNT": "6476349",
                    },
                ):
                    with mock.patch.object(gh_auth, "mint_github_app_installation_token", side_effect=fake_mint_kc):
                        with mock.patch.object(mq, "run_git", side_effect=fake_run_git_kc):
                            res = mq._push_linear_ff(str(root), "origin", "main", "a" * 40, base_sha="b" * 40)
            self.assertTrue(res["ok"])
            self.assertEqual(seen_kwargs[0]["keychain_service"], "thinksmart-merge-queue-app")
            self.assertEqual(seen_kwargs[0]["keychain_account"], "6476349")
            self.assertEqual(seen_kwargs[0]["private_key_path"], "")


if __name__ == "__main__":
    unittest.main()

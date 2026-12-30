#!/usr/bin/env python3
"""Behavior-driven integration tests for scripts/merge_queue.py against real bare git remotes."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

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
            "isolation": {"mode": "ro", "backend": "seatbelt"},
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
            if not k.startswith(("CADIO_BLIND_REVIEW_", "CADIO_MQ_"))
        }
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


if __name__ == "__main__":
    unittest.main()

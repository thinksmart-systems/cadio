#!/usr/bin/env python3
"""Behavior-driven tests for install-dev-cli.sh, verify-changed zero-work guards, quality_stamp.py, and 3-lane pre-push."""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPTS_DIR = ROOT / "scripts"
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import quality_stamp as qs  # noqa: E402

_vc_spec = importlib.util.spec_from_file_location("verify_changed", SCRIPTS_DIR / "verify-changed.py")
vc = importlib.util.module_from_spec(_vc_spec)
_vc_spec.loader.exec_module(vc)


def _git_env() -> dict[str, str]:
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("CADIO_PRE_PUSH_", "CADIO_QUALITY_", "CADIO_DEV_"))
    }
    for key in qs.GIT_ENV_OVERRIDES:
        env.pop(key, None)
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env["GIT_CONFIG_GLOBAL"] = "/dev/null"
    return env


def _git(repo: Path, *args: str) -> str:
    res = subprocess.run(["git", "-C", str(repo), *args], env=_git_env(), capture_output=True, text=True, check=True)
    return res.stdout.strip()


class InstallDevCliTests(unittest.TestCase):
    def test_install_dev_cli_installs_atomically_and_preserves_installed_cadio(self):
        with tempfile.TemporaryDirectory(prefix="cadio-dev-inst-") as tmp:
            tmp_path = Path(tmp)
            bin_dir = tmp_path / "bin"
            bin_dir.mkdir()
            installed_cadio = bin_dir / "cadio"
            installed_cadio.write_text("#!/bin/sh\necho 'cadio stable 0.1.0'\n", encoding="utf-8")
            installed_cadio.chmod(0o755)

            fake_src = tmp_path / "cadio-built"
            fake_src.write_text("#!/bin/sh\necho 'cadio 0.1.1-dev'\n", encoding="utf-8")
            fake_src.chmod(0o755)

            res = subprocess.run(
                ["bash", str(SCRIPTS_DIR / "install-dev-cli.sh"), "--binary", str(fake_src), "--bin-dir", str(bin_dir)],
                cwd=str(ROOT),
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertIn("Installed cadio-dev", res.stdout)
            dev_bin = bin_dir / "cadio-dev"
            prov = bin_dir / ".cadio-dev-provenance.json"
            self.assertTrue(dev_bin.is_file())
            self.assertTrue(prov.is_file())
            prov_data = json.loads(prov.read_text(encoding="utf-8"))
            self.assertEqual(prov_data["schema_version"], 1)
            self.assertEqual(prov_data["binary"], "cadio-dev")
            self.assertEqual(prov_data["version"], "cadio 0.1.1-dev")
            # Installed cadio left untouched.
            self.assertEqual(installed_cadio.read_text(encoding="utf-8"), "#!/bin/sh\necho 'cadio stable 0.1.0'\n")

            # Refuses symlink overwrite fail-closed.
            sym_dir = tmp_path / "sym-bin"
            sym_dir.mkdir()
            (sym_dir / "cadio-dev").symlink_to(installed_cadio)
            bad = subprocess.run(
                ["bash", str(SCRIPTS_DIR / "install-dev-cli.sh"), "--binary", str(fake_src), "--bin-dir", str(sym_dir)],
                cwd=str(ROOT),
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(bad.returncode, 0)
            self.assertIn("non-regular", bad.stderr)


class VerifyChangedZeroWorkTests(unittest.TestCase):
    def test_nextest_includes_no_tests_fail_and_parses_ansi_summaries(self):
        cmds = vc.build_test_command_args(["cargo"], has_nextest=True, scope_flags=["-p", "cadio-kernel"], affected=["cadio-kernel"])
        self.assertEqual(cmds[0][0], "nextest")
        self.assertIn("--no-tests=fail", cmds[0][1])

        ansi_nextest = "\x1b[32mSummary\x1b[0m [   0.520s] 42 tests run: 42 passed, 0 skipped\n"
        self.assertEqual(vc.parse_executed_test_count(ansi_nextest, "nextest"), (True, 42))
        self.assertEqual(vc.assert_non_zero_tests_executed("kernel", "nextest", ansi_nextest), 42)

        cargo_out = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured\ntest result: ok. 3 passed; 0 failed; 0 ignored; 0 measured\n"
        self.assertEqual(vc.parse_executed_test_count(cargo_out, "cargo-test"), (True, 15))

        with self.assertRaises(RuntimeError):
            vc.assert_non_zero_tests_executed("kernel", "nextest", "Summary [0.01s] 0 tests run: 0 passed")
        with self.assertRaises(RuntimeError):
            vc.assert_non_zero_tests_executed("kernel", "cargo-test", "test result: ok. 0 passed; 0 failed; 0 ignored;")
        with self.assertRaises(RuntimeError):
            vc.assert_zero_work_plan(["crates/cadio-orphan/src/lib.rs"], {"cadio-kernel": "crates/cadio-kernel"})


class QualityStampAndPrePushTests(unittest.TestCase):
    def setUp(self):
        clean = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("CADIO_PRE_PUSH_", "CADIO_QUALITY_", "CADIO_DEV_"))
        }
        patcher = mock.patch.dict(os.environ, clean, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)

    def _init_repo_with_hooks(self, tmp_path: Path) -> tuple[Path, Path, str]:
        bare = tmp_path / "origin.git"
        work = tmp_path / "work"
        subprocess.run(["git", "init", "--bare", "--initial-branch=main", str(bare)], env=_git_env(), check=True, capture_output=True)
        subprocess.run(["git", "clone", str(bare), str(work)], env=_git_env(), check=True, capture_output=True)
        _git(work, "config", "user.name", "Cadio Test")
        _git(work, "config", "user.email", "test@cadio.local")
        (work / ".githooks").mkdir()
        (work / "scripts").mkdir()
        (work / ".githooks" / "pre-push").write_text((ROOT / ".githooks" / "pre-push").read_text(encoding="utf-8"), encoding="utf-8")
        (work / ".githooks" / "pre-push").chmod(0o755)
        (work / "scripts" / "quality_stamp.py").write_text((SCRIPTS_DIR / "quality_stamp.py").read_text(encoding="utf-8"), encoding="utf-8")
        (work / "docs").mkdir()
        (work / "docs" / "note.md").write_text("hello\n", encoding="utf-8")
        (work / "docs" / "architecture.md").write_text("arch\n", encoding="utf-8")
        (work / "crates" / "cadio-kernel" / "src").mkdir(parents=True)
        (work / "crates" / "cadio-kernel" / "src" / "lib.rs").write_text("pub fn a() {}\n", encoding="utf-8")
        _git(work, "add", ".")
        _git(work, "commit", "-m", "initial")
        _git(work, "push", "-u", "origin", "main")
        return bare, work, _git(work, "rev-parse", "HEAD")

    def test_quality_stamp_lifecycle_and_fail_closed_checks(self):
        with tempfile.TemporaryDirectory(prefix="cadio-qs-") as tmp:
            _, work, head = self._init_repo_with_hooks(Path(tmp))
            snap = Path(tmp) / "snap.json"
            cap = qs.capture_start_snapshot(str(work), str(snap))
            self.assertTrue(cap["captured"])

            wrote = qs.write_quality_stamp(str(work), expected_snapshot_path=str(snap), now_epoch=1_700_000_000)
            self.assertTrue(wrote["written"])
            ok = qs.verify_quality_stamp(str(work), expected_head_sha=head, now_epoch=1_700_000_100)
            self.assertTrue(ok["ok"], ok)

            # Expired stamp fails closed.
            expired = qs.verify_quality_stamp(str(work), expected_head_sha=head, now_epoch=1_700_005_000)
            self.assertFalse(expired["ok"])
            self.assertIn("expired", expired["reason"])

            # Dirty tree fails closed.
            (work / "untracked.txt").write_text("dirty\n", encoding="utf-8")
            dirty = qs.verify_quality_stamp(str(work), expected_head_sha=head, now_epoch=1_700_000_100)
            self.assertFalse(dirty["ok"])
            (work / "untracked.txt").unlink()

            # Mutating HEAD after startup snapshot prevents writing stamp.
            (work / "docs" / "note.md").write_text("changed\n", encoding="utf-8")
            _git(work, "add", ".")
            _git(work, "commit", "-m", "advance head")
            mismatch = qs.write_quality_stamp(str(work), expected_snapshot_path=str(snap))
            self.assertFalse(mismatch["written"])

    def test_pre_push_three_lane_routing_and_stamp_reuse(self):
        with tempfile.TemporaryDirectory(prefix="cadio-prepush-") as tmp:
            tmp_path = Path(tmp)
            _, work, base = self._init_repo_with_hooks(tmp_path)
            marker = tmp_path / "lane.log"
            base_env = {
                **_git_env(),
                "CADIO_PRE_PUSH_LANE1_CMD": f'echo lane1 >> "{marker}"',
                "CADIO_PRE_PUSH_LANE2_CMD": f'echo lane2 >> "{marker}"',
                "CADIO_PRE_PUSH_LANE3_CMD": f'echo lane3 >> "{marker}"',
            }

            def run_hook(stdin_line: str) -> subprocess.CompletedProcess[str]:
                return subprocess.run(
                    [str(work / ".githooks" / "pre-push"), "origin"],
                    cwd=str(work),
                    env=base_env,
                    input=stdin_line,
                    capture_output=True,
                    text=True,
                    check=True,
                )

            # Delete-only push skips cleanly.
            del_res = run_hook(f"(delete) {'0'*40} refs/heads/old {base}\n")
            self.assertIn("delete-only push", del_res.stdout)

            # Lane 1: non-embedded doc only.
            (work / "docs" / "note.md").write_text("doc edit\n", encoding="utf-8")
            _git(work, "add", ".")
            _git(work, "commit", "-m", "doc edit")
            doc_sha = _git(work, "rev-parse", "HEAD")
            l1 = run_hook(f"refs/heads/main {doc_sha} refs/heads/main {base}\n")
            self.assertIn("Lane 1", l1.stdout)

            # Lane 2: non-Rust script change.
            (work / "scripts" / "helper.py").write_text("print('hi')\n", encoding="utf-8")
            _git(work, "add", ".")
            _git(work, "commit", "-m", "script edit")
            scr_sha = _git(work, "rev-parse", "HEAD")
            l2 = run_hook(f"refs/heads/main {scr_sha} refs/heads/main {doc_sha}\n")
            self.assertIn("Lane 2", l2.stdout)

            # Lane 3: embedded crate doc (docs/architecture.md) MUST fail closed to Lane 3, and stamp reuse works on 2nd push!
            (work / "docs" / "architecture.md").write_text("arch v2\n", encoding="utf-8")
            _git(work, "add", ".")
            _git(work, "commit", "-m", "embedded doc edit")
            emb_sha = _git(work, "rev-parse", "HEAD")
            l3_first = run_hook(f"refs/heads/main {emb_sha} refs/heads/main {scr_sha}\n")
            self.assertIn("Lane 3", l3_first.stdout)

            l3_second = run_hook(f"refs/heads/main {emb_sha} refs/heads/main {scr_sha}\n")
            self.assertIn("reusing verified quality stamp", l3_second.stdout)
            self.assertEqual(marker.read_text(encoding="utf-8").splitlines(), ["lane1", "lane2", "lane3"])

            # Non-HEAD branch push MUST validate the actual pushed commit in an isolated worktree (never checked-out HEAD)!
            _git(work, "checkout", "-b", "feat/other-rust", emb_sha)
            (work / "crates" / "cadio-kernel" / "src" / "lib.rs").write_text("pub fn a() { /* v2 */ }\n", encoding="utf-8")
            _git(work, "add", ".")
            _git(work, "commit", "-m", "rust change on non-HEAD branch")
            pushed_non_head_sha = _git(work, "rev-parse", "HEAD")
            _git(work, "checkout", "main")  # HEAD is still emb_sha (which has a valid stamp!)

            checked_sha_file = tmp_path / "checked-sha.txt"
            non_head_env = {
                **base_env,
                "CADIO_PRE_PUSH_LANE3_CMD": f'git rev-parse HEAD > "{checked_sha_file}"',
            }
            non_head_res = subprocess.run(
                [str(work / ".githooks" / "pre-push"), "origin"],
                cwd=str(work),
                env=non_head_env,
                input=f"refs/heads/feat/other-rust {pushed_non_head_sha} refs/heads/feat/other-rust {emb_sha}\n",
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertIn("isolated worktree", non_head_res.stdout)
            self.assertEqual(checked_sha_file.read_text(encoding="utf-8").strip(), pushed_non_head_sha)
            # No leaked temporary worktrees remain.
            wt_list = _git(work, "worktree", "list", "--porcelain").splitlines()
            wt_paths = [os.path.realpath(line[len("worktree "):]) for line in wt_list if line.startswith("worktree ")]
            self.assertEqual(wt_paths, [os.path.realpath(work)])

            # Dirty worktree while pushing HEAD MUST validate the committed tree in an isolated worktree (never dirty edits)!
            (work / "docs" / "architecture.md").write_text("dirty-uncommitted\n", encoding="utf-8")
            observed_content_file = tmp_path / "dirty-observed.txt"
            dirty_env = {
                **base_env,
                "CADIO_PRE_PUSH_LANE3_CMD": f'cat docs/architecture.md > "{observed_content_file}"',
            }
            dirty_res = subprocess.run(
                [str(work / ".githooks" / "pre-push"), "origin"],
                cwd=str(work),
                env=dirty_env,
                input=f"refs/heads/main {emb_sha} refs/heads/main {scr_sha}\n",
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertIn("isolated worktree", dirty_res.stdout)
            self.assertEqual(observed_content_file.read_text(encoding="utf-8").strip(), "arch v2")
            wt_list_after = _git(work, "worktree", "list", "--porcelain").splitlines()
            wt_paths_after = [os.path.realpath(line[len("worktree "):]) for line in wt_list_after if line.startswith("worktree ")]
            self.assertEqual(wt_paths_after, [os.path.realpath(work)])

            # Clean tree again: pushing HEAD against an older remote base MUST pass that exact remote base
            # to Lane 3 verification and NOT reuse a stamp from a different base!
            _git(work, "checkout", "--", "docs/architecture.md")
            seen_base_file = tmp_path / "seen-base.txt"
            older_base_env = {
                **base_env,
                "CADIO_PRE_PUSH_LANE3_CMD": f'printf "%s" "$CADIO_PRE_PUSH_VERIFY_BASE" > "{seen_base_file}"',
            }
            older_res = subprocess.run(
                [str(work / ".githooks" / "pre-push"), "secondary"],
                cwd=str(work),
                env=older_base_env,
                input=f"refs/heads/main {emb_sha} refs/heads/main {base}\n",
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertNotIn("reusing verified quality stamp", older_res.stdout)
            self.assertEqual(seen_base_file.read_text(encoding="utf-8"), base)


if __name__ == "__main__":
    unittest.main()

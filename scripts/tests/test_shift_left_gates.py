#!/usr/bin/env python3
"""Behavior-driven unit and subprocess tests for scripts/diff_mutants.py and scripts/abba_bench.py."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import abba_bench as ab  # noqa: E402
import diff_mutants as dm  # noqa: E402


def _git_env() -> dict[str, str]:
    env = dm.clean_git_env(os.environ)
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env["GIT_CONFIG_GLOBAL"] = "/dev/null"
    return env


def _git(repo: Path, *args: str) -> str:
    res = subprocess.run(["git", "-C", str(repo), *args], env=_git_env(), capture_output=True, text=True, check=True)
    return res.stdout.strip()


def _make_rust_repo(tmp: Path) -> tuple[Path, str]:
    repo = tmp / "rust-repo"
    (repo / "crates" / "cadio-kernel" / "src").mkdir(parents=True)
    (repo / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/cadio-kernel"]\n', encoding="utf-8")
    (repo / "crates" / "cadio-kernel" / "Cargo.toml").write_text(
        '[package]\nname = "cadio-kernel"\nversion = "0.1.0"\nedition = "2024"\n', encoding="utf-8"
    )
    (repo / "crates" / "cadio-kernel" / "src" / "lib.rs").write_text("pub fn add(a: i32, b: i32) -> i32 { a + b }\n", encoding="utf-8")
    _git(repo, "init", "--initial-branch=main")
    _git(repo, "config", "user.name", "Cadio Test")
    _git(repo, "config", "user.email", "test@cadio.local")
    _git(repo, "add", ".")
    _git(repo, "commit", "-m", "initial")
    return repo, _git(repo, "rev-parse", "HEAD")


class DiffMutantsTests(unittest.TestCase):
    def test_skips_non_production_rust_changes_cleanly(self):
        with tempfile.TemporaryDirectory(prefix="cadio-dm-skip-") as tmp:
            repo, base = _make_rust_repo(Path(tmp))
            (repo / "README.md").write_text("docs only\n", encoding="utf-8")
            _git(repo, "add", ".")
            _git(repo, "commit", "-m", "docs")
            receipt = dm.run_diff_mutants(repo=str(repo), base=base, head="HEAD")
            self.assertTrue(receipt["ok"])
            self.assertEqual(receipt["status"], "skipped")

    def test_mock_mutants_pass_and_missed_mutant_fail_closed(self):
        with tempfile.TemporaryDirectory(prefix="cadio-dm-run-") as tmp:
            tmp_path = Path(tmp)
            repo, base = _make_rust_repo(tmp_path)
            (repo / "crates" / "cadio-kernel" / "src" / "lib.rs").write_text(
                "pub fn add(a: i32, b: i32) -> i32 { a.saturating_add(b) }\n", encoding="utf-8"
            )
            _git(repo, "add", ".")
            _git(repo, "commit", "-m", "change kernel")

            mock_ok = tmp_path / "mock-mutants-ok"
            mock_ok.write_text(
                f"#!{sys.executable}\n"
                "import json, pathlib, sys\n"
                "out = pathlib.Path(sys.argv[sys.argv.index('--output') + 1]) / 'mutants.out'\n"
                "out.mkdir(parents=True, exist_ok=True)\n"
                "(out / 'outcomes.json').write_text(json.dumps({'outcomes': [{'summary': 'CaughtMutant'}]}))\n",
                encoding="utf-8",
            )
            mock_ok.chmod(0o755)

            receipt_file = tmp_path / "mutants-receipt.json"
            ok_res = dm.run_diff_mutants(
                repo=str(repo), base=base, head="HEAD", mutants_bin=str(mock_ok), receipt_out=str(receipt_file)
            )
            self.assertTrue(ok_res["ok"], ok_res)
            self.assertEqual(ok_res["runs"][0]["counts"]["caught"], 1)
            self.assertTrue(receipt_file.exists())

            mock_miss = tmp_path / "mock-mutants-miss"
            mock_miss.write_text(
                f"#!{sys.executable}\n"
                "import json, pathlib, sys\n"
                "out = pathlib.Path(sys.argv[sys.argv.index('--output') + 1]) / 'mutants.out'\n"
                "out.mkdir(parents=True, exist_ok=True)\n"
                "(out / 'outcomes.json').write_text(json.dumps({'outcomes': [{'summary': 'MissedMutant'}]}))\n"
                "sys.exit(2)\n",
                encoding="utf-8",
            )
            mock_miss.chmod(0o755)
            miss_res = dm.run_diff_mutants(repo=str(repo), base=base, head="HEAD", mutants_bin=str(mock_miss))
            self.assertFalse(miss_res["ok"])
            self.assertEqual(miss_res["runs"][0]["status"], "missed_mutants")

            # Missing outcomes.json (noop exit 0) MUST fail closed!
            mock_noop = tmp_path / "mock-mutants-noop"
            mock_noop.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            mock_noop.chmod(0o755)
            noop_res = dm.run_diff_mutants(repo=str(repo), base=base, head="HEAD", mutants_bin=str(mock_noop))
            self.assertFalse(noop_res["ok"])
            self.assertEqual(noop_res["runs"][0]["status"], "missing_or_invalid_outcomes")

            # 100% unviable mutants MUST fail closed even with high allow_unviable_ratio!
            mock_unviable = tmp_path / "mock-mutants-unviable"
            mock_unviable.write_text(
                f"#!{sys.executable}\n"
                "import json, pathlib, sys\n"
                "out = pathlib.Path(sys.argv[sys.argv.index('--output') + 1]) / 'mutants.out'\n"
                "out.mkdir(parents=True, exist_ok=True)\n"
                "(out / 'outcomes.json').write_text(json.dumps({'outcomes': [{'summary': 'Unviable'}]}))\n",
                encoding="utf-8",
            )
            mock_unviable.chmod(0o755)
            unv_res = dm.run_diff_mutants(
                repo=str(repo), base=base, head="HEAD", mutants_bin=str(mock_unviable), allow_unviable_ratio=1.0
            )
            self.assertFalse(unv_res["ok"])
            self.assertEqual(unv_res["runs"][0]["status"], "all_unviable")

    def test_noprefix_config_standalone_relative_diff_cargo_args_and_clean_tree_guard(self):
        with tempfile.TemporaryDirectory(prefix="cadio-dm-hard-") as tmp:
            tmp_path = Path(tmp)
            repo, base = _make_rust_repo(tmp_path)
            _git(repo, "config", "diff.noprefix", "true")
            (repo / "tools" / "cadio-installer" / "src").mkdir(parents=True)
            (repo / "tools" / "cadio-installer" / "Cargo.toml").write_text(
                '[package]\nname = "cadio-installer"\nversion = "0.1.0"\nedition = "2024"\n', encoding="utf-8"
            )
            (repo / "tools" / "cadio-installer" / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
            _git(repo, "add", ".")
            _git(repo, "commit", "-m", "add standalone installer")

            captured_file = tmp_path / "captured.json"
            mock_inspect = tmp_path / "mock-mutants-inspect"
            mock_inspect.write_text(
                f"#!{sys.executable}\n"
                "import json, pathlib, sys\n"
                "diff_path = pathlib.Path(sys.argv[sys.argv.index('--in-diff') + 1])\n"
                "out = pathlib.Path(sys.argv[sys.argv.index('--output') + 1]) / 'mutants.out'\n"
                "out.mkdir(parents=True, exist_ok=True)\n"
                "(out / 'outcomes.json').write_text(json.dumps({'outcomes': [{'summary': 'CaughtMutant'}]}))\n"
                f"pathlib.Path({str(captured_file)!r}).write_text(json.dumps({{'argv': sys.argv[1:], 'diff': diff_path.read_text(encoding='utf-8')}}))\n",
                encoding="utf-8",
            )
            mock_inspect.chmod(0o755)

            res = dm.run_diff_mutants(repo=str(repo), base=base, head="HEAD", mutants_bin=str(mock_inspect))
            self.assertTrue(res["ok"], res)
            captured = json.loads(captured_file.read_text(encoding="utf-8"))
            self.assertIn("--cargo-arg=--offline", captured["argv"])
            self.assertIn("--cargo-arg=--locked", captured["argv"])
            self.assertNotIn("--", captured["argv"])
            # Relative standalone diff starts with a/src/main.rs b/src/main.rs despite diff.noprefix=true!
            self.assertIn("diff --git a/src/main.rs b/src/main.rs", captured["diff"])

            # Dirty tree fails closed.
            (repo / "dirty.txt").write_text("dirty\n", encoding="utf-8")
            dirty_res = dm.run_diff_mutants(repo=str(repo), base=base, head="HEAD", mutants_bin=str(mock_inspect))
            self.assertFalse(dirty_res["ok"])
            self.assertEqual(dirty_res["status"], "dirty_worktree")
            (repo / "dirty.txt").unlink()

            # Checked-out HEAD != --head fails closed.
            _git(repo, "checkout", base)
            head_mismatch = dm.run_diff_mutants(repo=str(repo), base=base, head="main", mutants_bin=str(mock_inspect))
            self.assertFalse(head_mismatch["ok"])
            self.assertEqual(head_mismatch["status"], "head_mismatch")


class AbbaBenchTests(unittest.TestCase):
    def test_parse_peak_rss_macos_and_linux(self):
        mac = "        0.12 real         0.08 user         0.02 sys\n  24576000  maximum resident set size\n"
        self.assertEqual(ab.parse_peak_rss_bytes(mac, "darwin"), 24576000)
        linux = "\tUser time (seconds): 0.05\n\tMaximum resident set size (kbytes): 10240\n"
        self.assertEqual(ab.parse_peak_rss_bytes(linux, "linux"), 10240 * 1024)
        self.assertIsNone(ab.parse_peak_rss_bytes("no stats here", "darwin"))

    def test_interleaved_abba_cancels_linear_thermal_drift(self):
        with tempfile.TemporaryDirectory(prefix="cadio-abba-drift-") as tmp:
            runner = Path(tmp) / "drift_runner.py"
            # Linear thermal drift (+10ms per slot index) with identical A/B workload cancels out in ABBA!
            runner.write_text(
                "import json, sys\n"
                "pair = int(sys.argv[sys.argv.index('--pair') + 1])\n"
                "slot = int(sys.argv[sys.argv.index('--slot') + 1])\n"
                "step = max(0, pair) * 4 + slot\n"
                "print(json.dumps({'exit_code': 0, 'wall_ms': 100.0 + step * 10.0, 'peak_rss_bytes': 10_000_000}))\n",
                encoding="utf-8",
            )
            receipt_out = Path(tmp) / "abba.json"
            res = ab.run_abba_bench(
                base_cmd="base", head_cmd="head", pairs=3, warmup=1, runner=str(runner), receipt_out=str(receipt_out)
            )
            self.assertTrue(res["ok"], res)
            self.assertEqual(res["summary"]["median_latency_delta_pct"], 0.0)
            self.assertEqual(res["summary"]["median_rss_delta_pct"], 0.0)
            self.assertTrue(receipt_out.exists())

    def test_combined_latency_and_rss_regression_reports_both_reasons(self):
        samples = []
        for p in range(2):
            samples.extend([
                {"arm": "A", "pair": p, "slot": 0, "exit_code": 0, "wall_ms": 100.0, "peak_rss_bytes": 10_000_000, "error": None},
                {"arm": "B", "pair": p, "slot": 1, "exit_code": 0, "wall_ms": 130.0, "peak_rss_bytes": 13_000_000, "error": None},
                {"arm": "B", "pair": p, "slot": 2, "exit_code": 0, "wall_ms": 130.0, "peak_rss_bytes": 13_000_000, "error": None},
                {"arm": "A", "pair": p, "slot": 3, "exit_code": 0, "wall_ms": 100.0, "peak_rss_bytes": 10_000_000, "error": None},
            ])
        ev = ab.evaluate_abba_samples(samples, pairs=2, max_latency_regression_pct=10.0, max_rss_regression_pct=15.0)
        self.assertFalse(ev["ok"])
        self.assertEqual(len(ev["reasons"]), 2)

        # Boolean wall_ms / peak_rss_bytes MUST NOT be accepted as 1ms / 1 byte.
        bool_samples = [dict(s) for s in samples[:4]]
        bool_samples[0]["wall_ms"] = True
        bool_ev = ab.evaluate_abba_samples(bool_samples, pairs=1)
        self.assertFalse(bool_ev["ok"])
        self.assertIn("invalid wall_ms", bool_ev["reasons"][0])

    def test_real_usr_bin_time_and_timeout_reaping(self):
        if not os.access("/usr/bin/time", os.X_OK):
            self.skipTest("/usr/bin/time unavailable")
        cmd = f"{sys.executable} -c 'sum(range(5000))'"
        res = ab.run_abba_bench(
            base_cmd=cmd,
            head_cmd=cmd,
            pairs=1,
            warmup=0,
            max_latency_regression_pct=200.0,
            max_rss_regression_pct=200.0,
        )
        self.assertTrue(res["ok"], res)
        self.assertEqual(len(res["samples"]), 4)
        for sample in res["samples"]:
            self.assertGreater(sample["peak_rss_bytes"], 0)

        timeout_res = ab.run_abba_bench(
            base_cmd=f"{sys.executable} -c 'import time; time.sleep(5)'",
            head_cmd="true",
            pairs=1,
            warmup=0,
            timeout_ms=150,
        )
        self.assertFalse(timeout_res["ok"])
        self.assertIn("timed out", timeout_res["reasons"][0])


if __name__ == "__main__":
    unittest.main()

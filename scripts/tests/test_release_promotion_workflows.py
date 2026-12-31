#!/usr/bin/env python3
"""Offline unit tests for Cadio's release, debounce, CI hardening, and daily eval-promote workflows."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
DEBOUNCE_CLI = REPO_ROOT / "scripts" / "check_beta_debounce.py"
SCORECARD_CLI = REPO_ROOT / "scripts" / "run_eval_scorecard.py"
WORKFLOW_CI = REPO_ROOT / ".github" / "workflows" / "ci.yml"
WORKFLOW_BETA = REPO_ROOT / ".github" / "workflows" / "release-beta.yml"
WORKFLOW_BUILD = REPO_ROOT / ".github" / "workflows" / "_release-build.yml"
WORKFLOW_RELEASE = REPO_ROOT / ".github" / "workflows" / "release.yml"
WORKFLOW_PROMOTE = REPO_ROOT / ".github" / "workflows" / "promote-stable.yml"
WORKFLOW_DAILY = REPO_ROOT / ".github" / "workflows" / "daily-eval-promote.yml"
JUSTFILE = REPO_ROOT / "justfile"

CLEAN_ENV = {
    k: v
    for k, v in os.environ.items()
    if not k.startswith(("GIT_", "CADIO_EVAL_", "OPENAI_")) and k != "CANDIDATE_SHA"
}


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


debounce = _load("cadio_check_beta_debounce", DEBOUNCE_CLI)


def _git(repo: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", "-C", str(repo), "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args],
        env={**CLEAN_ENV, "HOME": str(repo), "GIT_CONFIG_NOSYSTEM": "1"},
        capture_output=True,
        text=True,
        check=True,
    )
    return proc.stdout.strip()


def _init_repo(root: Path) -> Path:
    repo = root / "repo"
    repo.mkdir()
    _git(repo, "init", "-q", "-b", "main")
    _git(repo, "config", "user.email", "test@cadio.local")
    _git(repo, "config", "user.name", "Cadio Test")
    src = repo / "crates" / "cadio-kernel" / "src"
    src.mkdir(parents=True)
    (src / "lib.rs").write_text("pub fn kernel() {}\n", encoding="utf-8")
    _git(repo, "add", ".")
    _git(repo, "commit", "-qm", "initial")
    return repo


def _commit_file(repo: Path, rel_path: str, content: str, message: str) -> str:
    full = repo / rel_path
    full.parent.mkdir(parents=True, exist_ok=True)
    full.write_text(content, encoding="utf-8")
    _git(repo, "add", rel_path)
    _git(repo, "commit", "-qm", message)
    return _git(repo, "rev-parse", "HEAD")


class ReleasePromotionWorkflowsTest(unittest.TestCase):
    def _assert_valid_workflow(self, path: Path) -> str:
        text = path.read_text(encoding="utf-8")
        self.assertNotIn("\t", text, f"{path.name} must not contain tabs")
        self.assertRegex(text, r"(?m)^name:\s+\S+")
        self.assertRegex(text, r"(?m)^on:\s*$")
        self.assertRegex(text, r"(?m)^jobs:\s*$")
        for idx, line in enumerate(text.splitlines(), start=1):
            self.assertNotRegex(
                line,
                r"\$\{\{\s*github\.event\.(?:issue|pull_request|comment|head_commit)\.(?:title|body|message)",
                f"{path.name}:{idx} unsafe event interpolation",
            )
        return text

    def test_release_beta_uses_hourly_non_cancelling_debounce_and_contiguous_patch_loop(self):
        beta = self._assert_valid_workflow(WORKFLOW_BETA)
        build = self._assert_valid_workflow(WORKFLOW_BUILD)

        # Must NOT trigger on push: main (debounced hourly schedule + workflow_dispatch only).
        self.assertNotRegex(beta, r"(?m)^\s{2}push:\s*$")
        self.assertRegex(beta, r"(?m)^\s{2}schedule:\s*$")
        self.assertRegex(beta, r"""cron:\s*["']0 \* \* \* \*["']""")
        self.assertRegex(beta, r"(?m)^\s{2}workflow_dispatch:\s*$")

        # Non-cancelling concurrency in release-beta and _release-build.
        self.assertRegex(beta, r"(?m)^concurrency:\n\s+group:\s*release-beta\n\s+cancel-in-progress:\s*false\s*$")
        self.assertNotRegex(beta, r"(?m)^\s*cancel-in-progress:\s*(?:true|\$\{\{)")
        self.assertRegex(
            build,
            r"(?m)^\s+concurrency:\n\s+group:\s*release-build-\$\{\{\s*inputs\.channel\s*\}\}-aarch64-apple-darwin\n\s+cancel-in-progress:\s*false\s*$",
        )
        self.assertRegex(
            build,
            r"(?m)^\s+concurrency:\n\s+group:\s*release-publish\n\s+cancel-in-progress:\s*false\s*$",
        )
        self.assertNotRegex(build, r"(?m)^\s*cancel-in-progress:\s*(?:true|\$\{\{)")
        self.assertIn("secrets.RELEASE_PUBLISH_TOKEN", build)
        self.assertIn("GH_TOKEN: ${{ github.token }}", build)
        self.assertIn("fetch-tags: true", build)
        self.assertIn("uses: actions/create-github-app-token@v3", build)
        self.assertIn("if: ${{ inputs.should_publish && vars.MERGE_QUEUE_APP_ID != '' }}", build)
        self.assertIn("app-id: ${{ vars.MERGE_QUEUE_APP_ID }}", build)
        self.assertIn("private-key: ${{ secrets.MERGE_QUEUE_APP_PRIVATE_KEY }}", build)
        self.assertIn("permission-contents: write", build)
        self.assertIn("permission-workflows: write", build)
        self.assertIn("RELEASE_PUBLISH_TOKEN: ${{ steps.release_app_token.outputs.token || secrets.RELEASE_PUBLISH_TOKEN }}", build)

        # Early no-op guard invokes check_beta_debounce.py and gates release job on should_build == 'true'.
        self.assertIn("python3 scripts/check_beta_debounce.py", beta)
        self.assertRegex(beta, r"should_build:\s*\$\{\{\s*steps\.debounce\.outputs\.should_build\s*\}\}")
        self.assertRegex(
            beta,
            r"release:\n\s+needs:\s*\[prepare\]\n\s+if:\s*\$\{\{\s*needs\.prepare\.outputs\.should_build == 'true'\s*\}\}",
        )

    def test_promote_stable_supports_workflow_call_and_exact_sha_eval_receipt(self):
        promote = self._assert_valid_workflow(WORKFLOW_PROMOTE)
        self.assertRegex(promote, r"(?m)^\s{2}workflow_dispatch:\s*$")
        self.assertRegex(promote, r"(?m)^\s{2}workflow_call:\s*$")
        self.assertIn("eval_receipt_artifact:", promote)
        self.assertIn("eval_receipt_release_asset:", promote)
        self.assertIn("eval_receipt_sha256:", promote)
        self.assertIn("require_eval_receipt:", promote)
        # Both workflow_dispatch and workflow_call must expose eval_receipt_release_asset and eval_receipt_sha256.
        self.assertEqual(promote.count("eval_receipt_release_asset:"), 2)
        self.assertEqual(promote.count("eval_receipt_sha256:"), 2)
        self.assertIn("actions: read", promote)
        self.assertIn("group: release-publish", promote)
        self.assertIn("cancel-in-progress: false", promote)
        self.assertIn("^eval-receipt-[0-9a-f]{40}\\.json$", promote)
        self.assertIn('expected_asset="eval-receipt-${beta_sha}.json"', promote)
        self.assertIn("gh release download beta --repo \"$GITHUB_REPOSITORY\"", promote)
        self.assertIn("^[0-9a-f]{64}$", promote)
        self.assertIn("actions/workflows/ci.yml/runs?head_sha=${beta_sha}&event=push", promote)
        self.assertIn('.head_branch == "main"', promote)
        self.assertIn("specify at most one Eval Receipt source", promote)
        self.assertIn("python3 scripts/run_eval_scorecard.py verify-receipt", promote)
        self.assertIn('--expected-sha "$beta_sha"', promote)
        self.assertIn('--expected-beta-version "$beta_ver"', promote)
        self.assertIn("secrets.RELEASE_PUBLISH_TOKEN", promote)
        self.assertIn("GH_TOKEN: ${{ github.token }}", promote)
        self.assertIn("uses: actions/create-github-app-token@v3", promote)
        self.assertIn("if: ${{ inputs.dry_run != true && vars.MERGE_QUEUE_APP_ID != '' }}", promote)
        self.assertIn("app-id: ${{ vars.MERGE_QUEUE_APP_ID }}", promote)
        self.assertIn("private-key: ${{ secrets.MERGE_QUEUE_APP_PRIVATE_KEY }}", promote)
        self.assertIn("permission-contents: write", promote)
        self.assertIn("permission-workflows: write", promote)
        self.assertIn("RELEASE_PUBLISH_TOKEN: ${{ steps.release_app_token.outputs.token || secrets.RELEASE_PUBLISH_TOKEN }}", promote)
        # Least-privilege scoping: actions/checkout must NOT receive RELEASE_PUBLISH_TOKEN.
        checkout_block = promote.split("actions/checkout@v7", 1)[1].split("- name:", 1)[0]
        self.assertNotIn("RELEASE_PUBLISH_TOKEN", checkout_block)
        # Tag creation uses GitHub Git Data API (POST /git/tags + POST /git/refs) with default-token-first fallback.
        self.assertIn("create_stable_tag()", promote)
        self.assertIn('/git/tags" --method POST', promote)
        self.assertIn('/git/refs" --method POST', promote)
        self.assertIn("HAS_RELEASE_PUBLISH_TOKEN", promote)
        # Emergency release.yml skips both automated beta prerelease tags and promoted Stable tags.
        release = self._assert_valid_workflow(WORKFLOW_RELEASE)
        self.assertIn('if "-beta." in ref_name:', release)
        self.assertIn("Cadio {ref_name} (promoted from ", release)
        self.assertRegex(release, r"release:\n\s+needs:\s*prepare\n\s+if:\s*\$\{\{\s*needs\.prepare\.outputs\.should_build == 'true'\s*\}\}")

    def test_daily_eval_promote_enforces_noop_cross_os_ci_exact_sha_and_handoff(self):
        daily = self._assert_valid_workflow(WORKFLOW_DAILY)
        # Daily schedule cron is commented out (local Mac/Mac-mini launchd runs scripts/run_local_daily_eval.py),
        # while workflow_dispatch remains active for manual/dry-run cloud runs.
        self.assertNotRegex(daily, r"(?m)^\s{2}schedule:\s*$")
        self.assertRegex(daily, r"(?m)^\s{2}#\s*schedule:\s*$")
        self.assertIn("scripts/run_local_daily_eval.py", daily)
        self.assertRegex(daily, r"(?m)^\s{2}workflow_dispatch:\s*$")
        self.assertRegex(daily, r"dry_run:[\s\S]*?default:\s*true")
        self.assertIn("group: daily-eval-promote", daily)
        self.assertIn("cancel-in-progress: false", daily)

        # No-op short-circuit on candidate_sha == stable_sha.
        self.assertIn('[ "$candidate_sha" = "$stable_sha" ]', daily)
        self.assertIn("should_eval=false", daily)

        # Fail-closed cross-OS push CI verification on main.
        self.assertIn("actions/workflows/ci.yml/runs?head_sha=${candidate_sha}&event=push", daily)
        self.assertIn('.head_branch == "main"', daily)
        self.assertIn('if [ "$ci_green" != "true" ]; then', daily)

        # Exact-SHA signed archive download & verification + baseline verification.
        self.assertIn('if [ "$actual_sha" != "$EVAL_ASSET_SHA256" ]; then', daily)
        self.assertIn("codesign --verify --deep --strict", daily)
        self.assertIn('.workflow_run.head_branch == "main"', daily)
        self.assertIn("python3 scripts/run_eval_scorecard.py verify-receipt", daily)
        self.assertIn("python3 scripts/run_eval_scorecard.py next-version", daily)
        self.assertIn("name: eval-receipt-${{ needs.prepare.outputs.candidate_sha }}", daily)
        self.assertIn("name: eval-regression-candidates-${{ needs.prepare.outputs.candidate_sha }}", daily)

        # Dry-run MUST take precedence over CADIO_EVAL_RUNNER, and live/offline runs fail closed if blend_lab is missing.
        self.assertLess(
            daily.index('if [ "$DRY_RUN" = "true" ]; then'),
            daily.index('elif [ -n "${CADIO_EVAL_RUNNER:-}" ]; then'),
        )
        self.assertIn("exact-SHA blend_lab binary missing or non-executable", daily)
        self.assertIn("CADIO_EVAL_MODEL: ${{ vars.CADIO_EVAL_MODEL || 'gpt-5.4' }}", daily)
        # Self-hosted runner support + fail-closed main/event safety guard BEFORE checkout + Alan /mnt/llm vars.
        self.assertIn("""runs-on: ${{ fromJSON(vars.CADIO_EVAL_RUNS_ON || '["macos-latest"]') }}""", daily)
        eval_section = daily.split("\n  eval:\n", 1)[1]
        self.assertLess(
            eval_section.index('if [ "$REF_NAME" != "refs/heads/main" ]; then'),
            eval_section.index("actions/checkout@v7"),
        )
        self.assertIn('if [ "$EVENT_NAME" != "schedule" ] && [ "$EVENT_NAME" != "workflow_dispatch" ]; then', eval_section)
        self.assertIn("CADIO_EVAL_ALAN_ACCOUNT: ${{ vars.CADIO_EVAL_ALAN_ACCOUNT }}", daily)
        self.assertIn("ALAN_AP_SOCKET: ${{ vars.ALAN_AP_SOCKET }}", daily)
        self.assertIn("CADIO_EVAL_REASONING_EFFORT: ${{ vars.CADIO_EVAL_REASONING_EFFORT }}", daily)
        self.assertIn('[ -n "${CADIO_EVAL_ALAN_ACCOUNT:-}" ]', daily)
        self.assertIn('elif [ "$RUNNER_OS" = "Linux" ]; then', daily)

        # Real publication handoff requires passing Eval receipt and dry_run != true;
        # dry runs exercise promote-stable.yml via a separate non-publishing job.
        self.assertRegex(
            daily,
            r"promote:\n\s+name:.*\n\s+needs:\s*\[prepare, eval\]\n\s+if:\s*\$\{\{\s*needs\.prepare\.outputs\.should_eval == 'true' && needs\.prepare\.outputs\.dry_run != 'true' && needs\.eval\.outputs\.passed == 'true'\s*\}\}\n\s+uses:\s*\.\/\.github\/workflows\/promote-stable\.yml",
        )
        self.assertIn("require_eval_receipt: true", daily)
        self.assertRegex(
            daily,
            r"promote-dry-run:\n\s+name:.*\n\s+needs:\s*\[prepare, eval\]\n\s+if:\s*\$\{\{\s*needs\.prepare\.outputs\.should_eval == 'true' && needs\.prepare\.outputs\.dry_run == 'true'\s*\}\}\n\s+uses:\s*\.\/\.github\/workflows\/promote-stable\.yml[\s\S]*?dry_run:\s*true\n\s+require_eval_receipt:\s*false",
        )

    def test_ci_yml_preserves_required_check_name_and_enforces_zero_work_and_fail_closed_push_diff(self):
        ci = self._assert_valid_workflow(WORKFLOW_CI)
        self.assertIn("NEXTEST_NO_TESTS: fail", ci)
        self.assertIn("--no-tests=fail", ci)
        self.assertIn("zero-work guard: core/DSL doctests executed 0 tests", ci)
        self.assertIn("git merge-base --is-ancestor", ci)
        self.assertIn("fail_closed_all", ci)
        # Preserve the GitHub ruleset required check name verbatim!
        self.assertRegex(ci, r"(?m)^\s{2}required:\n\s{4}name:\s*CI required\s*$")
        # Engine-A blind-review and merge-queue tests run in fast-gate without bubblewrap/AppArmor hacks.
        self.assertIn("python3 -B -m unittest -v scripts/tests/test_blind_review.py scripts/tests/test_merge_queue.py", ci)
        self.assertNotIn("bubblewrap", ci)
        self.assertNotIn("CADIO_REQUIRE_BWRAP_TEST", ci)

    def test_justfile_exposes_e2e_and_eval_recipes(self):
        text = JUSTFILE.read_text(encoding="utf-8")
        self.assertRegex(
            text,
            r'(?m)^\[positional-arguments\]\ne2e \*args:\n\s+@exec python3 scripts/run_golden_e2e\.py "\$@"',
        )
        self.assertRegex(
            text,
            r'(?m)^\[positional-arguments\]\neval \*args:\n\s+@exec python3 scripts/run_eval_scorecard\.py "\$@"',
        )

    def test_beta_debounce_path_classification_and_repo_behavior(self):
        # Ignored non-packaged paths
        self.assertTrue(debounce.is_ignored_beta_path("docs/architecture.md"))
        self.assertTrue(debounce.is_ignored_beta_path("openspec/changes/x/tasks.md"))
        self.assertTrue(debounce.is_ignored_beta_path("website/src/index.ts"))
        self.assertTrue(debounce.is_ignored_beta_path("README.md"))
        self.assertTrue(debounce.is_ignored_beta_path(".github/workflows/ci.yml"))
        self.assertTrue(debounce.is_ignored_beta_path(".github/workflows/daily-eval-promote.yml"))

        # Compiled/packaged prefixes MUST NEVER be ignored even for .md files!
        self.assertFalse(debounce.is_ignored_beta_path("crates/cadio-kernel/src/lib.rs"))
        self.assertFalse(debounce.is_ignored_beta_path("crates/cadio-app/prompts/system.md"))
        self.assertFalse(debounce.is_ignored_beta_path("tools/cadio-installer/README.md"))
        self.assertFalse(debounce.is_ignored_beta_path("skills/cadio/SKILL.md"))
        self.assertFalse(debounce.is_ignored_beta_path("fixtures/kernel/blend-lab-manifest.json"))
        self.assertFalse(debounce.is_ignored_beta_path(".github/workflows/release-beta.yml"))

        with tempfile.TemporaryDirectory(prefix="cadio-debounce-") as tmp:
            root = Path(tmp)
            repo = _init_repo(root)
            base_sha = _git(repo, "rev-parse", "HEAD")
            manifest = root / "beta-v2.json"
            manifest.write_text(json.dumps({"target_sha": base_sha, "version": "0.1.2-beta.1"}), encoding="utf-8")

            # 1. Same SHA on schedule -> NO-OP.
            same = debounce.inspect_repo_beta_debounce(
                repo_root=repo, event_name="schedule", head_ref="HEAD", beta_manifest_path=manifest
            )
            self.assertFalse(same["should_build"])
            self.assertEqual(same["reason"], "same_sha")

            # 2. Manual dispatch on same SHA -> ALWAYS builds.
            manual = debounce.inspect_repo_beta_debounce(
                repo_root=repo, event_name="workflow_dispatch", head_ref="HEAD", beta_manifest_path=manifest
            )
            self.assertTrue(manual["should_build"])
            self.assertEqual(manual["reason"], "manual_dispatch")

            # 3. Docs/OpenSpec/website-only commits -> NO-OP.
            _commit_file(repo, "docs/notes.md", "# notes\n", "docs only")
            _commit_file(repo, "openspec/changes/x/tasks.md", "- [x] done\n", "openspec only")
            _commit_file(repo, "website/index.html", "<h1>hi</h1>\n", "website only")
            ignored = debounce.inspect_repo_beta_debounce(
                repo_root=repo, event_name="schedule", head_ref="HEAD", beta_manifest_path=manifest
            )
            self.assertFalse(ignored["should_build"])
            self.assertEqual(ignored["reason"], "only_ignored_paths")
            self.assertEqual(ignored["changed_count"], 3)

            # Verify CLI writes GITHUB_OUTPUT on no-op.
            gh_out = root / "github-output.txt"
            cli = subprocess.run(
                [
                    sys.executable,
                    str(DEBOUNCE_CLI),
                    "--repo",
                    str(repo),
                    "--event",
                    "schedule",
                    "--head-ref",
                    "HEAD",
                    "--beta-manifest",
                    str(manifest),
                    "--github-output",
                    str(gh_out),
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(cli.returncode, 0, cli.stderr)
            out_text = gh_out.read_text(encoding="utf-8")
            self.assertIn("should_build=false\n", out_text)
            self.assertIn("reason=only_ignored_paths\n", out_text)

            # 4. Compiled markdown under crates/ triggers build!
            md_sha = _commit_file(repo, "crates/cadio-app/prompts/guide.md", "# guide\n", "crate prompt")
            compiled_md = debounce.inspect_repo_beta_debounce(
                repo_root=repo, event_name="schedule", head_ref="HEAD", beta_manifest_path=manifest
            )
            self.assertTrue(compiled_md["should_build"])
            self.assertEqual(compiled_md["eligible_files"], ["crates/cadio-app/prompts/guide.md"])

            # 5. Non-ancestor prior beta SHA -> builds fresh beta.
            non_anc = debounce.evaluate_beta_debounce(
                event_name="schedule",
                head_sha=md_sha,
                previous_beta_sha="f" * 40,
                is_ancestor=False,
            )
            self.assertTrue(non_anc["should_build"])
            self.assertEqual(non_anc["reason"], "previous_beta_not_ancestor")

    def test_packagers_support_contiguous_auto_patch_tags_while_rejecting_gaps(self):
        scripts_dir = REPO_ROOT / "scripts"
        sys.path.insert(0, str(scripts_dir))
        self.addCleanup(lambda: sys.path.remove(str(scripts_dir)))
        for mod_name, filename in (
            ("pkg_macos_wf", "package-macos.py"),
            ("pkg_linux_wf", "package-linux.py"),
            ("pkg_windows_wf", "package-windows.py"),
        ):
            mod = _load(mod_name, scripts_dir / filename)
            # Without tags, 0.1.3-beta.1 on Cargo 0.1.1 is rejected.
            with self.assertRaises(ValueError):
                mod.validate_version("0.1.3-beta.20261230.1", "0.1.1", "beta")
            # With contiguous v0.1.1 and v0.1.2 tags, 0.1.3-beta.1 is accepted!
            mod.validate_version(
                "0.1.3-beta.20261230.1",
                "0.1.1",
                "beta",
                existing_tags={"v0.1.1", "v0.1.2"},
            )
            # Skipping v0.1.2 (gap to 0.1.4) is still rejected fail-closed!
            with self.assertRaises(ValueError):
                mod.validate_version(
                    "0.1.4-beta.20261230.1",
                    "0.1.1",
                    "beta",
                    existing_tags={"v0.1.1", "v0.1.2"},
                )

    def test_daily_eval_to_promote_handoff_verifies_exact_sha_and_rejects_drift(self):
        cand_sha = "c" * 40
        drifted_sha = "d" * 40
        beta_ver = "0.1.2-beta.20261230.308"
        with tempfile.TemporaryDirectory(prefix="cadio-handoff-") as tmp:
            root = Path(tmp)
            if os.name == "nt":
                bin_path = root / "cadio.cmd"
                bin_path.write_text(f"@echo off\r\necho cadio 0.1.2 ({cand_sha[:7]})\r\n", encoding="utf-8")
            else:
                bin_path = root / "cadio"
                bin_path.write_text(f"#!/bin/sh\necho 'cadio 0.1.2 ({cand_sha[:7]})'\n", encoding="utf-8")
                bin_path.chmod(0o755)
            bin_sha = hashlib.sha256(bin_path.read_bytes()).hexdigest()
            (root / "manifest.json").write_text(
                json.dumps(
                    {
                        "version": beta_ver,
                        "commit": cand_sha[:7],
                        "target_sha": cand_sha,
                        "binary_sha256": bin_sha,
                    }
                ),
                encoding="utf-8",
            )

            next_res = subprocess.run(
                [
                    sys.executable,
                    str(SCORECARD_CLI),
                    "next-version",
                    "--stable-version",
                    "0.1.1",
                    "--cargo-version",
                    "0.1.1",
                    "--beta-version",
                    beta_ver,
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(next_res.returncode, 0, next_res.stderr)
            self.assertEqual(json.loads(next_res.stdout), {"version": "0.1.2", "tag": "v0.1.2"})

            stub = root / "pass_runner.py"
            stub.write_text('import json; print(json.dumps({"status": "pass", "cost_usd": 0.01}))\n', encoding="utf-8")
            runner_cmd = (
                subprocess.list2cmdline([sys.executable, str(stub)])
                if os.name == "nt"
                else shlex.join([sys.executable, str(stub)])
            )
            receipt_path = root / "eval-receipt.json"
            eval_res = subprocess.run(
                [
                    sys.executable,
                    str(SCORECARD_CLI),
                    "--candidate-sha",
                    cand_sha,
                    "--binary",
                    str(bin_path),
                    "--beta-version",
                    beta_ver,
                    "--runner",
                    runner_cmd,
                    "--receipt-out",
                    str(receipt_path),
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(eval_res.returncode, 0, eval_res.stderr)

            ok = subprocess.run(
                [
                    sys.executable,
                    str(SCORECARD_CLI),
                    "verify-receipt",
                    "--receipt",
                    str(receipt_path),
                    "--expected-sha",
                    cand_sha,
                    "--expected-beta-version",
                    beta_ver,
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)

            drift = subprocess.run(
                [
                    sys.executable,
                    str(SCORECARD_CLI),
                    "verify-receipt",
                    "--receipt",
                    str(receipt_path),
                    "--expected-sha",
                    drifted_sha,
                    "--expected-beta-version",
                    beta_ver,
                ],
                env=CLEAN_ENV,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(drift.returncode, 0)
            self.assertIn("does not match expected SHA", json.loads(drift.stdout)["errors"][0])


if __name__ == "__main__":
    unittest.main()

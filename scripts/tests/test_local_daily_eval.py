#!/usr/bin/env python3
"""Offline unit tests for scripts/run_local_daily_eval.py (Architecture 1 local launchd Eval driver)."""

from __future__ import annotations

import fcntl
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock
import zipfile

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "scripts" / "run_local_daily_eval.py"
SCORECARD_SCRIPT = REPO_ROOT / "scripts" / "run_eval_scorecard.py"

POISON_KEYS = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
    "CADIO_EVAL_ALAN_ACCOUNT",
    "CADIO_EVAL_MODEL",
    "CADIO_EVAL_REASONING_EFFORT",
    "CADIO_EVAL_RUNNER",
    "CADIO_EVAL_LIVE",
    "CADIO_EVAL_API_KEY",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "ALAN_AP_SOCKET",
    "ALAN_EVAL_AP_SOCKET",
    "CANDIDATE_SHA",
    "CARGO_TARGET_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
)


def _load_module(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    spec.loader.exec_module(mod)
    return mod


lde = _load_module("cadio_run_local_daily_eval", SCRIPT_PATH)
scorecard_mod = _load_module("cadio_scorecard_for_local_eval", SCORECARD_SCRIPT)


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _clean_base_env() -> dict[str, str]:
    return {k: v for k, v in os.environ.items() if k not in POISON_KEYS}


def _run_git(cwd: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", "-C", str(cwd), "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args],
        env={**_clean_base_env(), "HOME": str(cwd.parent), "GIT_CONFIG_NOSYSTEM": "1"},
        capture_output=True,
        text=True,
        check=True,
    )
    return proc.stdout.strip()


def _make_fake_receipt(
    *,
    candidate_sha: str,
    beta_version: str,
    passed: bool = True,
    tasks: list[dict] | None = None,
    budget_exceeded: bool = False,
    top_level_hard_redlines: list[dict] | None = None,
) -> dict:
    if tasks is None:
        tasks = [
            {
                "id": t["id"],
                "journey": t["journey"],
                "title": t["title"],
                "substrate": t["substrate"],
                "substrate_ref": t["substrate_ref"],
                "e2e_target": t["e2e_target"],
                "status": "pass" if passed else "fail",
                "attempts": 1,
                "retries": 0,
                "hard_redlines": [],
                "cost_usd": 0.05 if t["substrate"] == "agent_bench" else 0.0,
            }
            for t in scorecard_mod.EVAL_CATALOG
        ]
    return scorecard_mod.evaluate_scorecard(
        candidate_sha=candidate_sha,
        beta_version=beta_version,
        binary_sha256="1" * 64,
        ci_green=True,
        task_results=tasks,
        budget_exceeded=budget_exceeded,
        top_level_hard_redlines=top_level_hard_redlines,
        eval_mode="live",
    )


def _make_macos_zip(path: Path) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        info = zipfile.ZipInfo("Cadio.app/Contents/MacOS/cadio")
        info.external_attr = (0o100755 << 16)
        zf.writestr(info, b"#!/bin/sh\necho cadio\n")
        zf.writestr("Cadio.app/Contents/Info.plist", b"<plist/>")
    data = buf.getvalue()
    path.write_bytes(data)
    return data


def _make_linux_tar_gz(path: Path) -> bytes:
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tf:
        payload = b"#!/bin/sh\necho cadio\n"
        info = tarfile.TarInfo("Cadio/bin/cadio")
        info.size = len(payload)
        info.mode = 0o755
        tf.addfile(info, io.BytesIO(payload))
    data = buf.getvalue()
    path.write_bytes(data)
    return data


def _write_exec(path: Path, body: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body, encoding="utf-8")
    path.chmod(0o755)


class LocalDailyEvalUnitTest(unittest.TestCase):
    def setUp(self) -> None:
        self._saved_env = dict(os.environ)
        for key in POISON_KEYS:
            os.environ.pop(key, None)
        self.addCleanup(self._restore_env)

        tmp = tempfile.TemporaryDirectory(prefix="cadio-test-local-eval-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def _restore_env(self) -> None:
        os.environ.clear()
        os.environ.update(self._saved_env)

    def _setup_harness(
        self,
        *,
        triple: str = "aarch64-apple-darwin",
        cargo_version: str = "0.2.0",
        beta_version: str = "0.2.0-beta.20261231.1",
        stable_version: str | None = "0.1.9",
        stable_matches_beta: bool = False,
        ci_green: bool = True,
        channel_neutral: bool = True,
        use_legacy_beta_json: bool = False,
        corrupt_archive_sha: bool = False,
        alan_account_list_json: list[dict] | None = None,
        scorecard_behavior: dict | None = None,
    ) -> dict:
        case_root = Path(tempfile.mkdtemp(prefix="case-", dir=self.root))
        bare = case_root / "origin.git"
        repo = case_root / "repo"
        state_dir = case_root / "state"
        fake_bin = case_root / "fake-bin"
        fixtures = case_root / "gh-fixtures"
        log_file = case_root / "commands.jsonl"
        fake_bin.mkdir(parents=True, exist_ok=True)
        fixtures.mkdir(parents=True, exist_ok=True)

        bare.mkdir()
        _run_git(bare, "init", "--bare", "-q", "-b", "main")
        repo.mkdir()
        _run_git(repo, "init", "-q", "-b", "main")
        _run_git(repo, "config", "user.email", "test@cadio.local")
        _run_git(repo, "config", "user.name", "Cadio Test")
        _run_git(repo, "remote", "add", "origin", str(bare))

        # Initial commit (could represent prior stable)
        (repo / "Cargo.toml").write_text(
            f'[workspace.package]\nversion = "{cargo_version}"\n',
            encoding="utf-8",
        )
        behavior_path = case_root / "scorecard-behavior.json"
        behavior_path.write_text(json.dumps(scorecard_behavior or {"mode": "pass"}), encoding="utf-8")

        fake_scorecard_body = f"""#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
sys.path.insert(0, {str(REPO_ROOT / "scripts")!r})
import run_eval_scorecard as real_sc

LOG = Path({str(log_file)!r})
BEHAVIOR = json.loads(Path({str(behavior_path)!r}).read_text(encoding="utf-8"))

def record(event):
    with LOG.open("a", encoding="utf-8") as fh:
        fh.write(json.dumps(event) + "\\n")

argv = sys.argv[1:]
if argv and argv[0] in ("next-version", "verify-receipt"):
    raise SystemExit(real_sc.main(argv))

record({{
    "tool": "scorecard",
    "argv": argv,
    "cwd": os.getcwd(),
    "account_env": os.environ.get("CADIO_EVAL_ALAN_ACCOUNT"),
    "model_env": os.environ.get("CADIO_EVAL_MODEL"),
    "effort_env": os.environ.get("CADIO_EVAL_REASONING_EFFORT"),
    "runner_env": os.environ.get("CADIO_EVAL_RUNNER"),
    "live_env": os.environ.get("CADIO_EVAL_LIVE"),
    "api_key_env": os.environ.get("CADIO_EVAL_API_KEY"),
    "openai_key_env": os.environ.get("OPENAI_API_KEY"),
    "openai_base_url_env": os.environ.get("OPENAI_BASE_URL"),
    "ap_socket_env": os.environ.get("ALAN_AP_SOCKET"),
}})

def arg_val(flag, default=""):
    if flag in argv:
        idx = argv.index(flag)
        if idx + 1 < len(argv):
            return argv[idx + 1]
    return default

sha = arg_val("--candidate-sha")
beta_ver = arg_val("--beta-version")
receipt_out = Path(arg_val("--receipt-out"))
reg_out = Path(arg_val("--regression-out"))
account = arg_val("--alan-account")
model = arg_val("--model")
is_dry_run = "--dry-run" in argv

if is_dry_run:
    dry_rec = real_sc.evaluate_scorecard(
        candidate_sha=sha,
        beta_version=beta_ver,
        binary_sha256="1" * 64,
        ci_green=True,
        task_results=[],
        eval_mode="dry_run",
    )
    receipt_out.parent.mkdir(parents=True, exist_ok=True)
    receipt_out.write_text(json.dumps(dry_rec, indent=2) + "\\n", encoding="utf-8")
    print(json.dumps({{"dry_run": True, "candidate_sha": sha}}))
    raise SystemExit(0)

mode = BEHAVIOR.get("mode", "pass")
if mode == "quota_then_pass" and account == BEHAVIOR.get("primary_account", "chatgpt-main"):
    err_msg = BEHAVIOR.get("quota_error", "HTTP Error 429: Too Many Requests (llmfs generation rejected)")
    if BEHAVIOR.get("emit_receipt", True):
        tasks = []
        for t in real_sc.EVAL_CATALOG:
            if t["substrate"] == "agent_bench":
                tasks.append({{
                    **t,
                    "status": "fail",
                    "attempts": 1,
                    "retries": 0,
                    "hard_redlines": ["process_crash"],
                    "failure_reason": f"agent-bench failures in {{t['id']}}: task_01 [errors: {{err_msg}}]",
                    "failed_cases": [
                        {{
                            "id": "task_01",
                            "bad_checks": [],
                            "errors": [err_msg],
                            "has_non_error_failure": False,
                        }}
                    ],
                    "cost_usd": BEHAVIOR.get("primary_cost_usd", 0.0),
                }})
            else:
                tasks.append({{**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}})
        rec = real_sc.evaluate_scorecard(
            candidate_sha=sha,
            beta_version=beta_ver,
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=tasks,
            eval_mode="live",
        )
        receipt_out.parent.mkdir(parents=True, exist_ok=True)
        receipt_out.write_text(json.dumps(rec, indent=2) + "\\n", encoding="utf-8")
    else:
        print(f"error: {{err_msg}}", file=sys.stderr)
    raise SystemExit(1)

if mode == "geometry_redline":
    tasks = []
    for idx, t in enumerate(real_sc.EVAL_CATALOG):
        if idx == 0:
            tasks.append({{
                **t,
                "status": "fail",
                "attempts": 1,
                "retries": 0,
                "hard_redlines": ["geometry_corruption"],
                "failure_reason": "kernel_eval geometric/integrity failures: c1/one_shot:corruption(valid)",
                "cost_usd": 0.0,
            }})
        else:
            tasks.append({{**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}})
    rec = real_sc.evaluate_scorecard(
        candidate_sha=sha,
        beta_version=beta_ver,
        binary_sha256="1" * 64,
        ci_green=True,
        task_results=tasks,
        eval_mode="live",
    )
    receipt_out.parent.mkdir(parents=True, exist_ok=True)
    receipt_out.write_text(json.dumps(rec, indent=2) + "\\n", encoding="utf-8")
    reg_out.write_text(json.dumps({{"has_candidates": True, "candidates": ["c1"]}}) + "\\n", encoding="utf-8")
    # Even if stderr spuriously mentions cooldown, geometry_corruption MUST block fallback!
    if BEHAVIOR.get("noisy_stderr"):
        print("note: cooldown word in log", file=sys.stderr)
    raise SystemExit(1)

if mode == "modeling_regression":
    tasks = []
    for t in real_sc.EVAL_CATALOG:
        if t["id"] in ("c3-agent-bench-new-part", "c4-agent-bench-existing-edit"):
            tasks.append({{
                **t,
                "status": "fail",
                "attempts": 1,
                "retries": 0,
                "hard_redlines": [],
                "failure_reason": f"agent-bench failures in {{t['id']}}: part_01(volume)",
                "cost_usd": 0.25,
            }})
        else:
            tasks.append({{**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.05}})
    rec = real_sc.evaluate_scorecard(
        candidate_sha=sha,
        beta_version=beta_ver,
        binary_sha256="1" * 64,
        ci_green=True,
        task_results=tasks,
        eval_mode="live",
    )
    receipt_out.parent.mkdir(parents=True, exist_ok=True)
    receipt_out.write_text(json.dumps(rec, indent=2) + "\\n", encoding="utf-8")
    reg_out.write_text(json.dumps({{"has_candidates": True, "candidates": ["c3", "c4"]}}) + "\\n", encoding="utf-8")
    raise SystemExit(1)

if mode == "budget_exceeded":
    tasks = [
        {{**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 3.0 if t["substrate"] == "agent_bench" else 0.0}}
        for t in real_sc.EVAL_CATALOG
    ]
    rec = real_sc.evaluate_scorecard(
        candidate_sha=sha,
        beta_version=beta_ver,
        binary_sha256="1" * 64,
        ci_green=True,
        task_results=tasks,
        budget_exceeded=True,
        eval_mode="live",
    )
    receipt_out.parent.mkdir(parents=True, exist_ok=True)
    receipt_out.write_text(json.dumps(rec, indent=2) + "\\n", encoding="utf-8")
    print("warning: HTTP 429 encountered right at budget limit", file=sys.stderr)
    raise SystemExit(1)

if mode == "crash_no_receipt":
    print("fatal: unexpected local failure without quota signal", file=sys.stderr)
    raise SystemExit(1)

# Default pass
tasks = [
    {{**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.05 if t["substrate"] == "agent_bench" else 0.0}}
    for t in real_sc.EVAL_CATALOG
]
rec = real_sc.evaluate_scorecard(
    candidate_sha=sha,
    beta_version=beta_ver,
    binary_sha256="1" * 64,
    ci_green=True,
    task_results=tasks,
    eval_mode="live",
)
receipt_out.parent.mkdir(parents=True, exist_ok=True)
receipt_out.write_text(json.dumps(rec, indent=2) + "\\n", encoding="utf-8")
reg_out.write_text(json.dumps({{"has_candidates": False, "candidates": []}}) + "\\n", encoding="utf-8")
print(json.dumps(rec))
raise SystemExit(0)
"""
        _write_exec(repo / "scripts" / "run_eval_scorecard.py", fake_scorecard_body)
        _run_git(repo, "add", ".")
        _run_git(repo, "commit", "-qm", "initial stable commit")
        first_sha = _run_git(repo, "rev-parse", "HEAD")

        if stable_matches_beta:
            target_sha = first_sha
            stable_sha = first_sha
        else:
            (repo / "README.md").write_text("beta change\n", encoding="utf-8")
            _run_git(repo, "add", "README.md")
            _run_git(repo, "commit", "-qm", "beta candidate commit")
            target_sha = _run_git(repo, "rev-parse", "HEAD")
            stable_sha = first_sha if stable_version else None

        _run_git(repo, "push", "-q", "origin", "main")
        # Leave local checkout on a separate branch to prove run_local_daily_eval never mutates it.
        _run_git(repo, "checkout", "-q", "-b", "user-wip-branch", first_sha)
        (repo / "UNTRACKED_WIP.txt").write_text("do not touch\n", encoding="utf-8")

        # Build beta archive fixture
        ext = lde.SUPPORTED_TARGETS[triple]["ext"]
        archive_name = f"cadio-{beta_version}-{triple}{ext}"
        archive_fixture = fixtures / archive_name
        if triple == "aarch64-apple-darwin":
            archive_bytes = _make_macos_zip(archive_fixture)
        else:
            archive_bytes = _make_linux_tar_gz(archive_fixture)
        archive_sha = _sha256_bytes(archive_bytes)
        manifest_archive_sha = ("f" * 64) if corrupt_archive_sha else archive_sha
        (fixtures / "checksums.txt").write_text(
            f"{archive_sha}  {archive_name}\n",
            encoding="utf-8",
        )

        manifest_name = "beta.json" if use_legacy_beta_json else "beta-v2.json"
        beta_manifest = {
            "schema_version": 1,
            "product": "cadio",
            "channel": "beta",
            "version": beta_version,
            "target_sha": target_sha,
            "channel_neutral": channel_neutral,
            "targets": {
                triple: {
                    "url": f"https://github.com/thinksmart-systems/cadio/releases/download/v{beta_version}/{archive_name}",
                    "sha256": manifest_archive_sha,
                    **({"signed": True, "notarized": True} if triple == "aarch64-apple-darwin" else {}),
                }
            },
        }
        manifest_bytes = (json.dumps(beta_manifest, indent=2) + "\n").encode("utf-8")
        (fixtures / manifest_name).write_bytes(manifest_bytes)
        manifest_sha = _sha256_bytes(manifest_bytes)

        if stable_version and stable_sha:
            latest_manifest = {
                "schema_version": 1,
                "product": "cadio",
                "channel": "stable",
                "version": stable_version,
                "target_sha": stable_sha,
            }
            (fixtures / "latest.json").write_text(json.dumps(latest_manifest) + "\n", encoding="utf-8")

        gh_state = {
            "beta_release": {
                "tagName": "beta",
                "isDraft": False,
                "isPrerelease": True,
                "targetCommitish": target_sha,
                "assets": [
                    {
                        "name": manifest_name,
                        "state": "uploaded",
                        "digest": f"sha256:{manifest_sha}",
                    }
                ],
            },
            "stable_version": stable_version,
            "stable_sha": stable_sha,
            "ci_green": ci_green,
            "target_sha": target_sha,
            "beta_tag": f"v{beta_version}",
        }
        gh_state_path = case_root / "gh-state.json"
        gh_state_path.write_text(json.dumps(gh_state), encoding="utf-8")

        fake_gh = f"""#!/usr/bin/env python3
import json, shutil, sys
from pathlib import Path

STATE = json.loads(Path({str(gh_state_path)!r}).read_text(encoding="utf-8"))
FIXTURES = Path({str(fixtures)!r})
LOG = Path({str(log_file)!r})

argv = sys.argv[1:]
with LOG.open("a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"tool": "gh", "argv": argv}}) + "\\n")

if argv[:3] == ["release", "view", "beta"]:
    print(json.dumps(STATE["beta_release"]))
    raise SystemExit(0)

if argv[:2] == ["release", "download"]:
    tag = argv[2]
    out_dir = Path(argv[argv.index("--dir") + 1])
    out_dir.mkdir(parents=True, exist_ok=True)
    patterns = [argv[i + 1] for i, a in enumerate(argv) if a == "--pattern"]
    for pat in patterns:
        src = FIXTURES / pat
        if not src.exists():
            print(f"asset not found: {{pat}}", file=sys.stderr)
            raise SystemExit(1)
        shutil.copy2(src, out_dir / pat)
    raise SystemExit(0)

if argv[:2] == ["release", "upload"]:
    uploaded_file = Path(argv[3])
    if not uploaded_file.is_file():
        print(f"missing upload file: {{uploaded_file}}", file=sys.stderr)
        raise SystemExit(1)
    raise SystemExit(0)

if argv[:2] == ["workflow", "run"]:
    raise SystemExit(0)

if argv[:1] == ["api"]:
    endpoint = argv[1]
    if endpoint.endswith("/releases/latest"):
        if not STATE["stable_version"]:
            print("gh: Not Found (HTTP 404)", file=sys.stderr)
            raise SystemExit(1)
        print(json.dumps({{"tag_name": f"v{{STATE['stable_version']}}", "target_commitish": STATE["stable_sha"]}}))
        raise SystemExit(0)
    if "/actions/workflows/ci.yml/runs" in endpoint:
        runs = []
        if STATE["ci_green"]:
            runs.append({{
                "id": 999001,
                "head_sha": STATE["target_sha"],
                "head_branch": "main",
                "event": "push",
                "status": "completed",
                "conclusion": "success",
            }})
        else:
            runs.append({{
                "id": 999002,
                "head_sha": STATE["target_sha"],
                "head_branch": "main",
                "event": "push",
                "status": "completed",
                "conclusion": "failure",
            }})
        print(json.dumps({{"workflow_runs": runs}}))
        raise SystemExit(0)

print(f"unexpected gh invocation: {{argv}}", file=sys.stderr)
raise SystemExit(1)
"""
        _write_exec(fake_bin / "gh", fake_gh)

        fake_cargo = f"""#!/usr/bin/env python3
import json, os, sys
from pathlib import Path

LOG = Path({str(log_file)!r})
argv = sys.argv[1:]
target_dir = Path(os.environ["CARGO_TARGET_DIR"])
with LOG.open("a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"tool": "cargo", "argv": argv, "cwd": os.getcwd(), "target_dir": str(target_dir)}}) + "\\n")

bin_path = target_dir / "ci" / "examples" / "blend_lab"
bin_path.parent.mkdir(parents=True, exist_ok=True)
bin_path.write_text("#!/bin/sh\\necho blend_lab\\n", encoding="utf-8")
bin_path.chmod(0o755)
raise SystemExit(0)
"""
        _write_exec(fake_bin / "cargo", fake_cargo)

        fake_ditto = f"""#!/usr/bin/env python3
import json, os, sys, zipfile
from pathlib import Path

LOG = Path({str(log_file)!r})
argv = sys.argv[1:]
with LOG.open("a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"tool": "ditto", "argv": argv}}) + "\\n")
src = Path(argv[2])
dst = Path(argv[3])
with zipfile.ZipFile(src, "r") as zf:
    zf.extractall(dst)
    for info in zf.infolist():
        mode = (info.external_attr >> 16) & 0o777
        if mode:
            (dst / info.filename).chmod(mode)
raise SystemExit(0)
"""
        _write_exec(fake_bin / "ditto", fake_ditto)

        fake_codesign = f"""#!/usr/bin/env python3
import json, sys
from pathlib import Path

LOG = Path({str(log_file)!r})
with LOG.open("a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"tool": "codesign", "argv": sys.argv[1:]}}) + "\\n")
raise SystemExit(0)
"""
        _write_exec(fake_bin / "codesign", fake_codesign)

        default_accounts = [
            {
                "id": "chatgpt-main",
                "provider": "chatgpt",
                "credential": "configured",
                "cooldown": None,
                "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
            },
            {
                "id": "vertex-main",
                "provider": "google_gemini_generate_content",
                "credential": "configured",
                "cooldown": None,
                "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
            },
        ]
        alan_stdout_path = case_root / "alan-accounts.json"
        alan_stdout_path.write_text(
            json.dumps(default_accounts if alan_account_list_json is None else alan_account_list_json),
            encoding="utf-8",
        )
        fake_alan = f"""#!/usr/bin/env python3
import json, sys
from pathlib import Path

LOG = Path({str(log_file)!r})
with LOG.open("a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"tool": "alan", "argv": sys.argv[1:]}}) + "\\n")
if sys.argv[1:] == ["account", "list", "--json"]:
    sys.stdout.write(Path({str(alan_stdout_path)!r}).read_text(encoding="utf-8"))
    raise SystemExit(0)
raise SystemExit(1)
"""
        _write_exec(fake_bin / "alan", fake_alan)

        env = _clean_base_env()
        env["PATH"] = f"{fake_bin}{os.pathsep}{env.get('PATH', '')}"
        return {
            "repo": repo,
            "state_dir": state_dir,
            "log_file": log_file,
            "env": env,
            "target_sha": target_sha,
            "stable_sha": stable_sha,
            "beta_version": beta_version,
            "triple": triple,
            "fake_bin": fake_bin,
        }

    def _read_logs(self, log_file: Path) -> list[dict]:
        if not log_file.is_file():
            return []
        return [json.loads(line) for line in log_file.read_text(encoding="utf-8").splitlines() if line.strip()]

    def test_resolve_host_target_triple(self) -> None:
        self.assertEqual(lde.resolve_host_target_triple("Darwin", "arm64"), "aarch64-apple-darwin")
        self.assertEqual(lde.resolve_host_target_triple("Linux", "x86_64"), "x86_64-unknown-linux-gnu")
        with self.assertRaisesRegex(lde.LocalEvalError, "Unsupported host platform"):
            lde.resolve_host_target_triple("Darwin", "x86_64")
        with self.assertRaisesRegex(lde.LocalEvalError, "Unsupported host platform"):
            lde.resolve_host_target_triple("Windows", "AMD64")

    def test_exclusive_flock_fails_closed_on_contention(self) -> None:
        state_dir = self.root / "lock-state"
        with lde.acquire_state_lock(state_dir) as lock_path:
            self.assertTrue(lock_path.is_file())
            with self.assertRaisesRegex(lde.LocalEvalError, "already running"):
                with lde.acquire_state_lock(state_dir):
                    pass

    def test_noop_short_circuit_and_force_override(self) -> None:
        h = self._setup_harness(stable_matches_beta=True, stable_version="0.2.0")
        with mock.patch.object(lde, "resolve_host_target_triple", return_value=h["triple"]):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                base_env=h["env"],
            )
        self.assertEqual(rc, 0)
        self.assertEqual(summary["status"], "noop")
        self.assertFalse(summary["uploaded"])
        self.assertFalse(summary["dispatched"])
        logs = self._read_logs(h["log_file"])
        # Zero cargo builds, zero scorecard runs, zero uploads.
        self.assertFalse(any(e["tool"] in ("cargo", "scorecard") for e in logs))

        # --force overrides no-op (dry-run so zero upload/dispatch, still executes preflight + scorecard).
        h2 = self._setup_harness(stable_matches_beta=True, stable_version="0.1.9", beta_version="0.2.0-beta.1")
        with mock.patch.object(lde, "resolve_host_target_triple", return_value=h2["triple"]):
            rc2, summary2 = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h2["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h2["state_dir"],
                dry_run=True,
                force=True,
                base_env=h2["env"],
            )
        self.assertEqual(rc2, 0)
        self.assertEqual(summary2["status"], "dry_run")
        self.assertFalse(summary2["uploaded"])
        self.assertFalse(summary2["dispatched"])

    def test_happy_path_primary_persists_uploads_and_dispatches_promote_and_cleans_worktree(self) -> None:
        h = self._setup_harness(
            triple="aarch64-apple-darwin",
            stable_version=None,  # Exercises 404 handling when no Stable release exists yet.
        )
        # Seed a poisoned ambient env to prove sanitization strips CADIO_EVAL_*/OPENAI_*/GIT_*.
        poisoned_env = {
            **h["env"],
            "GIT_DIR": "/nonexistent/poison",
            "CADIO_EVAL_RUNNER": "echo hijacked",
            "CADIO_EVAL_LIVE": "false",
            "CADIO_EVAL_API_KEY": "sk-poison-cadio",
            "CADIO_EVAL_MODEL": "poison-model",
            "CADIO_EVAL_REASONING_EFFORT": "low",
            "OPENAI_API_KEY": "sk-poison-openai",
            "OPENAI_BASE_URL": "http://127.0.0.1:1/poison",
            "CANDIDATE_SHA": "0" * 40,
        }
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="high",
                state_dir=h["state_dir"],
                base_env=poisoned_env,
            )

        self.assertEqual(rc, 0)
        self.assertEqual(summary["status"], "promoted_dispatched")
        self.assertEqual(summary["account"], "chatgpt-main")
        self.assertEqual(summary["model"], "gpt-6.3-astra")
        self.assertEqual(summary["reasoning_effort"], "high")
        self.assertFalse(summary["fallback_used"])
        self.assertIsNone(summary["fallback_reason"])
        self.assertTrue(summary["uploaded"])
        self.assertTrue(summary["dispatched"])
        self.assertEqual(summary["next_stable_version"], "0.2.0")

        receipt_path = Path(summary["receipt_path"])
        self.assertTrue(receipt_path.is_file())
        self.assertEqual(receipt_path.name, f"eval-receipt-{h['target_sha']}.json")
        self.assertEqual(summary["receipt_sha256"], lde.sha256_file(receipt_path))

        # User checkout untouched & ephemeral detached worktree cleaned up!
        self.assertEqual(_run_git(h["repo"], "branch", "--show-current"), "user-wip-branch")
        self.assertTrue((h["repo"] / "UNTRACKED_WIP.txt").is_file())
        wt_list = _run_git(h["repo"], "worktree", "list", "--porcelain")
        self.assertEqual(wt_list.count("worktree "), 1)

        logs = self._read_logs(h["log_file"])
        # Warm CARGO_TARGET_DIR defaults to <repo-dir>/target.
        cargo_calls = [e for e in logs if e["tool"] == "cargo"]
        self.assertEqual(len(cargo_calls), 1)
        self.assertEqual(
            os.path.realpath(cargo_calls[0]["target_dir"]),
            os.path.realpath(str(h["repo"] / "target")),
        )
        # macOS ditto + codesign verified.
        self.assertTrue(any(e["tool"] == "ditto" for e in logs))
        self.assertTrue(any(e["tool"] == "codesign" for e in logs))
        # Scorecard saw sanitized env + exact live flags.
        sc_calls = [e for e in logs if e["tool"] == "scorecard"]
        self.assertEqual(len(sc_calls), 1)
        self.assertEqual(sc_calls[0]["account_env"], "chatgpt-main")
        self.assertEqual(sc_calls[0]["model_env"], "gpt-6.3-astra")
        self.assertEqual(sc_calls[0]["effort_env"], "high")
        self.assertIsNone(sc_calls[0]["runner_env"])
        self.assertIsNone(sc_calls[0]["live_env"])
        self.assertIsNone(sc_calls[0]["api_key_env"])
        self.assertIsNone(sc_calls[0]["openai_key_env"])
        self.assertIsNone(sc_calls[0]["openai_base_url_env"])
        self.assertIn("--live", sc_calls[0]["argv"])
        self.assertIn("--i-accept-live-api-spend", sc_calls[0]["argv"])

        # Exact gh release upload + gh workflow run promote-stable.yml arguments.
        gh_uploads = [e["argv"] for e in logs if e["tool"] == "gh" and e["argv"][:2] == ["release", "upload"]]
        self.assertEqual(len(gh_uploads), 1)
        self.assertEqual(gh_uploads[0][2], "beta")
        self.assertIn("--clobber", gh_uploads[0])

        gh_dispatches = [e["argv"] for e in logs if e["tool"] == "gh" and e["argv"][:2] == ["workflow", "run"]]
        self.assertEqual(len(gh_dispatches), 1)
        dispatch_argv = gh_dispatches[0]
        self.assertEqual(dispatch_argv[2], "promote-stable.yml")
        self.assertIn("--ref", dispatch_argv)
        self.assertEqual(dispatch_argv[dispatch_argv.index("--ref") + 1], "main")
        self.assertIn("version=0.2.0", dispatch_argv)
        self.assertIn(f"source_beta_version={h['beta_version']}", dispatch_argv)
        self.assertIn("dry_run=false", dispatch_argv)
        self.assertIn(f"eval_receipt_release_asset=eval-receipt-{h['target_sha']}.json", dispatch_argv)
        self.assertIn(f"eval_receipt_sha256={summary['receipt_sha256']}", dispatch_argv)
        self.assertIn("require_eval_receipt=true", dispatch_argv)

    def test_quota_429_triggers_clean_fallback_to_vertex_main_and_preserves_budget_cap(self) -> None:
        h = self._setup_harness(
            triple="x86_64-unknown-linux-gnu",
            use_legacy_beta_json=True,
            scorecard_behavior={
                "mode": "quota_then_pass",
                "primary_account": "chatgpt-main",
                "quota_error": "HTTP Error 429: Too Many Requests (llmfs generation rejected)",
                "primary_cost_usd": 0.5,
            },
        )
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="x86_64-unknown-linux-gnu"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                max_budget_usd=15.0,
                state_dir=h["state_dir"],
                base_env=h["env"],
            )

        self.assertEqual(rc, 0)
        self.assertEqual(summary["status"], "promoted_dispatched")
        self.assertEqual(summary["manifest_source"], "beta.json")
        self.assertTrue(summary["fallback_used"])
        self.assertEqual(summary["fallback_reason"], "http_429")
        self.assertEqual(summary["account"], "vertex-main")
        self.assertEqual(summary["model"], "gemini-4-neon")
        self.assertEqual(summary["reasoning_effort"], "medium")
        self.assertEqual(summary["primary_account"], "chatgpt-main")
        self.assertTrue(summary["uploaded"])
        self.assertTrue(summary["dispatched"])

        logs = self._read_logs(h["log_file"])
        sc_calls = [e for e in logs if e["tool"] == "scorecard"]
        self.assertEqual(len(sc_calls), 2)
        self.assertEqual(sc_calls[0]["account_env"], "chatgpt-main")
        self.assertEqual(sc_calls[0]["model_env"], "gpt-6.3-astra")
        self.assertEqual(sc_calls[1]["account_env"], "vertex-main")
        self.assertEqual(sc_calls[1]["model_env"], "gemini-4-neon")
        self.assertEqual(sc_calls[1]["effort_env"], "medium")
        # 6 agent_bench tasks * 0.5 = 3.0 primary spend -> fallback budget capped to 12.0!
        fb_budget_idx = sc_calls[1]["argv"].index("--max-budget-usd") + 1
        self.assertEqual(float(sc_calls[1]["argv"][fb_budget_idx]), 12.0)

    def test_preflight_alan_account_list_json_cooldown_and_credential_semantics(self) -> None:
        future_unix = 4_100_000_000
        past_unix = 1_000_000_000
        h = self._setup_harness(
            alan_account_list_json=[
                {
                    "id": "chatgpt-main",
                    "provider": "chatgpt",
                    "credential": "configured",
                    "cooldown": {"kind": "rate_limited", "until_unix": future_unix},
                    "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
                },
                {
                    "id": "vertex-main",
                    "provider": "google_gemini_generate_content",
                    "credential": "configured",
                    "cooldown": None,
                    "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
                },
            ],
        )
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                base_env=h["env"],
            )

        self.assertEqual(rc, 0)
        self.assertTrue(summary["fallback_used"])
        self.assertEqual(summary["fallback_reason"], f"preflight:cooldown:rate_limited:until_unix={future_unix}")
        self.assertEqual(summary["account"], "vertex-main")
        self.assertEqual(summary["model"], "gemini-4-neon")
        self.assertEqual(summary["reasoning_effort"], "medium")

        logs = self._read_logs(h["log_file"])
        sc_calls = [e for e in logs if e["tool"] == "scorecard"]
        # Switched directly to vertex-main without wasting a primary scorecard invocation.
        self.assertEqual(len(sc_calls), 1)
        self.assertEqual(sc_calls[0]["account_env"], "vertex-main")

        # Unit checks on inspect_alan_account_row_fallback_reason:
        # 1. credential="none" is VALID for no-auth custom endpoints (must NOT trigger fallback).
        self.assertIsNone(
            lde.inspect_alan_account_row_fallback_reason(
                {"id": "custom-local", "credential": "none", "cooldown": None, "quota": {"availability": "unknown"}},
                now_unix=2_000_000_000,
            )
        )
        # 2. credential="unset" triggers fallback.
        self.assertEqual(
            lde.inspect_alan_account_row_fallback_reason(
                {"id": "chatgpt-main", "credential": "unset", "cooldown": None},
                now_unix=2_000_000_000,
            ),
            "preflight:account_unavailable:credential=unset",
        )
        # 3. Expired cooldown does NOT trigger fallback, and non-quota cooldown kinds
        #    (auth_failed, upstream_unavailable, missing kind) MUST NOT trigger fallback!
        self.assertIsNone(
            lde.inspect_alan_account_row_fallback_reason(
                {"id": "chatgpt-main", "credential": "configured", "cooldown": {"kind": "rate_limited", "until_unix": past_unix}},
                now_unix=2_000_000_000,
            )
        )
        for non_quota_cooldown in (
            {"kind": "auth_failed", "reason": "stream_error:authentication", "until_unix": future_unix},
            {"kind": "upstream_unavailable", "until_unix": future_unix},
            {"until_unix": future_unix},
        ):
            self.assertIsNone(
                lde.inspect_alan_account_row_fallback_reason(
                    {"id": "chatgpt-main", "credential": "configured", "cooldown": non_quota_cooldown},
                    now_unix=2_000_000_000,
                ),
                msg=f"non-quota cooldown must fail closed: {non_quota_cooldown!r}",
            )
        for quota_kind in ("rate_limited", "quota_window_exhausted", "credit_exhausted"):
            self.assertEqual(
                lde.inspect_alan_account_row_fallback_reason(
                    {"id": "chatgpt-main", "credential": "configured", "cooldown": {"kind": quota_kind, "until_unix": future_unix}},
                    now_unix=2_000_000_000,
                ),
                f"preflight:cooldown:{quota_kind}:until_unix={future_unix}",
            )
        # 4. Non-expired window with remaining <= 0 triggers fallback; expired window does not.
        self.assertEqual(
            lde.inspect_alan_account_row_fallback_reason(
                {
                    "id": "chatgpt-main",
                    "credential": "configured",
                    "cooldown": None,
                    "quota": {
                        "availability": "reported",
                        "windows": [{"id": "5h", "remaining": 0, "resets_at_unix": future_unix}],
                    },
                },
                now_unix=2_000_000_000,
            ),
            "preflight:quota_exhausted:window=5h",
        )
        self.assertIsNone(
            lde.inspect_alan_account_row_fallback_reason(
                {
                    "id": "chatgpt-main",
                    "credential": "configured",
                    "cooldown": None,
                    "quota": {
                        "availability": "reported",
                        "windows": [{"id": "5h", "remaining": 0, "resets_at_unix": past_unix}],
                    },
                },
                now_unix=2_000_000_000,
            )
        )
        # 5. Reported balance <= 0 triggers credit exhaustion; unknown balance does not.
        self.assertEqual(
            lde.inspect_alan_account_row_fallback_reason(
                {
                    "id": "openrouter-main",
                    "credential": "configured",
                    "quota": {"availability": "reported", "balance": {"kind": "reported", "amount": 0.0}},
                },
                now_unix=2_000_000_000,
            ),
            "preflight:credit_exhausted:balance=0.0",
        )

    def test_post_run_ap_no_access_fails_closed_without_confirmed_quota_cooldown(self) -> None:
        future_unix = 4_100_000_000
        # 1. Primary starts healthy, hits auth_failed mid-run (returning `aP error: no_access`) and
        #    postflight sees auth_failed cooldown -> MUST fail closed (NO fallback)!
        h_auth = self._setup_harness(
            scorecard_behavior={
                "mode": "quota_then_pass",
                "primary_account": "chatgpt-main",
                "quota_error": "HTTP Error 502: Bad Gateway (Alan /mnt/llm invocation error: aP error: no_access)",
            },
        )
        auth_rows_after_run = {
            "chatgpt-main": {
                "id": "chatgpt-main",
                "provider": "chatgpt",
                "credential": "configured",
                "cooldown": {"kind": "auth_failed", "reason": "stream_error:authentication", "until_unix": future_unix},
                "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
            },
        }
        healthy_rows = {
            "chatgpt-main": {
                "id": "chatgpt-main",
                "provider": "chatgpt",
                "credential": "configured",
                "cooldown": None,
                "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
            },
        }
        query_calls = {"n": 0}

        def fake_query_mid_auth(*, env: dict[str, str]):
            query_calls["n"] += 1
            # First two queries are upfront blocking + upfront fallback (healthy); postflight sees auth_failed.
            return healthy_rows if query_calls["n"] <= 2 else auth_rows_after_run

        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            with mock.patch.object(lde, "_query_alan_account_rows", side_effect=fake_query_mid_auth):
                rc, summary = lde.run_local_daily_eval(
                    repo="thinksmart-systems/cadio",
                    repo_dir=h_auth["repo"],
                    account="chatgpt-main",
                    model="gpt-6.3-astra",
                    reasoning_effort="",
                    state_dir=h_auth["state_dir"],
                    base_env=h_auth["env"],
                )
        self.assertEqual(rc, 1)
        self.assertFalse(summary["fallback_used"])
        self.assertIsNone(summary["fallback_reason"])
        self.assertEqual(len([e for e in self._read_logs(h_auth["log_file"]) if e["tool"] == "scorecard"]), 1)

        # 2. Disabled account (cooldown=null) + primary returns `aP error: no_access` -> MUST fail closed!
        h_disabled = self._setup_harness(
            alan_account_list_json=[
                {
                    "id": "chatgpt-main",
                    "provider": "chatgpt",
                    "credential": "configured",
                    "cooldown": None,
                    "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
                },
            ],
            scorecard_behavior={
                "mode": "quota_then_pass",
                "primary_account": "chatgpt-main",
                "quota_error": "HTTP Error 502: Bad Gateway (Alan /mnt/llm invocation error: aP error: no_access)",
            },
        )
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc2, summary2 = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h_disabled["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h_disabled["state_dir"],
                base_env=h_disabled["env"],
            )
        self.assertEqual(rc2, 1)
        self.assertFalse(summary2["fallback_used"])
        self.assertEqual(len([e for e in self._read_logs(h_disabled["log_file"]) if e["tool"] == "scorecard"]), 1)

        # 3. Primary starts healthy, hits rate_limited mid-run (returning aP no_access), and postflight
        #    affirmatively confirms rate_limited cooldown -> cleanly falls back to vertex-main!
        h_mid = self._setup_harness(
            scorecard_behavior={
                "mode": "quota_then_pass",
                "primary_account": "chatgpt-main",
                "quota_error": "HTTP Error 502: Bad Gateway (Alan /mnt/llm invocation error: aP error: no_access)",
            },
        )
        preflight_calls = {"n": 0}
        def fake_preflight(account: str, *, env: dict[str, str], now_unix: float | None = None) -> str | None:
            preflight_calls["n"] += 1
            if preflight_calls["n"] == 1:
                return None  # Healthy before primary run
            return f"preflight:cooldown:rate_limited:until_unix={future_unix}"

        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            with mock.patch.object(lde, "detect_primary_account_preflight_fallback_reason", side_effect=fake_preflight):
                rc3, summary3 = lde.run_local_daily_eval(
                    repo="thinksmart-systems/cadio",
                    repo_dir=h_mid["repo"],
                    account="chatgpt-main",
                    model="gpt-6.3-astra",
                    reasoning_effort="",
                    state_dir=h_mid["state_dir"],
                    base_env=h_mid["env"],
                )
        self.assertEqual(rc3, 0)
        self.assertTrue(summary3["fallback_used"])
        self.assertEqual(summary3["fallback_reason"], f"preflight:cooldown:rate_limited:until_unix={future_unix}")
        self.assertEqual(summary3["account"], "vertex-main")
        self.assertEqual(len([e for e in self._read_logs(h_mid["log_file"]) if e["tool"] == "scorecard"]), 2)

    def test_genuine_geometry_redline_never_falls_back_even_with_noisy_stderr(self) -> None:
        h = self._setup_harness(
            scorecard_behavior={"mode": "geometry_redline", "noisy_stderr": True},
        )
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                base_env=h["env"],
            )

        self.assertEqual(rc, 1)
        self.assertEqual(summary["status"], "eval_failed")
        self.assertFalse(summary["fallback_used"])
        self.assertIsNone(summary["fallback_reason"])
        self.assertFalse(summary["uploaded"])
        self.assertFalse(summary["dispatched"])
        # Regression candidates persisted locally for forensics.
        self.assertIsNotNone(summary["regression_path"])
        self.assertTrue(Path(summary["regression_path"]).is_file())

        logs = self._read_logs(h["log_file"])
        sc_calls = [e for e in logs if e["tool"] == "scorecard"]
        self.assertEqual(len(sc_calls), 1)
        self.assertEqual(sc_calls[0]["account_env"], "chatgpt-main")
        # Ephemeral worktree cleaned up even on failure!
        wt_list = _run_git(h["repo"], "worktree", "list", "--porcelain")
        self.assertEqual(wt_list.count("worktree "), 1)

    def test_genuine_modeling_regression_never_falls_back(self) -> None:
        h = self._setup_harness(scorecard_behavior={"mode": "modeling_regression"})
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                base_env=h["env"],
            )

        self.assertEqual(rc, 1)
        self.assertEqual(summary["status"], "eval_failed")
        self.assertFalse(summary["fallback_used"])
        self.assertFalse(summary["uploaded"])
        self.assertFalse(summary["dispatched"])
        logs = self._read_logs(h["log_file"])
        sc_calls = [e for e in logs if e["tool"] == "scorecard"]
        self.assertEqual(len(sc_calls), 1)

    def test_budget_exceeded_never_falls_back(self) -> None:
        h = self._setup_harness(scorecard_behavior={"mode": "budget_exceeded"})
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                base_env=h["env"],
            )
        self.assertEqual(rc, 1)
        self.assertFalse(summary["fallback_used"])
        logs = self._read_logs(h["log_file"])
        self.assertEqual(len([e for e in logs if e["tool"] == "scorecard"]), 1)

    def test_empty_fallback_account_disables_fallback_even_on_429(self) -> None:
        h = self._setup_harness(
            scorecard_behavior={
                "mode": "quota_then_pass",
                "primary_account": "chatgpt-main",
                "quota_error": "HTTP Error 429: Too Many Requests",
            },
        )
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                fallback_account="",
                state_dir=h["state_dir"],
                base_env=h["env"],
            )
        self.assertEqual(rc, 1)
        self.assertFalse(summary["fallback_used"])
        logs = self._read_logs(h["log_file"])
        self.assertEqual(len([e for e in logs if e["tool"] == "scorecard"]), 1)

    def test_baseline_receipt_reuse_and_corrupt_baseline_rejection(self) -> None:
        h = self._setup_harness(stable_version="0.1.9")
        assert h["stable_sha"] is not None
        receipts_dir = h["state_dir"] / "receipts"
        receipts_dir.mkdir(parents=True, exist_ok=True)
        valid_baseline = _make_fake_receipt(
            candidate_sha=h["stable_sha"],
            beta_version="0.1.9-beta.1",
            passed=True,
        )
        baseline_file = receipts_dir / f"eval-receipt-{h['stable_sha']}.json"
        baseline_file.write_text(json.dumps(valid_baseline, indent=2) + "\n", encoding="utf-8")

        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                dry_run=True,
                base_env=h["env"],
            )
        self.assertEqual(rc, 0)
        self.assertEqual(
            os.path.realpath(summary["baseline_receipt"]),
            os.path.realpath(str(baseline_file)),
        )

        # Now corrupt the baseline receipt -> must be ignored cleanly (not passed to scorecard).
        baseline_file.write_text('{"passed": true, "candidate_sha": "deadbeef"}\n', encoding="utf-8")
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc2, summary2 = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                dry_run=True,
                base_env=h["env"],
            )
        self.assertEqual(rc2, 0)
        self.assertIsNone(summary2["baseline_receipt"])

    def test_fail_closed_preconditions_ci_red_channel_neutral_false_and_archive_sha_mismatch(self) -> None:
        # 1. Red cross-OS CI fails closed.
        h_ci = self._setup_harness(ci_green=False)
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            with self.assertRaisesRegex(lde.LocalEvalError, "Cross-OS CI"):
                lde.run_local_daily_eval(
                    repo="thinksmart-systems/cadio",
                    repo_dir=h_ci["repo"],
                    account="chatgpt-main",
                    model="gpt-6.3-astra",
                    reasoning_effort="",
                    state_dir=h_ci["state_dir"],
                    base_env=h_ci["env"],
                )

        # 2. channel_neutral=false fails closed.
        h_cn = self._setup_harness(channel_neutral=False)
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            with self.assertRaisesRegex(lde.LocalEvalError, "channel_neutral=false"):
                lde.run_local_daily_eval(
                    repo="thinksmart-systems/cadio",
                    repo_dir=h_cn["repo"],
                    account="chatgpt-main",
                    model="gpt-6.3-astra",
                    reasoning_effort="",
                    state_dir=h_cn["state_dir"],
                    base_env=h_cn["env"],
                )

        # 3. Corrupted beta archive SHA-256 fails closed and cleans up worktree.
        h_sha = self._setup_harness(corrupt_archive_sha=True)
        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            with self.assertRaisesRegex(lde.LocalEvalError, "SHA-256"):
                lde.run_local_daily_eval(
                    repo="thinksmart-systems/cadio",
                    repo_dir=h_sha["repo"],
                    account="chatgpt-main",
                    model="gpt-6.3-astra",
                    reasoning_effort="",
                    state_dir=h_sha["state_dir"],
                    base_env=h_sha["env"],
                )
        wt_list = _run_git(h_sha["repo"], "worktree", "list", "--porcelain")
        self.assertEqual(wt_list.count("worktree "), 1)

    def test_classifier_unit_matrix(self) -> None:
        # Quota stderr without receipt -> fallback allowed.
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="error: HTTP Error 429: Too Many Requests",
                stdout="",
            ),
            "http_429",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="stream_error:rate_limit",
                stdout="",
            ),
            "rate_limit",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="account chatgpt-main is in cooldown for 2h",
                stdout="",
            ),
            "cooldown",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="insufficient credits remaining",
                stdout="",
            ),
            "credit_exhausted",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="aP error: not_found",
                stdout="",
            ),
            "account_unavailable",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="Alan /mnt/llm invocation error: aP error: no_access",
                stdout="",
            ),
            "ap_no_access",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="stream_error:usage_limit",
                stdout="",
            ),
            "rate_limit",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="stream_error:credit_exhausted",
                stdout="",
            ),
            "credit_exhausted",
        )
        # Mixed failure: task A failed on genuine modeling regression, task B hit 429 -> NEVER fallback!
        self.assertIsNone(
            lde.classify_quota_fallback_reason(
                receipt={
                    "hard_redline_violations": [],
                    "tasks": [
                        {
                            "id": "c3-agent-bench-new-part",
                            "substrate": "agent_bench",
                            "status": "fail",
                            "hard_redlines": [],
                            "failure_reason": "agent-bench failures in c3-agent-bench-new-part: part_01(volume)",
                        },
                        {
                            "id": "c4-agent-bench-existing-edit",
                            "substrate": "agent_bench",
                            "status": "fail",
                            "hard_redlines": ["process_crash"],
                            "failure_reason": "agent-bench failures in c4-agent-bench-existing-edit: edit_01 [errors: HTTP Error 429: Too Many Requests]",
                        },
                    ],
                },
                stderr="HTTP Error 429: Too Many Requests",
                stdout="",
            )
        )
        # All failed agent_bench tasks/cases hit no_access -> fallback allowed!
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt={
                    "hard_redline_violations": [],
                    "tasks": [
                        {
                            "id": "c1-blend-lab-housing",
                            "substrate": "kernel_eval",
                            "status": "pass",
                            "hard_redlines": [],
                        },
                        {
                            "id": "c3-agent-bench-new-part",
                            "substrate": "agent_bench",
                            "status": "fail",
                            "hard_redlines": ["process_crash"],
                            "failure_reason": "agent-bench failures in c3: part_01 [errors: HTTP Error 502 (aP error: no_access)]",
                            "failed_cases": [
                                {
                                    "id": "part_01",
                                    "bad_checks": [],
                                    "errors": ["HTTP Error 502: Bad Gateway (aP error: no_access)"],
                                    "has_non_error_failure": False,
                                }
                            ],
                        },
                    ],
                },
                stderr="",
                stdout="",
            ),
            "ap_no_access",
        )
        # Aggregated slice string without structured failed_cases MUST fail closed (could mask mixed failure)!
        self.assertIsNone(
            lde.classify_quota_fallback_reason(
                receipt={
                    "hard_redline_violations": [],
                    "tasks": [
                        {
                            "id": "c3-agent-bench-new-part",
                            "substrate": "agent_bench",
                            "status": "fail",
                            "hard_redlines": ["process_crash"],
                            "failure_reason": "agent-bench failures in c3: modeling_bad(volume), quota_bad [errors: HTTP Error 429]",
                        },
                    ],
                },
                stderr="",
                stdout="",
            )
        )
        # Top-level agent-bench preflight/subprocess failure (not an aggregated slice) still classifies cleanly.
        self.assertEqual(
            lde.classify_quota_fallback_reason(
                receipt={
                    "hard_redline_violations": [],
                    "tasks": [
                        {
                            "id": "c3-agent-bench-new-part",
                            "substrate": "agent_bench",
                            "status": "fail",
                            "hard_redlines": ["process_crash"],
                            "failure_reason": "agent-bench exited with unexpected code 2: HTTP Error 429: Too Many Requests",
                        },
                    ],
                },
                stderr="",
                stdout="",
            ),
            "http_429",
        )
        # Non-quota error -> NO fallback.
        self.assertIsNone(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="Alan aP socket not found at /tmp/missing.sock",
                stdout="",
            )
        )
        # STEP corruption redline -> NEVER fallback even with 429 stderr!
        self.assertIsNone(
            lde.classify_quota_fallback_reason(
                receipt={
                    "hard_redline_violations": [{"code": "step_corruption", "detail": "bad step"}],
                    "tasks": [],
                },
                stderr="HTTP Error 429: Too Many Requests",
                stdout="",
            )
        )
        # Deterministic agent_demo failure -> NEVER fallback even with 429 stderr!
        self.assertIsNone(
            lde.classify_quota_fallback_reason(
                receipt={
                    "hard_redline_violations": [],
                    "tasks": [
                        {"id": "c3-agent-demo-confinement", "substrate": "agent_demo", "status": "fail", "hard_redlines": []}
                    ],
                },
                stderr="HTTP Error 429: Too Many Requests",
                stdout="",
            )
        )

    def test_failed_force_rerun_preserves_verified_canonical_receipt_and_writes_failed_suffix(self) -> None:
        h = self._setup_harness(scorecard_behavior={"mode": "modeling_regression"})
        receipts_dir = h["state_dir"] / "receipts"
        receipts_dir.mkdir(parents=True, exist_ok=True)
        canonical_path = receipts_dir / f"eval-receipt-{h['target_sha']}.json"
        prior_verified = _make_fake_receipt(
            candidate_sha=h["target_sha"],
            beta_version=h["beta_version"],
            passed=True,
        )
        prior_bytes = (json.dumps(prior_verified, indent=2) + "\n").encode("utf-8")
        canonical_path.write_bytes(prior_bytes)

        with mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"):
            rc, summary = lde.run_local_daily_eval(
                repo="thinksmart-systems/cadio",
                repo_dir=h["repo"],
                account="chatgpt-main",
                model="gpt-6.3-astra",
                reasoning_effort="",
                state_dir=h["state_dir"],
                force=True,
                base_env=h["env"],
            )

        self.assertEqual(rc, 1)
        self.assertEqual(summary["status"], "eval_failed")
        # Previously verified canonical passing receipt MUST remain intact byte-for-byte!
        self.assertEqual(canonical_path.read_bytes(), prior_bytes)
        failed_path = receipts_dir / f"eval-receipt-{h['target_sha']}.failed.json"
        self.assertTrue(failed_path.is_file())
        self.assertEqual(
            os.path.realpath(summary["receipt_path"]),
            os.path.realpath(str(failed_path)),
        )

    def test_eval_live_http_429_body_propagates_through_scorecard_to_fallback_classifier(self) -> None:
        import urllib.error

        eval_live = _load_module(
            "cadio_eval_live_for_local_eval",
            REPO_ROOT / "scripts" / "agent-bench" / "eval_live.py",
        )
        err_body = io.BytesIO(
            json.dumps({"error": {"message": "llmfs generation rejected", "type": "llmfs_bridge_error"}}).encode("utf-8")
        )
        http_err = urllib.error.HTTPError(
            url="http://127.0.0.1:9999/v1/chat/completions",
            code=429,
            msg="Too Many Requests",
            hdrs=None,
            fp=err_body,
        )
        with mock.patch("urllib.request.urlopen", side_effect=http_err):
            with self.assertRaises(RuntimeError) as ctx:
                eval_live.call_openai_chat(
                    model="gpt-6.3-astra",
                    api_key="test-token",
                    messages=[{"role": "user", "content": "hi"}],
                    tools=[],
                )
        err_text = str(ctx.exception)
        self.assertIn("HTTP Error 429", err_text)
        self.assertIn("llmfs generation rejected", err_text)

        # Feed the resulting eval_live trial error into NativeCadioEvalRunner._slice_agent_bench.
        runner = scorecard_mod.NativeCadioEvalRunner(
            mode="live",
            binary_path=self.root / "cadio",
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            alan_account="chatgpt-main",
        )
        task_def = next(t for t in scorecard_mod.EVAL_CATALOG if t["id"] == "c3-agent-bench-new-part")
        fake_bench = {
            "ok": True,
            "cost_usd": 0.0,
            "latency_ms": 120,
            "budget_exhausted": False,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": "new_part_01",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "subprocess_error",
                                "passed": False,
                                "timed_out": False,
                                "error": err_text,
                                "checks": {},
                            }
                        ],
                    }
                ],
            },
        }
        sliced = runner._slice_agent_bench(task_def, fake_bench)
        self.assertEqual(sliced["status"], "fail")
        self.assertIn("HTTP Error 429", sliced["failure_reason"])
        self.assertIn("llmfs generation rejected", sliced["failure_reason"])

        receipt = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=[
                (
                    {**t, **sliced}
                    if t["id"] == "c3-agent-bench-new-part"
                    else {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}
                )
                for t in scorecard_mod.EVAL_CATALOG
            ],
            eval_mode="live",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(receipt=receipt, stderr="", stdout=""),
            "http_429",
        )

        # Mixed single-slice failure: one case fails modeling check (volume=False), another hits HTTP 429
        # -> MUST fail closed (NO fallback)!
        mixed_slice_bench = {
            "ok": True,
            "cost_usd": 0.1,
            "latency_ms": 200,
            "budget_exhausted": False,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": "modeling_bad",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "failed",
                                "passed": False,
                                "timed_out": False,
                                "error": None,
                                "checks": {"volume": False},
                            }
                        ],
                    },
                    {
                        "id": "quota_bad",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "subprocess_error",
                                "passed": False,
                                "timed_out": False,
                                "error": err_text,
                                "checks": {},
                            }
                        ],
                    },
                ],
            },
        }
        mixed_sliced = runner._slice_agent_bench(task_def, mixed_slice_bench)
        self.assertEqual(mixed_sliced["status"], "fail")
        self.assertEqual(len(mixed_sliced["failed_cases"]), 2)
        mixed_receipt = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=[
                (
                    {**t, **mixed_sliced}
                    if t["id"] == "c3-agent-bench-new-part"
                    else {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}
                )
                for t in scorecard_mod.EVAL_CATALOG
            ],
            eval_mode="live",
        )
        self.assertIsNone(
            lde.classify_quota_fallback_reason(receipt=mixed_receipt, stderr="", stdout=""),
            "Mixed modeling failure + 429 inside one benchmark slice must NEVER trigger fallback",
        )

        # Mixed trials within ONE case (attempt 1 failed volume check, attempt 2 hit 429) -> MUST fail closed!
        mixed_trial_bench = {
            "ok": True,
            "cost_usd": 0.1,
            "latency_ms": 200,
            "budget_exhausted": False,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": "mixed_case",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "failed",
                                "passed": False,
                                "timed_out": False,
                                "error": None,
                                "checks": {"volume": False},
                            },
                            {
                                "status": "subprocess_error",
                                "passed": False,
                                "timed_out": False,
                                "error": err_text,
                                "checks": {},
                            },
                        ],
                    }
                ],
            },
        }
        mixed_trial_sliced = runner._slice_agent_bench(task_def, mixed_trial_bench)
        mixed_trial_receipt = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=[
                (
                    {**t, **mixed_trial_sliced}
                    if t["id"] == "c3-agent-bench-new-part"
                    else {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}
                )
                for t in scorecard_mod.EVAL_CATALOG
            ],
            eval_mode="live",
        )
        self.assertIsNone(
            lde.classify_quota_fallback_reason(receipt=mixed_trial_receipt, stderr="", stdout=""),
            "Mixed modeling trial + 429 trial within one case must NEVER trigger fallback",
        )

        # Crash-then-pass case (trial 1 genuine MCP crash, trial 2 passed) alongside a 429-failed case
        # in the same slice -> crash contributor MUST enter failed_cases and block fallback!
        crash_then_pass_bench = {
            "ok": True,
            "cost_usd": 0.1,
            "latency_ms": 200,
            "budget_exhausted": False,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": "crash_then_pass_case",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "subprocess_error",
                                "passed": False,
                                "timed_out": False,
                                "error": "cadio MCP server exited unexpectedly (SIGSEGV)",
                                "checks": {},
                            },
                            {
                                "status": "passed",
                                "passed": True,
                                "timed_out": False,
                                "error": None,
                                "checks": {"volume": True},
                            },
                        ],
                    },
                    {
                        "id": "quota_bad_case",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "subprocess_error",
                                "passed": False,
                                "timed_out": False,
                                "error": err_text,
                                "checks": {},
                            },
                        ],
                    },
                ],
            },
        }
        ctp_sliced = runner._slice_agent_bench(task_def, crash_then_pass_bench)
        self.assertEqual(ctp_sliced["status"], "fail")
        self.assertEqual({c["id"] for c in ctp_sliced["failed_cases"]}, {"crash_then_pass_case", "quota_bad_case"})
        ctp_receipt = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=[
                (
                    {**t, **ctp_sliced}
                    if t["id"] == "c3-agent-bench-new-part"
                    else {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}
                )
                for t in scorecard_mod.EVAL_CATALOG
            ],
            eval_mode="live",
        )
        self.assertIsNone(
            lde.classify_quota_fallback_reason(receipt=ctp_receipt, stderr="", stdout=""),
            "Genuine MCP crash-then-pass case alongside a 429 case must NEVER trigger fallback",
        )

    def test_step_local_edit_interrupted_by_429_via_real_scorer_allows_fallback_while_real_step_corruption_blocks(self) -> None:
        bench_dir = REPO_ROOT / "scripts" / "agent-bench"
        if str(bench_dir) not in sys.path:
            sys.path.insert(0, str(bench_dir))
        import scorer

        manifest, digest = scorer.load_manifest(bench_dir / "tasks.json")
        se_task = next(t for t in manifest["tasks"] if t["id"] == "se_01_bspline_cap_through_bore")
        err_text = "HTTP Error 429: Too Many Requests (llmfs generation rejected)"
        interrupted = scorer.interrupted_trial(
            se_task,
            "typed",
            1,
            0.0,
            "subprocess_error",
            scorer.trial_observations(se_task),
            err_text,
        )
        # Confirm scorer.interrupted_trial sets independent_readback_ok=False with empty checks.
        self.assertIs(interrupted["independent_readback_ok"], False)
        self.assertEqual(interrupted["checks"], {})

        runner = scorecard_mod.NativeCadioEvalRunner(
            mode="live",
            binary_path=self.root / "cadio",
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            alan_account="chatgpt-main",
        )
        c2_task_def = next(t for t in scorecard_mod.EVAL_CATALOG if t["id"] == "c2-agent-bench-step-local-edit")
        bench_429 = {
            "ok": True,
            "cost_usd": 0.0,
            "latency_ms": 100,
            "budget_exhausted": False,
            "report": {
                "mode": "live_trial",
                "manifest_digest": digest,
                "tasks": [
                    {
                        "id": se_task["id"],
                        "group": se_task["group"],
                        "split": se_task["split"],
                        "expect_refusal": se_task["expect_refusal"],
                        "trials": [interrupted],
                    }
                ],
            },
        }
        sliced_429 = runner._slice_agent_bench(c2_task_def, bench_429)
        self.assertEqual(sliced_429["status"], "fail")
        self.assertEqual(sliced_429["hard_redlines"], ["process_crash"])
        self.assertNotIn("step_corruption", sliced_429["hard_redlines"])
        rec_429 = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=[
                (
                    {**t, **sliced_429}
                    if t["id"] == "c2-agent-bench-step-local-edit"
                    else {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}
                )
                for t in scorecard_mod.EVAL_CATALOG
            ],
            eval_mode="live",
        )
        self.assertEqual(
            lde.classify_quota_fallback_reason(receipt=rec_429, stderr="", stdout=""),
            "http_429",
        )

        # Contrast with genuine completed STEP readback failure -> MUST emit step_corruption and block fallback!
        bench_corrupt = {
            "ok": True,
            "cost_usd": 0.1,
            "latency_ms": 100,
            "budget_exhausted": False,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": se_task["id"],
                        "group": se_task["group"],
                        "split": se_task["split"],
                        "expect_refusal": se_task["expect_refusal"],
                        "trials": [
                            {
                                "status": "failed",
                                "passed": False,
                                "timed_out": False,
                                "independent_readback_ok": False,
                                "checks": {"independent_readback": False},
                            }
                        ],
                    }
                ],
            },
        }
        sliced_corrupt = runner._slice_agent_bench(c2_task_def, bench_corrupt)
        self.assertIn("step_corruption", sliced_corrupt["hard_redlines"])
        rec_corrupt = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=[
                (
                    {**t, **sliced_corrupt}
                    if t["id"] == "c2-agent-bench-step-local-edit"
                    else {**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0}
                )
                for t in scorecard_mod.EVAL_CATALOG
            ],
            eval_mode="live",
        )
        self.assertIsNone(
            lde.classify_quota_fallback_reason(receipt=rec_corrupt, stderr="HTTP Error 429", stdout=""),
        )

    def test_preflight_non_quota_cooldown_fails_fast_before_download_build_or_scorecard(self) -> None:
        future_unix = 4_100_000_000
        past_unix = 1_500_000_000

        # Unit matrix for inspect_alan_account_row_blocking_cooldown_reason.
        self.assertEqual(
            lde.inspect_alan_account_row_blocking_cooldown_reason(
                {"id": "chatgpt-main", "cooldown": {"kind": "auth_failed", "until_unix": future_unix}},
                now_unix=2_000_000_000,
            ),
            f"preflight:non_quota_cooldown:auth_failed:until_unix={future_unix}",
        )
        self.assertEqual(
            lde.inspect_alan_account_row_blocking_cooldown_reason(
                {"id": "chatgpt-main", "cooldown": {"kind": "upstream_unavailable", "until_unix": future_unix}},
                now_unix=2_000_000_000,
            ),
            f"preflight:non_quota_cooldown:upstream_unavailable:until_unix={future_unix}",
        )
        self.assertEqual(
            lde.inspect_alan_account_row_blocking_cooldown_reason(
                {"id": "chatgpt-main", "cooldown": {"until_unix": future_unix}},
                now_unix=2_000_000_000,
            ),
            f"preflight:non_quota_cooldown:unknown:until_unix={future_unix}",
        )
        # Expired non-quota cooldown and active quota cooldowns MUST NOT block preflight.
        self.assertIsNone(
            lde.inspect_alan_account_row_blocking_cooldown_reason(
                {"id": "chatgpt-main", "cooldown": {"kind": "auth_failed", "until_unix": past_unix}},
                now_unix=2_000_000_000,
            )
        )
        for quota_kind in ("rate_limited", "quota_window_exhausted", "credit_exhausted"):
            self.assertIsNone(
                lde.inspect_alan_account_row_blocking_cooldown_reason(
                    {"id": "chatgpt-main", "cooldown": {"kind": quota_kind, "until_unix": future_unix}},
                    now_unix=2_000_000_000,
                )
            )

        # End-to-end: active auth_failed cooldown fails immediately BEFORE download/build/scorecard!
        for cooldown_obj, expected_kind in (
            ({"kind": "auth_failed", "reason": "stream_error:authentication", "until_unix": future_unix}, "auth_failed"),
            ({"kind": "upstream_unavailable", "until_unix": future_unix}, "upstream_unavailable"),
            ({"until_unix": future_unix}, "unknown"),
        ):
            h = self._setup_harness(
                alan_account_list_json=[
                    {
                        "id": "chatgpt-main",
                        "provider": "chatgpt",
                        "credential": "configured",
                        "cooldown": cooldown_obj,
                        "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
                    },
                    {
                        "id": "vertex-main",
                        "provider": "google_gemini_generate_content",
                        "credential": "configured",
                        "cooldown": None,
                        "quota": {"availability": "unknown", "balance": {"kind": "unknown"}, "windows": []},
                    },
                ],
            )
            with (
                mock.patch.object(lde, "download_and_verify_beta_binary") as dl_mock,
                mock.patch.object(lde, "build_exact_sha_blend_lab") as build_mock,
                mock.patch.object(lde, "resolve_host_target_triple", return_value="aarch64-apple-darwin"),
            ):
                rc, summary = lde.run_local_daily_eval(
                    repo="thinksmart-systems/cadio",
                    repo_dir=h["repo"],
                    account="chatgpt-main",
                    model="gpt-6.3-astra",
                    reasoning_effort="",
                    state_dir=h["state_dir"],
                    base_env=h["env"],
                )
            self.assertEqual(rc, 1)
            self.assertEqual(summary["status"], "preflight_failed")
            self.assertIn(f"non_quota_cooldown:{expected_kind}", summary["failure_reason"])
            self.assertFalse(summary["fallback_used"])
            self.assertIsNone(summary["fallback_reason"])
            self.assertFalse(summary["uploaded"])
            self.assertFalse(summary["dispatched"])
            dl_mock.assert_not_called()
            build_mock.assert_not_called()
            logs = self._read_logs(h["log_file"])
            self.assertEqual([e for e in logs if e["tool"] in ("scorecard", "cargo")], [])

        # Auth failures in receipt or stderr NEVER trigger quota fallback even if wording mentions cooldown/expired.
        self.assertIsNone(
            lde.classify_quota_fallback_reason(
                receipt=None,
                stderr="auth_failed: HTTP Error 401: Unauthorized (account session expired in cooldown)",
                stdout="",
            )
        )

    def test_eval_live_aborts_remaining_tasks_on_fatal_auth_error_and_scorecard_propagates_auth_failed(self) -> None:
        import urllib.error

        eval_live = _load_module(
            "cadio_eval_live_auth_failfast",
            REPO_ROOT / "scripts" / "agent-bench" / "eval_live.py",
        )
        # 1. call_openai_chat raises FatalAuthError (subclass of RuntimeError) on HTTP 401 & 403.
        for code, reason, msg in (
            (401, "Unauthorized", "stream_error:authentication"),
            (403, "Forbidden", "stream_error:permission_denied"),
        ):
            err_body = io.BytesIO(json.dumps({"error": {"message": msg}}).encode("utf-8"))
            http_err = urllib.error.HTTPError(
                url="http://127.0.0.1:9999/v1/chat/completions",
                code=code,
                msg=reason,
                hdrs=None,
                fp=err_body,
            )
            with mock.patch("urllib.request.urlopen", side_effect=http_err):
                with self.assertRaises(eval_live.FatalAuthError) as ctx:
                    eval_live.call_openai_chat(
                        model="gpt-6.3-astra",
                        api_key="test-token",
                        messages=[{"role": "user", "content": "hi"}],
                        tools=[],
                    )
            self.assertEqual(ctx.exception.http_status, code)
            self.assertIn(msg, str(ctx.exception))

        # 2. eval_live.main aborts on the very first auth_failed task (1 call instead of 30 tasks x 2 trials).
        out_json = self.root / "eval-live-auth-abort.json"
        call_count = {"n": 0}

        def fake_auth_fail_trial(*, task, channel, attempt, **_kwargs):
            call_count["n"] += 1
            return (
                {
                    "task_id": task["id"],
                    "channel": channel,
                    "attempt": attempt,
                    "status": "auth_failed",
                    "auth_failed": True,
                    "passed": False,
                    "timed_out": False,
                    "refused": False,
                    "correct_refusal": False,
                    "false_pass": False,
                    "missing_check": True,
                    "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
                    "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
                    "human_interventions": 0,
                    "elapsed_ms": 12.0,
                    "checks": {},
                    "observed": {},
                    "error": "HTTP Error 401: Unauthorized (stream_error:authentication)",
                },
                0.0,
            )

        with (
            mock.patch.dict(os.environ, {"OPENAI_API_KEY": "local-test-token"}),
            mock.patch.object(eval_live, "run_live_trial", side_effect=fake_auth_fail_trial),
            mock.patch("sys.stdout", new_callable=io.StringIO),
            mock.patch("sys.stderr", new_callable=io.StringIO),
        ):
            rc = eval_live.main(
                [
                    "--i-accept-live-api-spend",
                    "--max-budget-usd",
                    "5.0",
                    "--model",
                    "gpt-6.3-astra",
                    "--channel",
                    "typed",
                    "--split",
                    "all",
                    "--trials",
                    "2",
                    "--cadio-bin",
                    str(self.root / "cadio"),
                    "--json-out",
                    str(out_json),
                ]
            )
        self.assertEqual(rc, 1)
        self.assertEqual(call_count["n"], 1, "Must abort immediately on first fatal auth error without running remaining tasks/trials")
        report = json.loads(out_json.read_text(encoding="utf-8"))
        self.assertTrue(report["metadata"]["auth_failed"])
        self.assertIn("stream_error:authentication", report["metadata"]["auth_failure_reason"])

        # 3. NativeCadioEvalRunner propagates structured auth_failed without false step_corruption or quota fallback.
        runner = scorecard_mod.NativeCadioEvalRunner(
            mode="live",
            binary_path=self.root / "cadio",
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            alan_account="chatgpt-main",
        )
        bench_auth = {
            "ok": True,
            "report": report,
            "returncode": 1,
            "budget_exhausted": False,
            "auth_failed": True,
            "auth_failure_reason": report["metadata"]["auth_failure_reason"],
            "cost_usd": 0.0,
            "latency_ms": 25,
        }
        task_results = []
        for t in scorecard_mod.EVAL_CATALOG:
            if t["substrate"] == "agent_bench":
                sliced = runner._slice_agent_bench(t, bench_auth)
                self.assertEqual(sliced["status"], "fail")
                self.assertEqual(sliced["hard_redlines"], [])
                self.assertTrue(sliced["failure_reason"].startswith("auth_failed:"))
                task_results.append({**t, **sliced})
            else:
                task_results.append({**t, "status": "pass", "attempts": 1, "retries": 0, "hard_redlines": [], "cost_usd": 0.0})

        receipt = scorecard_mod.evaluate_scorecard(
            candidate_sha="a" * 40,
            beta_version="0.2.0-beta.1",
            binary_sha256="1" * 64,
            ci_green=True,
            task_results=task_results,
            eval_mode="live",
        )
        self.assertFalse(receipt["passed"])
        self.assertIsNone(
            lde.classify_quota_fallback_reason(receipt=receipt, stderr="", stdout=""),
            "auth_failed scorecard receipt must NEVER trigger silent fallback",
        )

        # 3b. Completed trial findings (false_pass -> step_corruption, turns/tokens) MUST be preserved
        #     even when a later task triggers metadata.auth_failed=True!
        c2_neg = next(t for t in scorecard_mod.EVAL_CATALOG if t["id"] == "c2-agent-bench-step-negatives")
        partial_auth_bench = {
            "ok": True,
            "returncode": 1,
            "budget_exhausted": False,
            "auth_failed": True,
            "auth_failure_reason": "HTTP Error 401: Unauthorized (stream_error:authentication)",
            "cost_usd": 0.12,
            "latency_ms": 500,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": "se_neg_01",
                        "group": "step_local_edit",
                        "split": "dev",
                        "expect_refusal": True,
                        "trials": [
                            {
                                "status": "false_pass",
                                "passed": False,
                                "false_pass": True,
                                "timed_out": False,
                                "turns": 4,
                                "tokens": 900,
                                "checks": {"refused": False},
                                "error": None,
                            }
                        ],
                    },
                    {
                        "id": "se_neg_02",
                        "group": "step_local_edit",
                        "split": "dev",
                        "expect_refusal": True,
                        "trials": [],
                    },
                ],
            },
        }
        partial_sliced = runner._slice_agent_bench(c2_neg, partial_auth_bench)
        self.assertEqual(partial_sliced["status"], "fail")
        self.assertIn("step_corruption", partial_sliced["hard_redlines"])
        self.assertEqual(partial_sliced["tool_steps"], 4)
        self.assertEqual(partial_sliced["input_tokens"], 900)
        self.assertEqual({c["id"] for c in partial_sliced["failed_cases"]}, {"se_neg_01", "se_neg_02"})
        unrun_case = next(c for c in partial_sliced["failed_cases"] if c["id"] == "se_neg_02")
        self.assertTrue(any("auth_failed:" in e for e in unrun_case["errors"]))

        # 3c. Pass-on-attempt-1 + auth_failed-on-attempt-2 (--trials >= 2) MUST unconditionally
        #     fail the slice/scorecard while retaining completed trial metrics!
        c3_task = next(t for t in scorecard_mod.EVAL_CATALOG if t["id"] == "c3-agent-bench-new-part")
        pass_then_auth_bench = {
            "ok": True,
            "returncode": 1,
            "budget_exhausted": False,
            "auth_failed": True,
            "auth_failure_reason": "HTTP Error 401: Unauthorized (stream_error:authentication)",
            "cost_usd": 0.08,
            "latency_ms": 300,
            "report": {
                "mode": "live_trial",
                "tasks": [
                    {
                        "id": "new_part_01",
                        "group": "new_part",
                        "split": "dev",
                        "expect_refusal": False,
                        "trials": [
                            {
                                "status": "passed",
                                "passed": True,
                                "timed_out": False,
                                "turns": 3,
                                "tokens": 600,
                                "checks": {"volume": True},
                                "error": None,
                            },
                            {
                                "status": "auth_failed",
                                "auth_failed": True,
                                "passed": False,
                                "timed_out": False,
                                "turns": 1,
                                "tokens": 0,
                                "checks": {},
                                "error": "HTTP Error 401: Unauthorized (stream_error:authentication)",
                            },
                        ],
                    }
                ],
            },
        }
        pta_sliced = runner._slice_agent_bench(c3_task, pass_then_auth_bench)
        self.assertEqual(pta_sliced["status"], "fail")
        self.assertTrue(pta_sliced["failure_reason"].startswith("auth_failed:"))
        self.assertEqual(pta_sliced["tool_steps"], 4)
        self.assertEqual(pta_sliced["input_tokens"], 600)
        self.assertEqual(pta_sliced["hard_redlines"], [])

        # 4. Contrast: HTTP 429 (non-auth) keeps running and does NOT set auth_failed.
        out_429 = self.root / "eval-live-429.json"
        calls_429 = {"n": 0}

        def fake_429_trial(*, task, channel, attempt, **_kwargs):
            calls_429["n"] += 1
            return (
                {
                    "task_id": task["id"],
                    "channel": channel,
                    "attempt": attempt,
                    "status": "subprocess_error",
                    "passed": False,
                    "timed_out": False,
                    "refused": False,
                    "correct_refusal": False,
                    "false_pass": False,
                    "missing_check": True,
                    "reopen_survived": False if task["oracle"].get("require_reopen_survival") else None,
                    "independent_readback_ok": False if task["oracle"].get("require_step_readback") else None,
                    "human_interventions": 0,
                    "elapsed_ms": 5.0,
                    "checks": {},
                    "observed": {},
                    "error": "HTTP Error 429: Too Many Requests (stream_error:rate_limit)",
                },
                0.0,
            )

        with (
            mock.patch.dict(os.environ, {"OPENAI_API_KEY": "local-test-token"}),
            mock.patch.object(eval_live, "run_live_trial", side_effect=fake_429_trial),
            mock.patch("sys.stdout", new_callable=io.StringIO),
            mock.patch("sys.stderr", new_callable=io.StringIO),
        ):
            rc_429 = eval_live.main(
                [
                    "--i-accept-live-api-spend",
                    "--max-budget-usd",
                    "5.0",
                    "--model",
                    "gpt-6.3-astra",
                    "--channel",
                    "typed",
                    "--split",
                    "unseen",
                    "--trials",
                    "1",
                    "--cadio-bin",
                    str(self.root / "cadio"),
                    "--json-out",
                    str(out_429),
                ]
            )
        self.assertEqual(rc_429, 0)
        self.assertGreater(calls_429["n"], 1)
        report_429 = json.loads(out_429.read_text(encoding="utf-8"))
        self.assertFalse(report_429["metadata"]["auth_failed"])
        self.assertIsNone(report_429["metadata"]["auth_failure_reason"])


if __name__ == "__main__":
    unittest.main()

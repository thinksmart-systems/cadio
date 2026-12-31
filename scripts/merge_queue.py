#!/usr/bin/env python3
"""Single-writer local Merge Queue for Cadio with fcntl locking, core-solo isolation, and O(log N) bisect."""

from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import errno
import fcntl
import hashlib
import json
import os
import re
import secrets
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Iterator

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from blind_review import load_flagship_allowlist, verify_blind_review_receipt  # noqa: E402
import github_app_auth  # noqa: E402

QUEUE_SCHEMA_VERSION = 1
MAX_BATCH_SIZE = 3
MAX_PUSH_RETRIES = 3
DEFAULT_REMOTE = "origin"
DEFAULT_MAIN_BRANCH = "main"
DEFAULT_GATE_CMD = "__cadio_default_layer_b__"
MAX_FAILURE_SUMMARY_CHARS = 4000

CORE_PATH_PREFIXES: tuple[str, ...] = (
    "crates/cadio-kernel/",
    "crates/cadio-model/",
    "crates/cadio-exchange/",
    ".github/workflows/",
)
CORE_EXACT_FILES: frozenset[str] = frozenset({
    "Cargo.toml",
    "Cargo.lock",
    "scripts/merge_queue.py",
    "scripts/github_app_auth.py",
    "scripts/blind_review.py",
})
GIT_ENV_OVERRIDES = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)
SAFE_GIT_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]*$")


class AdmissionError(RuntimeError):
    """Fail-closed admission error for blind-review or range violations."""


class LockContentionError(RuntimeError):
    """Raised when another writer already holds the exclusive queue lock."""


def clean_git_env(base_env: dict[str, str] | None = None) -> dict[str, str]:
    env = dict(base_env if base_env is not None else os.environ)
    for key in GIT_ENV_OVERRIDES:
        env.pop(key, None)
    return env


def assert_safe_git_name(label: str, value: str) -> str:
    if (
        not isinstance(value, str)
        or not value.strip()
        or value.startswith("-")
        or ".." in value
        or not SAFE_GIT_NAME_RE.match(value)
    ):
        raise ValueError(f"invalid {label}: {value!r}")
    return value


def run_git(
    repo: str,
    args: list[str],
    *,
    allow_fail: bool = False,
    env: dict[str, str] | None = None,
) -> dict[str, Any]:
    res = subprocess.run(
        ["git", "-C", repo, *args],
        env=clean_git_env(env),
        capture_output=True,
        text=True,
    )
    ok = res.returncode == 0
    if not ok and not allow_fail:
        detail = (res.stderr or res.stdout or f"exit {res.returncode}").strip()
        raise RuntimeError(f"git {' '.join(args)} failed (exit {res.returncode}): {detail}")
    return {"ok": ok, "returncode": res.returncode, "stdout": res.stdout, "stderr": res.stderr}


def resolve_repo_root(repo: str) -> str:
    return os.path.realpath(run_git(repo, ["rev-parse", "--show-toplevel"])["stdout"].strip())


def resolve_repo_common_dir(repo_root: str) -> str:
    raw = run_git(repo_root, ["rev-parse", "--git-common-dir"])["stdout"].strip()
    return os.path.realpath(os.path.join(repo_root, raw))


def resolve_commit(repo_root: str, ref: str) -> str:
    return run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{ref}^{{commit}}"])["stdout"].strip()


def resolve_merge_base(repo_root: str, a: str, b: str) -> str | None:
    res = run_git(repo_root, ["merge-base", a, b], allow_fail=True)
    return res["stdout"].strip() if res["ok"] and res["stdout"].strip() else None


def is_ancestor(repo_root: str, ancestor: str, descendant: str) -> bool:
    res = run_git(repo_root, ["merge-base", "--is-ancestor", ancestor, descendant], allow_fail=True)
    return res["ok"]


def commit_parents(repo_root: str, sha: str) -> list[str]:
    line = run_git(repo_root, ["rev-list", "--parents", "-n", "1", sha])["stdout"].strip()
    parts = line.split()
    return parts[1:] if len(parts) > 1 else []


def git_committer_args(repo_root: str) -> list[str]:
    name = run_git(repo_root, ["config", "user.name"], allow_fail=True)["stdout"].strip() or "Cadio Merge Queue"
    email = run_git(repo_root, ["config", "user.email"], allow_fail=True)["stdout"].strip() or "merge-queue@cadio.local"
    return ["-c", f"user.name={name}", "-c", f"user.email={email}"]


def reset_worktree_clean(worktree_dir: str, sha: str) -> None:
    run_git(worktree_dir, ["cherry-pick", "--abort"], allow_fail=True)
    run_git(worktree_dir, ["rebase", "--abort"], allow_fail=True)
    run_git(worktree_dir, ["reset", "--hard", sha])
    run_git(worktree_dir, ["clean", "-fd"])


def fetch_remote_main(repo_root: str, remote: str, main_branch: str) -> str:
    assert_safe_git_name("remote", remote)
    assert_safe_git_name("main-branch", main_branch)
    run_git(repo_root, ["fetch", "--no-tags", remote, f"refs/heads/{main_branch}:refs/remotes/{remote}/{main_branch}"])
    return resolve_commit(repo_root, f"refs/remotes/{remote}/{main_branch}")


def resolve_warm_cargo_target_dir(repo_root: str, env: dict[str, str] | None = None) -> str:
    effective_env = env if env is not None else os.environ
    if effective_env.get("CARGO_TARGET_DIR"):
        return os.path.abspath(effective_env["CARGO_TARGET_DIR"])
    res = subprocess.run(
        ["cargo", "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1"],
        cwd=repo_root,
        env=clean_git_env(effective_env),
        capture_output=True,
        text=True,
    )
    if res.returncode == 0 and res.stdout.strip():
        try:
            td = json.loads(res.stdout).get("target_directory")
            if isinstance(td, str) and td.strip():
                return os.path.abspath(td)
        except Exception:
            pass
    return os.path.join(os.path.expanduser("~"), ".cache", "cadio-target")


def _normalize_rel_path(rel_path: str) -> str:
    return re.sub(r"^(?:\./)+", "", rel_path.replace("\\", "/"))


def is_core_path(rel_path: str) -> bool:
    norm = _normalize_rel_path(rel_path)
    if norm in CORE_EXACT_FILES:
        return True
    return any(norm.startswith(prefix) for prefix in CORE_PATH_PREFIXES)


def classify_changed_paths(paths: list[str] | tuple[str, ...]) -> dict[str, Any]:
    cleaned = sorted({_normalize_rel_path(p) for p in paths if p and p.strip()})
    core_paths = [p for p in cleaned if is_core_path(p)]
    is_core = len(core_paths) > 0
    return {
        "is_core": is_core,
        "batch_limit": 1 if is_core else MAX_BATCH_SIZE,
        "max_batch_size": MAX_BATCH_SIZE,
        "core_paths": core_paths,
        "changed_files": cleaned,
    }


def classify_range(repo_root: str, base_ref: str, head_ref: str) -> dict[str, Any]:
    base_sha = resolve_commit(repo_root, base_ref)
    head_sha = resolve_commit(repo_root, head_ref)
    merge_base = resolve_merge_base(repo_root, base_sha, head_sha)
    if not merge_base:
        raise RuntimeError(f"no merge-base between {base_ref} ({base_sha}) and {head_ref} ({head_sha})")
    diff_out = run_git(repo_root, ["diff", "--name-only", "--no-renames", "-z", f"{merge_base}..{head_sha}"])["stdout"]
    files = [f for f in diff_out.split("\0") if f]
    classified = classify_changed_paths(files)
    return {
        "base_ref": base_ref,
        "base_sha": base_sha,
        "head_ref": head_ref,
        "head_sha": head_sha,
        "merge_base": merge_base,
        **classified,
    }


def default_state_dir(repo_root: str, env: dict[str, str] | None = None) -> str:
    effective_env = env if env is not None else os.environ
    common_dir = resolve_repo_common_dir(repo_root)
    repo_hash = hashlib.sha256(common_dir.encode("utf-8")).hexdigest()[:16]
    state_home = effective_env.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state")
    return os.path.join(os.path.abspath(state_home), "cadio-merge-queue", repo_hash)


def write_json_atomic(file_path: str | Path, payload: Any) -> None:
    resolved = Path(file_path).resolve()
    resolved.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = resolved.parent / f".{resolved.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp"
    fd = os.open(tmp_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(json.dumps(payload, indent=2) + "\n")
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_path, resolved)
        try:
            dir_fd = os.open(resolved.parent, os.O_RDONLY)
            try:
                os.fsync(dir_fd)
            finally:
                os.close(dir_fd)
        except OSError:
            pass
    except Exception:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


@contextlib.contextmanager
def queue_lock(state_dir: str, operation: str) -> Iterator[dict[str, Any]]:
    Path(state_dir).mkdir(parents=True, exist_ok=True)
    lock_path = Path(state_dir) / "queue.lock"
    fd = os.open(lock_path, os.O_RDWR | os.O_CREAT, 0o600)
    acquired = False
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            acquired = True
        except OSError as exc:
            if exc.errno in (errno.EACCES, errno.EAGAIN, errno.EWOULDBLOCK):
                holder = ""
                try:
                    os.lseek(fd, 0, os.SEEK_SET)
                    holder = os.read(fd, 4096).decode("utf-8", errors="replace").strip()
                except OSError:
                    pass
                detail = f" (held by {holder})" if holder else ""
                raise LockContentionError(
                    f"merge queue lock at {lock_path} is currently held by another writer{detail}"
                ) from exc
            raise

        meta = {
            "pid": os.getpid(),
            "operation": operation,
            "acquired_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        }
        os.ftruncate(fd, 0)
        os.lseek(fd, 0, os.SEEK_SET)
        os.write(fd, (json.dumps(meta) + "\n").encode("utf-8"))
        os.fsync(fd)
        yield meta
    finally:
        if acquired:
            try:
                os.ftruncate(fd, 0)
                os.fsync(fd)
            except OSError:
                pass
            try:
                fcntl.flock(fd, fcntl.LOCK_UN)
            except OSError:
                pass
        os.close(fd)


def inspect_lock(state_dir: str) -> dict[str, Any] | None:
    lock_path = Path(state_dir) / "queue.lock"
    if not lock_path.exists():
        return None
    fd = os.open(lock_path, os.O_RDWR)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            fcntl.flock(fd, fcntl.LOCK_UN)
            return None
        except OSError as exc:
            if exc.errno in (errno.EACCES, errno.EAGAIN, errno.EWOULDBLOCK):
                raw = os.read(fd, 4096).decode("utf-8", errors="replace").strip()
                try:
                    return json.loads(raw)
                except Exception:
                    return {"raw": raw or "locked"}
            raise
    finally:
        os.close(fd)


def _initial_state(repo_common_dir: str) -> dict[str, Any]:
    return {
        "schema_version": QUEUE_SCHEMA_VERSION,
        "repo_common_dir": repo_common_dir,
        "next_seq": 1,
        "updated_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "stats": {
            "total_gate_runs": 0,
            "total_batches_attempted": 0,
            "total_landed": 0,
            "total_bounced": 0,
        },
        "items": [],
    }


def load_queue_state(state_dir: str, repo_common_dir: str) -> dict[str, Any]:
    state_path = Path(state_dir) / "queue.json"
    if not state_path.exists():
        return _initial_state(repo_common_dir)
    data = json.loads(state_path.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or data.get("schema_version") != QUEUE_SCHEMA_VERSION:
        raise RuntimeError(f"unsupported queue state schema in {state_path}")
    stored_common = data.get("repo_common_dir")
    if stored_common and os.path.realpath(stored_common) != os.path.realpath(repo_common_dir):
        raise RuntimeError(
            f"queue state at {state_path} belongs to {stored_common}, not {repo_common_dir}"
        )
    return data


def save_queue_state(state_dir: str, state: dict[str, Any]) -> None:
    state["updated_at"] = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    write_json_atomic(Path(state_dir) / "queue.json", state)


def _resolve_non_ancestor_commits(
    repo_root: str,
    base_sha: str,
    target_sha: str,
    *,
    exclude_shas: list[str] | tuple[str, ...] = (),
) -> list[str]:
    if is_ancestor(repo_root, target_sha, base_sha):
        return []
    exclude = [base_sha]
    for sha in exclude_shas:
        if sha and sha not in exclude:
            exclude.append(sha)
    out = run_git(repo_root, ["rev-list", "--reverse", target_sha, "--not", *exclude])["stdout"]
    return [line.strip() for line in out.splitlines() if line.strip()]


def _landed_original_shas_on_base(repo_root: str, state: dict[str, Any], base_sha: str) -> list[str]:
    """Return original queued SHAs whose rewritten landed_sha is already on base_sha."""
    shas: list[str] = []
    for entry in state.get("items", []):
        if entry.get("status") != "landed":
            continue
        orig = entry.get("sha")
        landed = entry.get("landed_sha")
        if not isinstance(orig, str) or not isinstance(landed, str):
            continue
        if orig in shas:
            continue
        if is_ancestor(repo_root, landed, base_sha):
            shas.append(orig)
    return shas


def _verify_reviewed_range_coverage(
    repo_root: str, receipt: dict[str, Any], head_sha: str, commits_to_land: list[str]
) -> str:
    receipt_base = receipt.get("base_sha", "")
    if not isinstance(receipt_base, str) or not receipt_base.strip():
        raise AdmissionError("blind-review receipt is missing base_sha")
    reviewed_mb = resolve_merge_base(repo_root, receipt_base, head_sha)
    if not reviewed_mb:
        raise AdmissionError(f"cannot resolve reviewed merge-base for receipt ({receipt_base}..{head_sha})")
    reviewed_set = set(_resolve_non_ancestor_commits(repo_root, reviewed_mb, head_sha))
    unreviewed = [sha for sha in commits_to_land if sha not in reviewed_set]
    if unreviewed:
        raise AdmissionError(
            f"blind-review receipt covers {reviewed_mb[:12]}..{head_sha[:12]}, missing commit(s): "
            + ", ".join(s[:12] for s in unreviewed)
        )
    return reviewed_mb


def _resolve_default_enqueue_base(repo_root: str, remote: str, main_branch: str) -> str:
    for ref in (f"refs/remotes/{remote}/{main_branch}", f"refs/heads/{main_branch}"):
        res = run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{ref}^{{commit}}"], allow_fail=True)
        if res["ok"] and res["stdout"].strip():
            return res["stdout"].strip()
    raise AdmissionError(f"could not resolve base ref ({remote}/{main_branch} or {main_branch}); pass --base")


def enqueue_item(
    *,
    repo: str,
    branch: str,
    receipt_path: str,
    sha: str | None = None,
    base: str | None = None,
    state_dir: str | None = None,
    remote: str = DEFAULT_REMOTE,
    main_branch: str = DEFAULT_MAIN_BRANCH,
    allowlist_path: str | None = None,
) -> dict[str, Any]:
    assert_safe_git_name("branch", branch)
    assert_safe_git_name("remote", remote)
    assert_safe_git_name("main-branch", main_branch)
    repo_root = resolve_repo_root(repo)
    repo_common_dir = resolve_repo_common_dir(repo_root)
    resolved_state_dir = os.path.abspath(state_dir) if state_dir else default_state_dir(repo_root)

    if not receipt_path or not os.path.isfile(receipt_path):
        raise AdmissionError(f"blind-review receipt not found: {receipt_path}")
    try:
        receipt_data = json.loads(Path(receipt_path).read_text(encoding="utf-8"))
    except Exception as exc:
        raise AdmissionError(f"failed to parse blind-review receipt {receipt_path}: {exc}") from exc

    branch_res = run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{branch}^{{commit}}"], allow_fail=True)
    if not branch_res["ok"] or not branch_res["stdout"].strip():
        raise AdmissionError(f"branch {branch!r} does not exist or is not a commit")
    branch_sha = branch_res["stdout"].strip()
    candidate_sha = resolve_commit(repo_root, sha) if sha else branch_sha
    if sha and not is_ancestor(repo_root, candidate_sha, branch_sha):
        raise AdmissionError(
            f"--sha {candidate_sha} is not an ancestor of branch {branch} ({branch_sha})"
        )

    allowlist = load_flagship_allowlist(config_path=allowlist_path)
    verification = verify_blind_review_receipt(receipt_data, candidate_sha, allowlist=allowlist)
    if not verification["ok"]:
        raise AdmissionError("blind-review receipt rejected: " + "; ".join(verification["errors"]))

    base_sha = resolve_commit(repo_root, base) if base else _resolve_default_enqueue_base(repo_root, remote, main_branch)

    with queue_lock(resolved_state_dir, "enqueue"):
        state = load_queue_state(resolved_state_dir, repo_common_dir)
        for existing in state["items"]:
            if existing["sha"] == candidate_sha and existing["status"] == "queued":
                return {"action": "already_queued", "item": existing, "state_dir": resolved_state_dir}
            if existing["sha"] == candidate_sha and existing["status"] == "landed":
                return {"action": "already_landed", "item": existing, "state_dir": resolved_state_dir}

        commit_shas = _resolve_non_ancestor_commits(repo_root, base_sha, candidate_sha)
        if not commit_shas:
            raise AdmissionError(f"candidate {candidate_sha[:12]} ({branch}) has no commits ahead of base {base_sha[:12]}")
        merges = run_git(repo_root, ["rev-list", "--merges", f"{base_sha}..{candidate_sha}"])["stdout"].strip()
        if merges:
            raise AdmissionError(
                f"merge commit(s) are forbidden in linear merge queue ({base_sha[:12]}..{candidate_sha[:12]}): "
                + ", ".join(line[:12] for line in merges.splitlines() if line.strip())
            )

        reviewed_mb = _verify_reviewed_range_coverage(repo_root, receipt_data, candidate_sha, commit_shas)
        classification = classify_range(repo_root, base_sha, candidate_sha)

        seq = int(state.get("next_seq", 1))
        state["next_seq"] = seq + 1
        now_iso = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        item = {
            "id": f"mq-{seq}-{candidate_sha[:8]}",
            "branch": branch,
            "sha": candidate_sha,
            "base_sha": base_sha,
            "reviewed_merge_base": reviewed_mb,
            "commit_shas": commit_shas,
            "classification": {
                "is_core": classification["is_core"],
                "batch_limit": classification["batch_limit"],
                "core_paths": classification["core_paths"],
                "changed_files": classification["changed_files"],
            },
            "receipt": {
                "path": os.path.abspath(receipt_path),
                "schema_version": receipt_data["schema_version"],
                "head_sha": receipt_data["head_sha"],
                "base_sha": receipt_data["base_sha"],
                "builder_model": receipt_data["builder_model"],
                "builder_family": receipt_data["builder_family"],
                "reviewer_model": receipt_data["reviewer_model"],
                "reviewer_family": receipt_data["reviewer_family"],
                "reviewer_flagship": receipt_data["reviewer_flagship"],
                "rounds": receipt_data["rounds"],
                "decision": receipt_data["decision"],
                "isolation": receipt_data["isolation"],
                "created_at": receipt_data.get("created_at"),
            },
            "status": "queued",
            "enqueued_at": now_iso,
            "updated_at": now_iso,
            "landed_sha": None,
            "bounce_reason": None,
            "failure_summary": None,
            "gate_runs": 0,
        }
        state["items"].append(item)
        save_queue_state(resolved_state_dir, state)
        return {"action": "enqueued", "item": item, "state_dir": resolved_state_dir}


def select_next_batch(queued_items: list[dict[str, Any]]) -> list[dict[str, Any]]:
    if not queued_items:
        return []
    first = queued_items[0]
    if first.get("classification", {}).get("is_core"):
        return [first]
    batch: list[dict[str, Any]] = []
    for item in queued_items:
        if item.get("classification", {}).get("is_core"):
            break
        batch.append(item)
        if len(batch) >= MAX_BATCH_SIZE:
            break
    return batch


def _truncate_summary(text: str, max_chars: int = MAX_FAILURE_SUMMARY_CHARS) -> str:
    cleaned = str(text or "").strip()
    if len(cleaned) <= max_chars:
        return cleaned
    return f"...[truncated]...\n{cleaned[-max_chars:]}"


def _classify_item_against_base(
    repo_root: str, base_sha: str, item: dict[str, Any], *, landed_orig_shas: list[str] | tuple[str, ...] = ()
) -> dict[str, Any]:
    exists = run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{item['sha']}^{{commit}}"], allow_fail=True)
    if not exists["ok"]:
        return item["classification"]
    commits = _resolve_non_ancestor_commits(repo_root, base_sha, item["sha"], exclude_shas=landed_orig_shas)
    if not commits:
        return item["classification"]
    files: list[str] = []
    for c_sha in commits:
        out = run_git(
            repo_root,
            ["diff-tree", "--no-commit-id", "--name-only", "-r", "-z", "--no-renames", "--root", "-m", "--first-parent", c_sha],
            allow_fail=True,
        )["stdout"]
        files.extend(f for f in out.split("\0") if f)
    classified = classify_changed_paths(files)
    return {
        "is_core": classified["is_core"],
        "batch_limit": classified["batch_limit"],
        "core_paths": classified["core_paths"],
        "changed_files": classified["changed_files"],
    }


def _verify_commits_covered_by_receipt(repo_root: str, item: dict[str, Any], commits: list[str]) -> dict[str, Any]:
    receipt = item.get("receipt") or {}
    if (
        receipt.get("head_sha") != item["sha"]
        or receipt.get("decision") != "approve"
        or not isinstance(receipt.get("base_sha"), str)
        or not receipt["base_sha"].strip()
    ):
        return {
            "ok": False,
            "reason": "invalid_receipt_binding",
            "summary": f"queued item {item['id']} receipt head_sha/base_sha/decision is invalid for {item['sha']}",
        }
    reviewed_mb = item.get("reviewed_merge_base") or resolve_merge_base(repo_root, receipt["base_sha"], item["sha"])
    if not reviewed_mb:
        return {
            "ok": False,
            "reason": "unreviewed_commits",
            "summary": f"cannot resolve reviewed merge-base for {item['id']}",
        }
    reviewed_set = set(_resolve_non_ancestor_commits(repo_root, reviewed_mb, item["sha"]))
    unreviewed = [c for c in commits if c not in reviewed_set]
    if unreviewed:
        return {
            "ok": False,
            "reason": "unreviewed_commits",
            "summary": f"queued item {item['id']} would replay unreviewed commit(s): {', '.join(unreviewed)}",
        }
    return {"ok": True}


def _apply_single_item_linearly(
    repo_root: str,
    worktree_dir: str,
    remote_base_sha: str,
    current_head: str,
    item: dict[str, Any],
    *,
    landed_orig_shas: list[str] | tuple[str, ...] = (),
    batch_orig_shas: list[str] | tuple[str, ...] = (),
) -> dict[str, Any]:
    exists = run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{item['sha']}^{{commit}}"], allow_fail=True)
    if not exists["ok"]:
        return {
            "status": "conflict",
            "reason": "missing_commit",
            "summary": f"queued commit {item['sha']} ({item['branch']}) is no longer present in the repository",
        }
    non_ancestor_remote = _resolve_non_ancestor_commits(
        repo_root, remote_base_sha, item["sha"], exclude_shas=landed_orig_shas
    )
    if not non_ancestor_remote:
        return {"status": "already_on_main", "head_sha": remote_base_sha}

    coverage = _verify_commits_covered_by_receipt(repo_root, item, non_ancestor_remote)
    if not coverage["ok"]:
        return {"status": "conflict", "reason": coverage["reason"], "summary": coverage["summary"]}

    commits = _resolve_non_ancestor_commits(
        repo_root, current_head, item["sha"], exclude_shas=[*landed_orig_shas, *batch_orig_shas]
    )
    if not commits:
        return {"status": "subsumed_by_batch", "head_sha": current_head}

    head = current_head
    cfg_args = git_committer_args(worktree_dir)
    for c_sha in commits:
        parents = commit_parents(repo_root, c_sha)
        if len(parents) != 1:
            reset_worktree_clean(worktree_dir, current_head)
            return {
                "status": "conflict",
                "reason": "merge_commit_rejected",
                "summary": f"commit {c_sha} has {len(parents)} parents; only linear single-parent commits are allowed",
            }
        if parents[0] == head:
            run_git(worktree_dir, ["reset", "--hard", c_sha])
            head = c_sha
            continue
        pick = run_git(worktree_dir, [*cfg_args, "cherry-pick", "--no-edit", c_sha], allow_fail=True)
        if pick["ok"]:
            head = resolve_commit(worktree_dir, "HEAD")
            continue
        combined = f"{pick['stderr']}\n{pick['stdout']}"
        unmerged = [line.strip() for line in run_git(worktree_dir, ["diff", "--name-only", "--diff-filter=U"], allow_fail=True)["stdout"].splitlines() if line.strip()]
        if not unmerged and re.search(r"previous cherry-pick is now empty|nothing to commit", combined, re.IGNORECASE):
            run_git(worktree_dir, ["cherry-pick", "--skip"], allow_fail=True)
            head = resolve_commit(worktree_dir, "HEAD")
            continue
        reset_worktree_clean(worktree_dir, current_head)
        conflict_detail = f"unmerged file(s): {', '.join(unmerged)}" if unmerged else _truncate_summary(combined, 1000)
        return {
            "status": "conflict",
            "reason": "merge_conflict",
            "summary": f"linear cherry-pick conflict on {c_sha[:12]} ({item['branch']}): {conflict_detail}",
        }
    return {"status": "applied", "head_sha": head}


def _apply_items_to_worktree(
    repo_root: str,
    worktree_dir: str,
    base_sha: str,
    items: list[dict[str, Any]],
    *,
    landed_orig_shas: list[str] | tuple[str, ...] = (),
) -> dict[str, Any]:
    reset_worktree_clean(worktree_dir, base_sha)
    head_sha = base_sha
    applied: list[dict[str, Any]] = []
    batch_orig_shas: list[str] = []
    already_on_main: list[dict[str, Any]] = []
    bounced_conflicts: list[dict[str, Any]] = []
    deferred_conflicts: list[dict[str, Any]] = []

    for item in items:
        head_before = head_sha
        outcome = _apply_single_item_linearly(
            repo_root,
            worktree_dir,
            base_sha,
            head_before,
            item,
            landed_orig_shas=landed_orig_shas,
            batch_orig_shas=batch_orig_shas,
        )
        status = outcome["status"]
        if status == "already_on_main":
            already_on_main.append({"item": item, "head_sha": outcome["head_sha"]})
        elif status in ("applied", "subsumed_by_batch"):
            head_sha = outcome["head_sha"]
            applied.append({"item": item, "head_sha": head_sha})
            batch_orig_shas.append(item["sha"])
        elif outcome.get("reason") != "merge_conflict" or head_before == base_sha:
            bounced_conflicts.append({
                "item": item,
                "reason": outcome.get("reason", "merge_conflict"),
                "summary": outcome.get("summary", ""),
            })
        else:
            deferred_conflicts.append(item)

    return {
        "applied": applied,
        "already_on_main": already_on_main,
        "bounced_conflicts": bounced_conflicts,
        "deferred_conflicts": deferred_conflicts,
        "head_sha": head_sha,
    }


def _build_gate_env(ctx: dict[str, Any], base_sha: str, candidate_sha: str, items: list[dict[str, Any]]) -> dict[str, str]:
    env = clean_git_env(os.environ)
    env.setdefault("CARGO_TARGET_DIR", ctx["warm_cargo_target_dir"])
    env["CADIO_MQ_CANDIDATE_SHA"] = candidate_sha
    env["CADIO_MQ_BASE_SHA"] = base_sha
    env["CADIO_MQ_BATCH_SIZE"] = str(len(items))
    env["CADIO_MQ_ITEM_SHAS"] = ",".join(i["sha"] for i in items)
    env["CADIO_MQ_IS_CORE"] = "1" if any(i.get("classification", {}).get("is_core") for i in items) else "0"
    return env


def _extract_kernel_test_executable(cargo_json_stdout: str) -> str:
    executables: list[str] = []
    for line in cargo_json_stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except Exception:
            continue
        if msg.get("reason") != "compiler-artifact":
            continue
        target = msg.get("target") or {}
        profile = msg.get("profile") or {}
        kinds = target.get("kind") or []
        name = target.get("name")
        executable = msg.get("executable")
        if (
            name in ("cadio_kernel", "cadio-kernel")
            and isinstance(kinds, list)
            and any(k in ("lib", "rlib") for k in kinds)
            and profile.get("test") is True
            and isinstance(executable, str)
            and executable
        ):
            executables.append(executable)
    if len(executables) != 1:
        raise RuntimeError(f"expected 1 cadio-kernel test executable, got {len(executables)}")
    return executables[0]


def _build_kernel_bench_binary(worktree_dir: str, env: dict[str, str], out_path: Path) -> str:
    res = subprocess.run(
        [
            "cargo",
            "test",
            "--no-run",
            "--offline",
            "--locked",
            "-p",
            "cadio-kernel",
            "--lib",
            "--message-format=json-render-diagnostics",
        ],
        cwd=worktree_dir,
        env=env,
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        detail = (res.stderr or res.stdout or f"exit {res.returncode}").strip()
        raise RuntimeError(f"failed to compile cadio-kernel test binary for ABBA: {detail}")
    exe_path = _extract_kernel_test_executable(res.stdout)
    shutil.copy2(exe_path, out_path)
    os.chmod(out_path, 0o755)
    return str(out_path)


def _run_default_core_abba(worktree_dir: str, env: dict[str, str]) -> dict[str, Any]:
    if env.get("CADIO_MQ_ABBA_BASE_CMD") and env.get("CADIO_MQ_ABBA_HEAD_CMD"):
        res = subprocess.run(
            [
                sys.executable,
                "scripts/abba_bench.py",
                "--base-cmd",
                env["CADIO_MQ_ABBA_BASE_CMD"],
                "--head-cmd",
                env["CADIO_MQ_ABBA_HEAD_CMD"],
            ],
            cwd=worktree_dir,
            env=env,
            capture_output=True,
            text=True,
        )
        combined = "\n".join(part for part in (res.stdout, res.stderr) if part).strip()
        return {"ok": res.returncode == 0, "returncode": res.returncode, "output": combined}

    base_sha = env["CADIO_MQ_BASE_SHA"]
    tmp_dir = Path(tempfile.mkdtemp(prefix="cadio-mq-abba-"))
    base_wt = tmp_dir / "base-wt"
    base_wt_created = False
    try:
        head_bin = _build_kernel_bench_binary(worktree_dir, env, tmp_dir / "kernel-head")
        run_git(worktree_dir, ["worktree", "add", "--detach", str(base_wt), base_sha], env=env)
        base_wt_created = True
        base_bin = _build_kernel_bench_binary(str(base_wt), env, tmp_dir / "kernel-base")
        res = subprocess.run(
            [
                sys.executable,
                "scripts/abba_bench.py",
                "--base-cmd",
                f"{shlex.quote(base_bin)} --test-threads=1 --quiet",
                "--head-cmd",
                f"{shlex.quote(head_bin)} --test-threads=1 --quiet",
                "--pairs",
                env.get("CADIO_MQ_ABBA_PAIRS", "2"),
                "--warmup",
                env.get("CADIO_MQ_ABBA_WARMUP", "1"),
            ],
            cwd=worktree_dir,
            env=env,
            capture_output=True,
            text=True,
        )
        combined = "\n".join(part for part in (res.stdout, res.stderr) if part).strip()
        return {"ok": res.returncode == 0, "returncode": res.returncode, "output": combined}
    except Exception as exc:
        return {"ok": False, "returncode": 1, "output": str(exc)}
    finally:
        if base_wt_created:
            run_git(worktree_dir, ["worktree", "remove", "--force", str(base_wt)], allow_fail=True, env=env)
        shutil.rmtree(tmp_dir, ignore_errors=True)


def _run_default_layer_b_gate(worktree_dir: str, env: dict[str, str]) -> dict[str, Any]:
    """Run Cadio's default Layer B gate: quality + zero-work + diff-mutants + e2e + core ABBA."""
    base_sha = env["CADIO_MQ_BASE_SHA"]
    is_core = env.get("CADIO_MQ_IS_CORE") == "1"
    steps: list[tuple[str, list[str]]] = [
        ("static-checks", ["just", "static-checks"]),
        ("verify-changed", [sys.executable, "scripts/verify-changed.py", "--base", base_sha, "--skip-static"]),
    ]
    mutants_cmd = [sys.executable, "scripts/diff_mutants.py", "--base", base_sha, "--head", "HEAD"]
    if env.get("CADIO_MQ_REQUIRE_MUTANTS", "0") != "1":
        mutants_cmd.append("--allow-missing-tool")
    steps.append(("diff-mutants", mutants_cmd))

    if (Path(worktree_dir) / "scripts" / "run_golden_e2e.py").exists():
        steps.append(("golden-e2e", ["just", "e2e"]))
    else:
        steps.append(("test-fast", ["just", "test-fast"]))

    logs: list[str] = []
    for label, cmd in steps:
        res = subprocess.run(cmd, cwd=worktree_dir, env=env, capture_output=True, text=True)
        combined = "\n".join(part for part in (res.stdout, res.stderr) if part).strip()
        if res.returncode != 0:
            return {
                "ok": False,
                "returncode": res.returncode,
                "summary": _truncate_summary(f"Layer B stage `{label}` failed (exit {res.returncode})\n{combined}"),
            }
        if combined:
            logs.append(f"[{label}] ok")

    if is_core and env.get("CADIO_MQ_SKIP_ABBA", "0") != "1":
        abba = _run_default_core_abba(worktree_dir, env)
        if not abba["ok"]:
            return {
                "ok": False,
                "returncode": abba["returncode"],
                "summary": _truncate_summary(f"Layer B stage `core-abba` failed (exit {abba['returncode']})\n{abba['output']}"),
            }
        logs.append("[core-abba] ok")

    return {"ok": True, "returncode": 0, "summary": "\n".join(logs)}


def _run_gate_command(ctx: dict[str, Any], base_sha: str, candidate_sha: str, items: list[dict[str, Any]]) -> dict[str, Any]:
    env = _build_gate_env(ctx, base_sha, candidate_sha, items)
    started = time.perf_counter()
    if ctx["gate_cmd"] == DEFAULT_GATE_CMD:
        out = _run_default_layer_b_gate(ctx["worktree_dir"], env)
        return {**out, "duration_ms": round((time.perf_counter() - started) * 1000)}

    res = subprocess.run(
        ["/bin/sh", "-c", ctx["gate_cmd"]],
        cwd=ctx["worktree_dir"],
        env=env,
        capture_output=True,
        text=True,
    )
    duration_ms = round((time.perf_counter() - started) * 1000)
    combined = "\n".join(part for part in (res.stdout, res.stderr) if part).strip()
    ok = res.returncode == 0
    summary = "" if ok else _truncate_summary(f"gate exited with code {res.returncode}" + (f"\n{combined}" if combined else ""))
    return {"ok": ok, "returncode": res.returncode, "duration_ms": duration_ms, "summary": summary}


def _verify_linear_ff_invariant(worktree_dir: str, base_sha: str, candidate_sha: str) -> None:
    if not is_ancestor(worktree_dir, base_sha, candidate_sha):
        raise RuntimeError(f"refusing non-fast-forward push: base {base_sha} is not an ancestor of {candidate_sha}")
    merges = run_git(worktree_dir, ["rev-list", "--merges", f"{base_sha}..{candidate_sha}"])["stdout"].strip()
    if merges:
        raise RuntimeError(f"refusing push containing merge commit(s) between {base_sha} and {candidate_sha}: {merges}")


def _resolve_remote_push_url(worktree_dir: str, remote: str) -> str:
    res = run_git(worktree_dir, ["remote", "get-url", "--push", remote], allow_fail=True)
    if res["ok"] and res["stdout"].strip():
        return res["stdout"].strip()
    fallback = run_git(worktree_dir, ["remote", "get-url", remote], allow_fail=True)
    return fallback["stdout"].strip() if fallback["ok"] else ""


def _range_touches_workflows(worktree_dir: str, base_sha: str, candidate_sha: str) -> bool:
    diff_res = run_git(
        worktree_dir,
        ["diff", "--name-only", "--no-renames", "-z", f"{base_sha}..{candidate_sha}"],
        allow_fail=True,
    )
    if not diff_res["ok"]:
        return False
    for raw_path in diff_res["stdout"].split("\0"):
        if raw_path and _normalize_rel_path(raw_path).startswith(".github/workflows/"):
            return True
    return False


def _push_linear_ff(
    worktree_dir: str,
    remote: str,
    main_branch: str,
    candidate_sha: str,
    *,
    base_sha: str | None = None,
) -> dict[str, Any]:
    # Strictly linear fast-forward push: NEVER --force, NEVER '+' refspec.
    refspec = f"{candidate_sha}:refs/heads/{main_branch}"
    remote_url = _resolve_remote_push_url(worktree_dir, remote)
    gh_repo = github_app_auth.parse_github_repo_from_remote_url(remote_url)
    app_cfg = github_app_auth.load_merge_queue_app_config() if gh_repo is not None else None

    if app_cfg is not None and gh_repo is not None:
        owner, repo_name = gh_repo
        touches_workflows = bool(base_sha and _range_touches_workflows(worktree_dir, base_sha, candidate_sha))
        token = github_app_auth.mint_github_app_installation_token(
            app_id=app_cfg["app_id"],
            private_key_path=app_cfg["private_key_path"],
            keychain_service=app_cfg["keychain_service"],
            keychain_account=app_cfg["keychain_account"],
            owner=owner,
            repo=repo_name,
            installation_id=app_cfg["installation_id"],
            include_workflows=touches_workflows,
            api_url=app_cfg["api_url"],
        )
        https_url = f"https://github.com/{owner}/{repo_name}.git"
        with github_app_auth.ephemeral_git_askpass(token) as askpass_env:
            push_env = clean_git_env(os.environ)
            push_env.update(askpass_env)
            res = run_git(
                worktree_dir,
                [
                    "-c",
                    "credential.helper=",
                    "-c",
                    "http.extraheader=",
                    "-c",
                    "http.https://github.com/.extraheader=",
                    "-c",
                    f"core.askPass={askpass_env['GIT_ASKPASS']}",
                    "push",
                    https_url,
                    refspec,
                ],
                allow_fail=True,
                env=push_env,
            )
        if res["ok"]:
            run_git(
                worktree_dir,
                ["update-ref", f"refs/remotes/{remote}/{main_branch}", candidate_sha],
                allow_fail=True,
            )
            return {"ok": True}
        combined = github_app_auth.redact_secrets(f"{res['stderr']}\n{res['stdout']}", [token])
        non_ff = bool(re.search(r"non-fast-forward|fetch first|\[rejected\]", combined, re.IGNORECASE))
        return {"ok": False, "non_fast_forward": non_ff, "stderr": combined.strip()}

    res = run_git(worktree_dir, ["push", remote, refspec], allow_fail=True)
    if res["ok"]:
        return {"ok": True}
    combined = f"{res['stderr']}\n{res['stdout']}"
    non_ff = bool(re.search(r"non-fast-forward|fetch first|\[rejected\]", combined, re.IGNORECASE))
    return {"ok": False, "non_fast_forward": non_ff, "stderr": combined.strip()}


def _persist_if_real(ctx: dict[str, Any]) -> None:
    if not ctx["dry_run"]:
        save_queue_state(ctx["state_dir"], ctx["state"])


def _mark_items_bounced(ctx: dict[str, Any], entries: list[dict[str, Any]]) -> None:
    now = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    for entry in entries:
        item = entry["item"]
        item["status"] = "bounced"
        item["bounce_reason"] = entry["reason"]
        item["failure_summary"] = entry["summary"]
        item["updated_at"] = now
        ctx["state"]["stats"]["total_bounced"] += 1
    if entries:
        _persist_if_real(ctx)


def _mark_items_landed(ctx: dict[str, Any], entries: list[dict[str, Any]]) -> None:
    now = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    for entry in entries:
        item = entry["item"]
        item["status"] = "landed"
        item["landed_sha"] = entry["head_sha"]
        item["bounce_reason"] = None
        item["failure_summary"] = None
        item["updated_at"] = now
        ctx["state"]["stats"]["total_landed"] += 1
    if entries:
        _persist_if_real(ctx)


def _run_batch_with_bisect(
    items: list[dict[str, Any]], base_sha: str, ctx: dict[str, Any], *, skip_combined_check: bool = False
) -> dict[str, Any]:
    if not items:
        return {"base_sha": base_sha, "landed": [], "bounced": [], "deferred": [], "pushed_cleanly": True}

    landed_orig_shas = _landed_original_shas_on_base(ctx["repo_root"], ctx["state"], base_sha)
    applied_res = _apply_items_to_worktree(
        ctx["repo_root"], ctx["worktree_dir"], base_sha, items, landed_orig_shas=landed_orig_shas
    )
    if applied_res["already_on_main"]:
        _mark_items_landed(ctx, applied_res["already_on_main"])
    if applied_res["bounced_conflicts"]:
        _mark_items_bounced(ctx, applied_res["bounced_conflicts"])

    base_landed = [e["item"] for e in applied_res["already_on_main"]]
    base_bounced = [e["item"] for e in applied_res["bounced_conflicts"]]
    base_deferred = list(applied_res["deferred_conflicts"])

    if not applied_res["applied"]:
        return {
            "base_sha": base_sha,
            "landed": base_landed,
            "bounced": base_bounced,
            "deferred": base_deferred,
            "pushed_cleanly": True,
        }

    applied_items = [e["item"] for e in applied_res["applied"]]

    def bisect_slice() -> dict[str, Any]:
        mid = len(applied_items) // 2
        left_items = applied_items[:mid]
        right_items = applied_items[mid:]
        races_before = ctx["external_base_races"]
        left_res = _run_batch_with_bisect(left_items, base_sha, ctx, skip_combined_check=False)
        left_same_tree = (
            left_res["pushed_cleanly"]
            and not left_res["bounced"]
            and not left_res["deferred"]
            and len(left_res["landed"]) == len(left_items)
            and ctx["external_base_races"] == races_before
        )
        right_res = _run_batch_with_bisect(
            right_items,
            left_res["base_sha"],
            ctx,
            skip_combined_check=left_same_tree and len(right_items) > 1,
        )
        return {
            "base_sha": right_res["base_sha"],
            "landed": [*base_landed, *left_res["landed"], *right_res["landed"]],
            "bounced": [*base_bounced, *left_res["bounced"], *right_res["bounced"]],
            "deferred": [*base_deferred, *left_res["deferred"], *right_res["deferred"]],
            "pushed_cleanly": left_res["pushed_cleanly"] and right_res["pushed_cleanly"],
        }

    if skip_combined_check and len(applied_items) > 1:
        return bisect_slice()

    candidate_sha = applied_res["head_sha"]
    gate = _run_gate_command(ctx, base_sha, candidate_sha, applied_items)
    ctx["gate_runs"] += 1
    ctx["state"]["stats"]["total_gate_runs"] += 1
    for item in applied_items:
        item["gate_runs"] = int(item.get("gate_runs", 0)) + 1

    if gate["ok"]:
        _verify_linear_ff_invariant(ctx["worktree_dir"], base_sha, candidate_sha)
        if not ctx["dry_run"]:
            push_res = _push_linear_ff(
                ctx["worktree_dir"], ctx["remote"], ctx["main_branch"], candidate_sha, base_sha=base_sha
            )
            if not push_res["ok"]:
                if push_res.get("non_fast_forward") and ctx["push_retries_remaining"] > 0:
                    ctx["push_retries_remaining"] -= 1
                    ctx["external_base_races"] += 1
                    fresh_base = fetch_remote_main(ctx["repo_root"], ctx["remote"], ctx["main_branch"])
                    retry_res = _run_batch_with_bisect(applied_items, fresh_base, ctx, skip_combined_check=False)
                    return {
                        "base_sha": retry_res["base_sha"],
                        "landed": [*base_landed, *retry_res["landed"]],
                        "bounced": [*base_bounced, *retry_res["bounced"]],
                        "deferred": [*base_deferred, *retry_res["deferred"]],
                        "pushed_cleanly": retry_res["pushed_cleanly"],
                    }
                raise RuntimeError(f"linear fast-forward push failed: {push_res.get('stderr')}")
            ctx["last_landed_sha"] = candidate_sha
        _mark_items_landed(ctx, applied_res["applied"])
        return {
            "base_sha": candidate_sha,
            "landed": [*base_landed, *applied_items],
            "bounced": base_bounced,
            "deferred": base_deferred,
            "pushed_cleanly": True,
        }

    if len(applied_items) == 1:
        _mark_items_bounced(ctx, [{"item": applied_items[0], "reason": "gate_failed", "summary": gate["summary"]}])
        return {
            "base_sha": base_sha,
            "landed": base_landed,
            "bounced": [*base_bounced, applied_items[0]],
            "deferred": base_deferred,
            "pushed_cleanly": True,
        }

    return bisect_slice()


def _run_refresh_dev_command(ctx: dict[str, Any], landed_sha: str) -> dict[str, Any]:
    reset_worktree_clean(ctx["worktree_dir"], landed_sha)
    env = clean_git_env(os.environ)
    env.setdefault("CARGO_TARGET_DIR", ctx["warm_cargo_target_dir"])
    env["CADIO_MQ_LANDED_SHA"] = landed_sha
    env["CADIO_MQ_REPO"] = ctx["repo_root"]
    env["CADIO_MQ_WORKTREE"] = ctx["worktree_dir"]
    res = subprocess.run(
        ["/bin/sh", "-c", ctx["refresh_dev_cmd"]],
        cwd=ctx["worktree_dir"],
        env=env,
        capture_output=True,
        text=True,
    )
    output = "\n".join(part for part in (res.stdout, res.stderr) if part).strip()
    return {
        "ok": res.returncode == 0,
        "status": res.returncode,
        "output": _truncate_summary(output, 2000),
    }


def drain_queue(
    *,
    repo: str,
    state_dir: str | None = None,
    remote: str = DEFAULT_REMOTE,
    main_branch: str = DEFAULT_MAIN_BRANCH,
    gate_cmd: str = DEFAULT_GATE_CMD,
    refresh_dev_cmd: str | None = None,
    dry_run: bool = False,
    max_batches: int | None = None,
) -> dict[str, Any]:
    assert_safe_git_name("remote", remote)
    assert_safe_git_name("main-branch", main_branch)
    if max_batches is not None and (not isinstance(max_batches, int) or max_batches < 1):
        raise ValueError(f"--max-batches must be a positive integer, got {max_batches}")

    repo_root = resolve_repo_root(repo)
    repo_common_dir = resolve_repo_common_dir(repo_root)
    resolved_state_dir = os.path.abspath(state_dir) if state_dir else default_state_dir(repo_root)

    with queue_lock(resolved_state_dir, "drain --dry-run" if dry_run else "drain"):
        state = load_queue_state(resolved_state_dir, repo_common_dir)
        if not any(item["status"] == "queued" for item in state["items"]):
            return {
                "state_dir": resolved_state_dir,
                "dry_run": dry_run,
                "batches": [],
                "landed": [],
                "bounced": [],
                "remaining_queued": 0,
                "gate_runs": 0,
                "refresh_dev": {"invoked": False, "ok": None},
            }

        tmp_parent = tempfile.mkdtemp(prefix="cadio-mq-wt-")
        worktree_dir = os.path.join(tmp_parent, "worktree")
        worktree_created = False
        try:
            current_base_sha = fetch_remote_main(repo_root, remote, main_branch)
            run_git(repo_root, ["worktree", "add", "--detach", worktree_dir, current_base_sha])
            worktree_created = True

            ctx: dict[str, Any] = {
                "repo_root": repo_root,
                "state_dir": resolved_state_dir,
                "state": state,
                "remote": remote,
                "main_branch": main_branch,
                "gate_cmd": gate_cmd,
                "refresh_dev_cmd": refresh_dev_cmd,
                "dry_run": dry_run,
                "worktree_dir": worktree_dir,
                "warm_cargo_target_dir": resolve_warm_cargo_target_dir(repo_root),
                "gate_runs": 0,
                "last_landed_sha": None,
                "push_retries_remaining": MAX_PUSH_RETRIES,
                "external_base_races": 0,
            }

            batch_summaries: list[dict[str, Any]] = []
            all_landed: list[dict[str, Any]] = []
            all_bounced: list[dict[str, Any]] = []

            while max_batches is None or len(batch_summaries) < max_batches:
                queued = [i for i in state["items"] if i["status"] == "queued"]
                if not queued:
                    break
                if not dry_run:
                    current_base_sha = fetch_remote_main(repo_root, remote, main_branch)

                # Drain-time reclassification prevents stacked branches from bypassing core-solo isolation.
                landed_orig = _landed_original_shas_on_base(repo_root, state, current_base_sha)
                for item in queued:
                    item["classification"] = _classify_item_against_base(
                        repo_root, current_base_sha, item, landed_orig_shas=landed_orig
                    )

                batch = select_next_batch(queued)
                batch_start_runs = ctx["gate_runs"]
                state["stats"]["total_batches_attempted"] += 1
                ctx["push_retries_remaining"] = MAX_PUSH_RETRIES

                res = _run_batch_with_bisect(batch, current_base_sha, ctx, skip_combined_check=False)
                current_base_sha = res["base_sha"]
                all_landed.extend(res["landed"])
                all_bounced.extend(res["bounced"])
                batch_summaries.append({
                    "batch_size": len(batch),
                    "is_core": bool(batch[0].get("classification", {}).get("is_core")),
                    "item_ids": [i["id"] for i in batch],
                    "item_shas": [i["sha"] for i in batch],
                    "gate_runs": ctx["gate_runs"] - batch_start_runs,
                    "landed_ids": [i["id"] for i in res["landed"]],
                    "bounced_ids": [i["id"] for i in res["bounced"]],
                    "deferred_ids": [i["id"] for i in res["deferred"]],
                })

            refresh_dev: dict[str, Any] = {"invoked": False, "ok": None}
            if not dry_run and ctx["last_landed_sha"] and refresh_dev_cmd:
                refresh_res = _run_refresh_dev_command(ctx, ctx["last_landed_sha"])
                refresh_dev = {
                    "invoked": True,
                    "landed_sha": ctx["last_landed_sha"],
                    **refresh_res,
                }

            return {
                "state_dir": resolved_state_dir,
                "dry_run": dry_run,
                "remote": remote,
                "main_branch": main_branch,
                "final_head_sha": current_base_sha,
                "batches": batch_summaries,
                "landed": [{"id": i["id"], "branch": i["branch"], "sha": i["sha"], "landed_sha": i["landed_sha"]} for i in all_landed],
                "bounced": [
                    {
                        "id": i["id"],
                        "branch": i["branch"],
                        "sha": i["sha"],
                        "bounce_reason": i["bounce_reason"],
                        "failure_summary": i["failure_summary"],
                    }
                    for i in all_bounced
                ],
                "remaining_queued": sum(1 for i in state["items"] if i["status"] == "queued"),
                "gate_runs": ctx["gate_runs"],
                "refresh_dev": refresh_dev,
            }
        finally:
            if worktree_created:
                run_git(repo_root, ["worktree", "remove", "--force", worktree_dir], allow_fail=True)
            shutil.rmtree(tmp_parent, ignore_errors=True)
            run_git(repo_root, ["worktree", "prune"], allow_fail=True)


def get_queue_status(*, repo: str, state_dir: str | None = None) -> dict[str, Any]:
    repo_root = resolve_repo_root(repo)
    repo_common_dir = resolve_repo_common_dir(repo_root)
    resolved_state_dir = os.path.abspath(state_dir) if state_dir else default_state_dir(repo_root)
    state = load_queue_state(resolved_state_dir, repo_common_dir)
    lock_info = inspect_lock(resolved_state_dir)
    queued = [i for i in state["items"] if i["status"] == "queued"]
    landed = [i for i in state["items"] if i["status"] == "landed"]
    bounced = [i for i in state["items"] if i["status"] == "bounced"]
    return {
        "schema_version": QUEUE_SCHEMA_VERSION,
        "state_dir": resolved_state_dir,
        "repo_common_dir": state["repo_common_dir"],
        "updated_at": state["updated_at"],
        "locked": lock_info is not None,
        "lock": lock_info,
        "counts": {
            "queued": len(queued),
            "landed": len(landed),
            "bounced": len(bounced),
            "total": len(state["items"]),
        },
        "stats": state["stats"],
        "queued": queued,
        "landed": landed,
        "bounced": bounced,
        "items": state["items"],
    }


def _format_status_human(status: dict[str, Any]) -> str:
    lines = [
        f"Cadio Merge Queue ({status['state_dir']})",
        f"Lock: {'held ' + json.dumps(status['lock']) if status['locked'] else 'idle'}",
        f"Counts: {status['counts']['queued']} queued, {status['counts']['landed']} landed, "
        f"{status['counts']['bounced']} bounced ({status['stats']['total_gate_runs']} total gate runs)",
    ]
    for label, items in (("Queued", status["queued"]), ("Landed", status["landed"]), ("Bounced", status["bounced"])):
        if not items:
            continue
        lines.append(f"\n{label}:")
        for item in items:
            mode = "core-solo" if item.get("classification", {}).get("is_core") else "normal"
            suffix = ""
            if label == "Landed" and item.get("landed_sha"):
                suffix = f" -> {item['landed_sha'][:12]}"
            elif label == "Bounced":
                first_line = (item.get("failure_summary") or "").splitlines()[0] if item.get("failure_summary") else ""
                suffix = f" [{item.get('bounce_reason')}] {first_line}".rstrip()
            lines.append(f"  - {item['id']} {item['branch']} ({item['sha'][:12]}, {mode}){suffix}")
    return "\n".join(lines)


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_cls = sub.add_parser("classify", help="Classify core-solo vs batchable diff range")
    p_cls.add_argument("--base", required=True)
    p_cls.add_argument("--head", required=True)
    p_cls.add_argument("--repo", default=os.getcwd())

    p_enq = sub.add_parser("enqueue", help="Validate receipt and enqueue a candidate branch")
    p_enq.add_argument("--branch", required=True)
    p_enq.add_argument("--sha")
    p_enq.add_argument("--base")
    p_enq.add_argument("--receipt", required=True)
    p_enq.add_argument("--state-dir")
    p_enq.add_argument("--repo", default=os.getcwd())
    p_enq.add_argument("--remote", default=DEFAULT_REMOTE)
    p_enq.add_argument("--main-branch", default=DEFAULT_MAIN_BRANCH)
    p_enq.add_argument("--allowlist")
    p_enq.add_argument("--json", action="store_true", dest="as_json")

    p_drn = sub.add_parser("drain", help="Drain queued candidates with linear replay and O(log N) bisect")
    p_drn.add_argument("--state-dir")
    p_drn.add_argument("--repo", default=os.getcwd())
    p_drn.add_argument("--remote", default=DEFAULT_REMOTE)
    p_drn.add_argument("--main-branch", default=DEFAULT_MAIN_BRANCH)
    p_drn.add_argument("--gate-cmd", default=DEFAULT_GATE_CMD)
    p_drn.add_argument("--refresh-dev-cmd")
    p_drn.add_argument("--dry-run", action="store_true")
    p_drn.add_argument("--max-batches", type=int)
    p_drn.add_argument("--json", action="store_true", dest="as_json")

    p_st = sub.add_parser("status", help="Inspect current queue state")
    p_st.add_argument("--state-dir")
    p_st.add_argument("--repo", default=os.getcwd())
    p_st.add_argument("--json", action="store_true", dest="as_json")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    try:
        if args.command == "classify":
            repo_root = resolve_repo_root(args.repo)
            print(json.dumps(classify_range(repo_root, args.base, args.head), indent=2))
            return 0
        if args.command == "enqueue":
            res = enqueue_item(
                repo=args.repo,
                branch=args.branch,
                sha=args.sha,
                base=args.base,
                receipt_path=args.receipt,
                state_dir=args.state_dir,
                remote=args.remote,
                main_branch=args.main_branch,
                allowlist_path=args.allowlist,
            )
            if args.as_json:
                print(json.dumps(res, indent=2))
            else:
                item = res["item"]
                mode = "core-solo" if item["classification"]["is_core"] else f"batch<={MAX_BATCH_SIZE}"
                print(f"{res['action']}: {item['id']} ({item['branch']} @ {item['sha'][:12]}, {mode})")
            return 0
        if args.command == "drain":
            res = drain_queue(
                repo=args.repo,
                state_dir=args.state_dir,
                remote=args.remote,
                main_branch=args.main_branch,
                gate_cmd=args.gate_cmd,
                refresh_dev_cmd=args.refresh_dev_cmd,
                dry_run=args.dry_run,
                max_batches=args.max_batches,
            )
            if args.as_json:
                print(json.dumps(res, indent=2))
            else:
                print(
                    f"Drain complete: {len(res['landed'])} landed, {len(res['bounced'])} bounced, "
                    f"{res['remaining_queued']} queued, {res['gate_runs']} gate run(s)"
                )
            return 0
        if args.command == "status":
            status = get_queue_status(repo=args.repo, state_dir=args.state_dir)
            print(json.dumps(status, indent=2) if args.as_json else _format_status_human(status))
            return 0
    except (AdmissionError, LockContentionError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 2


if __name__ == "__main__":
    sys.exit(main())

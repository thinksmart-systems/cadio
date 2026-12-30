#!/usr/bin/env python3
"""Fail-closed local worktree-private quality stamp for Cadio Lane 3 pre-push reuse."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import secrets
import stat
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

STAMP_VERSION = 1
STAMP_FILENAME = "cadio-quality-stamp.json"
DEFAULT_MAX_AGE_SECONDS = 1800

GIT_ENV_OVERRIDES = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)

GATE_SCRIPT_PATHS = (
    ".githooks/pre-push",
    "justfile",
    "scripts/verify-changed.py",
    "scripts/check-rust-source-size.sh",
    "scripts/check-rust-architecture.sh",
    "scripts/test-governance-scripts.sh",
    "scripts/quality_stamp.py",
)


def _clean_git_env(base_env: dict[str, str] | None = None) -> dict[str, str]:
    env = dict(base_env if base_env is not None else os.environ)
    for key in GIT_ENV_OVERRIDES:
        env.pop(key, None)
    return env


def _run_cmd(cmd: list[str], cwd: str, env: dict[str, str]) -> str:
    res = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    if res.returncode != 0:
        detail = (res.stderr or res.stdout or f"exit {res.returncode}").strip()
        raise RuntimeError(f"{' '.join(cmd)} failed: {detail}")
    return res.stdout.strip()


def resolve_stamp_path(repo_root: str, env: dict[str, str] | None = None) -> str:
    clean_env = _clean_git_env(env)
    git_dir_raw = _run_cmd(["git", "rev-parse", "--git-dir"], cwd=repo_root, env=clean_env)
    git_dir = os.path.abspath(os.path.join(repo_root, git_dir_raw))
    return os.path.join(git_dir, STAMP_FILENAME)


def is_working_tree_clean(repo_root: str, env: dict[str, str] | None = None) -> bool:
    clean_env = _clean_git_env(env)
    out = _run_cmd(["git", "status", "--porcelain=v1", "--untracked-files=normal"], cwd=repo_root, env=clean_env)
    return out == ""


def compute_gate_scripts_sha256(repo_root: str) -> str:
    digest = hashlib.sha256()
    for rel in GATE_SCRIPT_PATHS:
        full = Path(repo_root) / rel
        digest.update(rel.encode("utf-8"))
        digest.update(b"\0")
        if full.is_file() and not full.is_symlink():
            digest.update(b"present\0")
            digest.update(full.read_bytes())
        else:
            digest.update(b"missing\0")
        digest.update(b"\0")
    return digest.hexdigest()


def compute_current_snapshot(
    repo_root: str, *, env: dict[str, str] | None = None, base_ref: str | None = None
) -> dict[str, Any]:
    clean_env = _clean_git_env(env)
    head_sha = _run_cmd(["git", "rev-parse", "--verify", "HEAD^{commit}"], cwd=repo_root, env=clean_env)
    tree_sha = _run_cmd(["git", "rev-parse", "--verify", "HEAD^{tree}"], cwd=repo_root, env=clean_env)
    rustc_version = _run_cmd(["rustc", "--version"], cwd=repo_root, env=clean_env)
    effective_base = base_ref if base_ref is not None else clean_env.get("CADIO_QUALITY_BASE_REF", "")
    return {
        "version": STAMP_VERSION,
        "head_sha": head_sha,
        "tree_sha": tree_sha,
        "rustc_version": rustc_version,
        "gate_scripts_sha256": compute_gate_scripts_sha256(repo_root),
        "base_ref": effective_base,
    }


def _write_json_atomic(file_path: str | Path, payload: Any) -> None:
    resolved = Path(file_path)
    resolved.parent.mkdir(parents=True, exist_ok=True)
    tmp = resolved.parent / f".{resolved.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp"
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(json.dumps(payload, indent=2) + "\n")
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp, resolved)
    except Exception:
        try:
            tmp.unlink(missing_ok=True)
        except OSError:
            pass
        raise


def capture_start_snapshot(
    repo_root: str, out_path: str, *, env: dict[str, str] | None = None, base_ref: str | None = None
) -> dict[str, Any]:
    if not is_working_tree_clean(repo_root, env=env):
        return {"captured": False, "reason": "working tree is not clean at startup"}
    snapshot = compute_current_snapshot(repo_root, env=env, base_ref=base_ref)
    _write_json_atomic(out_path, snapshot)
    return {"captured": True, "snapshot": snapshot}


def clear_quality_stamp(repo_root: str, *, env: dict[str, str] | None = None) -> None:
    try:
        stamp_path = resolve_stamp_path(repo_root, env=env)
        Path(stamp_path).unlink(missing_ok=True)
    except Exception:
        pass


def write_quality_stamp(
    repo_root: str,
    *,
    expected_snapshot_path: str | None = None,
    env: dict[str, str] | None = None,
    base_ref: str | None = None,
    now_epoch: int | None = None,
) -> dict[str, Any]:
    if not is_working_tree_clean(repo_root, env=env):
        clear_quality_stamp(repo_root, env=env)
        return {"written": False, "reason": "working tree is not clean"}

    current = compute_current_snapshot(repo_root, env=env, base_ref=base_ref)
    if expected_snapshot_path:
        try:
            expected = json.loads(Path(expected_snapshot_path).read_text(encoding="utf-8"))
        except Exception as exc:
            clear_quality_stamp(repo_root, env=env)
            return {"written": False, "reason": f"missing or invalid startup snapshot: {exc}"}
        for field in ("version", "head_sha", "tree_sha", "rustc_version", "gate_scripts_sha256", "base_ref"):
            if expected.get(field) != current.get(field):
                clear_quality_stamp(repo_root, env=env)
                return {"written": False, "reason": f"repository state changed during gate run ({field})"}

    stamp = {
        **current,
        "timestamp_epoch": int(now_epoch if now_epoch is not None else time.time()),
    }
    stamp_path = resolve_stamp_path(repo_root, env=env)
    _write_json_atomic(stamp_path, stamp)
    return {"written": True, "stamp_path": stamp_path, "stamp": stamp}


def verify_quality_stamp(
    repo_root: str,
    *,
    expected_head_sha: str | None = None,
    max_age_seconds: int = DEFAULT_MAX_AGE_SECONDS,
    env: dict[str, str] | None = None,
    base_ref: str | None = None,
    now_epoch: int | None = None,
) -> dict[str, Any]:
    try:
        stamp_path = resolve_stamp_path(repo_root, env=env)
    except Exception as exc:
        return {"ok": False, "reason": f"cannot resolve git dir: {exc}"}

    try:
        st = os.lstat(stamp_path)
    except OSError:
        return {"ok": False, "reason": "quality stamp not found"}
    if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
        return {"ok": False, "reason": "quality stamp must be a regular non-symlink file"}

    try:
        stamp = json.loads(Path(stamp_path).read_text(encoding="utf-8"))
    except Exception:
        return {"ok": False, "reason": "quality stamp is unreadable or invalid JSON"}
    if not isinstance(stamp, dict) or stamp.get("version") != STAMP_VERSION:
        return {"ok": False, "reason": "unsupported quality stamp version"}

    if not is_working_tree_clean(repo_root, env=env):
        return {"ok": False, "reason": "working tree is not clean"}

    try:
        current = compute_current_snapshot(repo_root, env=env, base_ref=base_ref)
    except Exception as exc:
        return {"ok": False, "reason": f"failed to snapshot repository state: {exc}"}

    if expected_head_sha and expected_head_sha != current["head_sha"]:
        return {"ok": False, "reason": "pushed commit does not match HEAD"}
    if stamp.get("head_sha") != current["head_sha"]:
        return {"ok": False, "reason": "stamp head_sha does not match HEAD"}
    if stamp.get("tree_sha") != current["tree_sha"]:
        return {"ok": False, "reason": "stamp tree_sha does not match HEAD tree"}
    if stamp.get("rustc_version") != current["rustc_version"]:
        return {"ok": False, "reason": "rustc toolchain version changed since stamp"}
    if stamp.get("gate_scripts_sha256") != current["gate_scripts_sha256"]:
        return {"ok": False, "reason": "quality gate scripts changed since stamp"}
    if (stamp.get("base_ref") or "") != current["base_ref"]:
        return {"ok": False, "reason": "CADIO_QUALITY_BASE_REF changed since stamp"}

    ts = stamp.get("timestamp_epoch")
    if not isinstance(ts, int) or isinstance(ts, bool):
        return {"ok": False, "reason": "invalid stamp timestamp"}
    now = int(now_epoch if now_epoch is not None else time.time())
    age_seconds = now - ts
    if age_seconds < 0:
        return {"ok": False, "reason": "quality stamp timestamp is in the future"}
    if age_seconds > max_age_seconds:
        return {"ok": False, "reason": f"quality stamp expired ({age_seconds}s > {max_age_seconds}s)"}

    return {
        "ok": True,
        "short_sha": current["head_sha"][:9],
        "age_seconds": age_seconds,
        "stamp_path": stamp_path,
        "stamp": stamp,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_cap = sub.add_parser("capture", help="Capture clean startup snapshot before running gate")
    p_cap.add_argument("--repo", default=os.getcwd())
    p_cap.add_argument("--out", required=True)

    p_write = sub.add_parser("write", help="Write verified quality stamp")
    p_write.add_argument("--repo", default=os.getcwd())
    p_write.add_argument("--expected-snapshot")

    p_clear = sub.add_parser("clear", help="Remove existing quality stamp")
    p_clear.add_argument("--repo", default=os.getcwd())

    p_verify = sub.add_parser("verify", help="Verify quality stamp for clean HEAD")
    p_verify.add_argument("--repo", default=os.getcwd())
    p_verify.add_argument("--expected-head")
    p_verify.add_argument("--max-age", type=int, default=DEFAULT_MAX_AGE_SECONDS)

    args = parser.parse_args(argv)
    try:
        if args.command == "capture":
            res = capture_start_snapshot(args.repo, args.out)
            if not res["captured"]:
                print(f"quality-stamp: startup snapshot skipped ({res['reason']})", file=sys.stderr)
            return 0
        if args.command == "write":
            res = write_quality_stamp(args.repo, expected_snapshot_path=args.expected_snapshot)
            if not res["written"]:
                print(f"quality-stamp: skipped ({res['reason']})", file=sys.stderr)
            return 0
        if args.command == "clear":
            clear_quality_stamp(args.repo)
            return 0
        if args.command == "verify":
            res = verify_quality_stamp(
                args.repo,
                expected_head_sha=args.expected_head,
                max_age_seconds=args.max_age if args.max_age > 0 else DEFAULT_MAX_AGE_SECONDS,
            )
            if not res["ok"]:
                print(f"quality-stamp: {res['reason']}", file=sys.stderr)
                return 1
            print(res["short_sha"])
            return 0
    except Exception as exc:
        print(f"quality-stamp: {exc}", file=sys.stderr)
        return 1
    return 2


if __name__ == "__main__":
    sys.exit(main())

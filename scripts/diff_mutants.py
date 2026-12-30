#!/usr/bin/env python3
"""Diff-scoped mutation testing gate (`cargo mutants --in-diff`) for Cadio Layer B."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

GIT_ENV_OVERRIDES = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)

EXIT_CODE_MEANINGS = {
    0: "ok",
    1: "usage_error",
    2: "missed_mutants",
    3: "timeout",
    4: "baseline_failed",
    5: "diff_mismatch",
    6: "invalid_diff",
    70: "internal_error",
}


def clean_git_env(base_env: dict[str, str] | None = None) -> dict[str, str]:
    env = dict(base_env if base_env is not None else os.environ)
    for key in GIT_ENV_OVERRIDES:
        env.pop(key, None)
    return env


def run_git(repo_root: str, args: list[str], *, optional: bool = False) -> str | None:
    res = subprocess.run(
        ["git", *args],
        cwd=repo_root,
        env=clean_git_env(),
        capture_output=True,
        text=True,
    )
    if res.returncode == 0:
        return res.stdout
    if optional:
        return None
    detail = (res.stderr or res.stdout or "").strip()
    raise RuntimeError(f"git {' '.join(args)} failed (exit {res.returncode}): {detail}")


def _parse_toml_string_array(section_text: str, key: str) -> list[str]:
    match = re.search(rf"^[ \t]*{re.escape(key)}\s*=\s*\[([\s\S]*?)\]", section_text, re.MULTILINE)
    if not match:
        return []
    body = re.sub(r"#[^\n]*", "", match.group(1))
    items: list[str] = []
    for m in re.finditer(r'"([^"]+)"|\'([^\']+)\'', body):
        raw = (m.group(1) or m.group(2) or "").replace("\\", "/")
        raw = re.sub(r"^(?:\./)+", "", raw).rstrip("/")
        if raw:
            items.append(raw)
    return items


def parse_workspace_members_from_toml(toml_text: str) -> dict[str, list[str]]:
    section_lines: list[str] = []
    in_workspace = False
    for line in str(toml_text or "").splitlines():
        trimmed = line.strip()
        if re.match(r"^\[{1,2}[A-Za-z0-9_.\"' -]+\]{1,2}(?:\s*#.*)?$", trimmed):
            if in_workspace:
                break
            if re.match(r"^\[workspace\](?:\s*#.*)?$", trimmed):
                in_workspace = True
            continue
        if in_workspace:
            section_lines.append(line)
    section = "\n".join(section_lines)
    return {
        "members": _parse_toml_string_array(section, "members"),
        "exclude": _parse_toml_string_array(section, "exclude"),
    }


def discover_crate_roots(repo_root: str) -> dict[str, Any]:
    root = Path(repo_root)
    root_cargo = root / "Cargo.toml"
    workspace_members: set[str] = set()
    if root_cargo.exists():
        parsed = parse_workspace_members_from_toml(root_cargo.read_text(encoding="utf-8"))
        exclude = set(parsed["exclude"])
        for member in parsed["members"]:
            if "*" not in member:
                if member not in exclude:
                    workspace_members.add(member)
            elif member.endswith("/*") and "*" not in member[:-2]:
                parent = member[:-2]
                parent_abs = root / parent
                if parent_abs.is_dir():
                    for child in sorted(parent_abs.iterdir()):
                        if child.is_dir() and (child / "Cargo.toml").exists():
                            rel = f"{parent}/{child.name}"
                            if rel not in exclude:
                                workspace_members.add(rel)

    standalone: list[str] = []
    tools_dir = root / "tools"
    if tools_dir.is_dir():
        for child in sorted(tools_dir.iterdir()):
            rel = f"tools/{child.name}"
            if child.is_dir() and (child / "Cargo.toml").exists() and rel not in workspace_members:
                standalone.append(rel)

    return {
        "workspace_members": sorted(workspace_members),
        "standalone_crates": sorted(standalone),
    }


def is_production_rust_source(rel_path: str) -> bool:
    norm = re.sub(r"^(?:\./)+", "", rel_path.replace("\\", "/"))
    if not norm.endswith(".rs"):
        return False
    parts = norm.split("/")
    if any(p in ("tests", "benches", "examples", "fuzz") for p in parts):
        return False
    base = parts[-1]
    if base.endswith("_tests.rs") or base.endswith("_test.rs") or base.startswith("test_"):
        return False
    return "/src/" in f"/{norm}"


def map_rust_file_to_crate(rel_path: str, crate_roots: dict[str, Any]) -> dict[str, str] | None:
    norm = re.sub(r"^(?:\./)+", "", rel_path.replace("\\", "/"))
    for member in sorted(crate_roots["workspace_members"], key=len, reverse=True):
        if norm.startswith(member + "/"):
            return {"scope": "workspace", "manifest_dir": ".", "crate_dir": member}
    for standalone in sorted(crate_roots["standalone_crates"], key=len, reverse=True):
        if norm.startswith(standalone + "/"):
            return {"scope": "standalone", "manifest_dir": standalone, "crate_dir": standalone}
    return None


def filter_diff_for_paths(full_diff: str, allowed_paths: set[str]) -> str:
    if not full_diff.strip() or not allowed_paths:
        return ""
    chunks = re.split(r"(?m)^(?=diff --git )", full_diff)
    kept: list[str] = []
    for chunk in chunks:
        if not chunk.startswith("diff --git "):
            continue
        first_line = chunk.splitlines()[0]
        match = re.match(r"^diff --git a/(.+?) b/(.+)$", first_line)
        if not match:
            continue
        b_path = match.group(2).strip('"')
        if b_path in allowed_paths:
            kept.append(chunk)
    return "".join(kept)


def parse_mutants_outcomes(out_dir: str | Path) -> tuple[bool, dict[str, int]]:
    counts = {"caught": 0, "missed": 0, "timeout": 0, "unviable": 0, "total": 0}
    outcomes_path = Path(out_dir) / "mutants.out" / "outcomes.json"
    if not outcomes_path.exists():
        outcomes_path = Path(out_dir) / "outcomes.json"
    if not outcomes_path.exists():
        return False, counts
    try:
        data = json.loads(outcomes_path.read_text(encoding="utf-8"))
    except Exception:
        return False, counts
    if not isinstance(data, dict) or not isinstance(data.get("outcomes"), list):
        return False, counts
    for entry in data["outcomes"]:
        if not isinstance(entry, dict):
            return False, counts
        summary = entry.get("summary")
        if summary == "CaughtMutant":
            counts["caught"] += 1
        elif summary == "MissedMutant":
            counts["missed"] += 1
        elif summary == "Timeout":
            counts["timeout"] += 1
        elif summary == "Unviable":
            counts["unviable"] += 1
        else:
            continue
        counts["total"] += 1
    return True, counts


def _write_json_atomic(path_out: str | Path, payload: Any) -> None:
    resolved = Path(path_out).resolve()
    resolved.parent.mkdir(parents=True, exist_ok=True)
    tmp = resolved.parent / f".{resolved.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp"
    with open(tmp, "w", encoding="utf-8") as fh:
        fh.write(json.dumps(payload, indent=2) + "\n")
        fh.flush()
        os.fsync(fh.fileno())
    os.replace(tmp, resolved)


def _resolve_cargo_target_dir(repo_root: str) -> str:
    env_dir = os.environ.get("CARGO_TARGET_DIR")
    if env_dir:
        return os.path.abspath(env_dir)
    default_cache = os.path.join(os.path.expanduser("~"), ".cache", "cadio-target")
    return default_cache


def run_diff_mutants(
    *,
    repo: str | None = None,
    base: str = "origin/main",
    head: str = "HEAD",
    mutants_bin: str | None = None,
    receipt_out: str | None = None,
    timeout_secs: int = 300,
    allow_unviable_ratio: float = 0.5,
    allow_missing_tool: bool = False,
    dry_run: bool = False,
) -> dict[str, Any]:
    repo_root = os.path.realpath(
        run_git(repo or os.getcwd(), ["rev-parse", "--show-toplevel"]).strip()  # type: ignore[union-attr]
    )
    base_sha = run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}"]).strip()  # type: ignore[union-attr]
    head_sha = run_git(repo_root, ["rev-parse", "--verify", "--end-of-options", f"{head}^{{commit}}"]).strip()  # type: ignore[union-attr]
    merge_base = run_git(repo_root, ["merge-base", base_sha, head_sha]).strip()  # type: ignore[union-attr]
    now_iso = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    if not dry_run:
        checked_out_head = (run_git(repo_root, ["rev-parse", "--verify", "HEAD^{commit}"]) or "").strip()
        if checked_out_head != head_sha:
            receipt = {
                "schema_version": 1,
                "ok": False,
                "status": "head_mismatch",
                "reason": f"checked-out HEAD ({checked_out_head}) does not match --head ({head_sha})",
                "base_sha": merge_base,
                "head_sha": head_sha,
                "changed_production_rust": [],
                "runs": [],
                "created_at": now_iso,
            }
            if receipt_out:
                _write_json_atomic(receipt_out, receipt)
            return receipt

    name_status_raw = run_git(
        repo_root, ["diff", "--name-status", "--no-renames", "-z", f"{merge_base}..{head_sha}"]
    ) or ""
    tokens = [t for t in name_status_raw.split("\0") if t]
    changed_prod_rust: list[str] = []
    idx = 0
    while idx + 1 < len(tokens):
        status_code, rel_path = tokens[idx], tokens[idx + 1]
        idx += 2
        if status_code.startswith("D"):
            continue
        if is_production_rust_source(rel_path):
            changed_prod_rust.append(rel_path)

    crate_roots = discover_crate_roots(repo_root)
    scoped_groups: dict[str, list[str]] = {}
    unmapped: list[str] = []
    for rel in sorted(set(changed_prod_rust)):
        mapped = map_rust_file_to_crate(rel, crate_roots)
        if not mapped:
            unmapped.append(rel)
            continue
        scoped_groups.setdefault(mapped["manifest_dir"], []).append(rel)
    if unmapped:
        receipt = {
            "schema_version": 1,
            "ok": False,
            "status": "unmapped_rust_paths",
            "base_sha": merge_base,
            "head_sha": head_sha,
            "changed_production_rust": sorted(set(changed_prod_rust)),
            "unmapped_rust_paths": unmapped,
            "runs": [],
            "created_at": now_iso,
        }
        if receipt_out:
            _write_json_atomic(receipt_out, receipt)
        return receipt

    if not scoped_groups:
        receipt = {
            "schema_version": 1,
            "ok": True,
            "status": "skipped",
            "reason": "no production Rust files changed in diff",
            "base_sha": merge_base,
            "head_sha": head_sha,
            "changed_production_rust": [],
            "runs": [],
            "created_at": now_iso,
        }
        if receipt_out:
            _write_json_atomic(receipt_out, receipt)
        return receipt

    resolved_bin = mutants_bin or shutil.which("cargo-mutants")
    if not resolved_bin:
        receipt = {
            "schema_version": 1,
            "ok": bool(allow_missing_tool),
            "status": "skipped_missing_tool" if allow_missing_tool else "missing_tool",
            "reason": "cargo-mutants is not installed on PATH",
            "base_sha": merge_base,
            "head_sha": head_sha,
            "changed_production_rust": sorted(set(changed_prod_rust)),
            "runs": [],
            "created_at": now_iso,
        }
        if receipt_out:
            _write_json_atomic(receipt_out, receipt)
        return receipt

    if not dry_run:
        dirty = (run_git(repo_root, ["status", "--porcelain=v1", "--untracked-files=normal"]) or "").strip()
        if dirty:
            receipt = {
                "schema_version": 1,
                "ok": False,
                "status": "dirty_worktree",
                "reason": "working tree must be clean before running cargo-mutants",
                "base_sha": merge_base,
                "head_sha": head_sha,
                "changed_production_rust": sorted(set(changed_prod_rust)),
                "runs": [],
                "created_at": now_iso,
            }
            if receipt_out:
                _write_json_atomic(receipt_out, receipt)
            return receipt

    target_dir = _resolve_cargo_target_dir(repo_root)
    env = clean_git_env()
    env["CARGO_TARGET_DIR"] = target_dir

    runs: list[dict[str, Any]] = []
    overall_ok = True
    for manifest_dir, files in sorted(scoped_groups.items()):
        diff_args = [
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.mnemonicPrefix=false",
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-renames",
            "--unified=3",
        ]
        if manifest_dir != ".":
            diff_args.append(f"--relative={manifest_dir}")
        diff_args.extend([merge_base, head_sha, "--", *files])
        scoped_diff = run_git(repo_root, diff_args) or ""
        if not scoped_diff.strip():
            overall_ok = False
            runs.append({
                "manifest_dir": manifest_dir,
                "files": files,
                "exit_code": 6,
                "status": "empty_scoped_diff",
                "ok": False,
                "stderr_tail": f"generated empty diff for changed production Rust file(s): {', '.join(files)}",
            })
            continue
        if dry_run:
            runs.append({
                "manifest_dir": manifest_dir,
                "files": files,
                "dry_run": True,
                "ok": True,
                "status": "dry_run",
            })
            continue

        work_dir = Path(tempfile.mkdtemp(prefix="cadio-diff-mutants-"))
        try:
            diff_file = work_dir / "change.diff"
            out_dir = work_dir / "out"
            diff_file.write_text(scoped_diff, encoding="utf-8")
            cmd = [
                resolved_bin,
                "mutants",
                "--in-diff",
                str(diff_file),
                "--output",
                str(out_dir),
                "--timeout",
                str(timeout_secs),
                "--cargo-arg=--offline",
                "--cargo-arg=--locked",
            ]
            # Support custom mock executables that don't take the `mutants` cargo subcommand prefix.
            if os.path.basename(resolved_bin) != "cargo-mutants":
                cmd = [
                    resolved_bin,
                    "--in-diff",
                    str(diff_file),
                    "--output",
                    str(out_dir),
                    "--timeout",
                    str(timeout_secs),
                    "--cargo-arg=--offline",
                    "--cargo-arg=--locked",
                ]
            cwd = os.path.join(repo_root, manifest_dir) if manifest_dir != "." else repo_root
            res = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
            outcomes_valid, counts = parse_mutants_outcomes(out_dir)
            meaning = EXIT_CODE_MEANINGS.get(res.returncode, f"exit_{res.returncode}")
            unviable_ratio = (counts["unviable"] / counts["total"]) if counts["total"] > 0 else 0.0
            all_unviable = counts["total"] > 0 and counts["unviable"] == counts["total"]
            ratio_exceeded = counts["total"] > 0 and (unviable_ratio > allow_unviable_ratio or all_unviable)
            if not outcomes_valid:
                run_status = "missing_or_invalid_outcomes" if res.returncode == 0 else meaning
                run_ok = False
            elif res.returncode == 0 and ratio_exceeded:
                run_status = "all_unviable" if all_unviable else "unviable_ratio_exceeded"
                run_ok = False
            else:
                run_status = meaning
                run_ok = res.returncode == 0 and counts["missed"] == 0 and counts["timeout"] == 0
            if not run_ok:
                overall_ok = False
            runs.append({
                "manifest_dir": manifest_dir,
                "files": files,
                "exit_code": res.returncode,
                "status": run_status,
                "ok": run_ok,
                "outcomes_valid": outcomes_valid,
                "counts": counts,
                "unviable_ratio": round(unviable_ratio, 4),
                "stderr_tail": (res.stderr or "")[-2000:].strip(),
            })
        finally:
            shutil.rmtree(work_dir, ignore_errors=True)

    receipt = {
        "schema_version": 1,
        "ok": overall_ok,
        "status": "dry_run" if dry_run else ("ok" if overall_ok else "failed"),
        "base_sha": merge_base,
        "head_sha": head_sha,
        "cargo_target_dir": target_dir,
        "changed_production_rust": sorted(set(changed_prod_rust)),
        "runs": runs,
        "created_at": now_iso,
    }
    if receipt_out:
        _write_json_atomic(receipt_out, receipt)
    return receipt


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default=os.getcwd())
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--mutants-bin")
    parser.add_argument("--receipt-out")
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--allow-unviable-ratio", type=float, default=0.5)
    parser.add_argument("--allow-missing-tool", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args(argv)
    try:
        receipt = run_diff_mutants(
            repo=args.repo,
            base=args.base,
            head=args.head,
            mutants_bin=args.mutants_bin,
            receipt_out=args.receipt_out,
            timeout_secs=args.timeout,
            allow_unviable_ratio=args.allow_unviable_ratio,
            allow_missing_tool=args.allow_missing_tool,
            dry_run=args.dry_run,
        )
        print(json.dumps(receipt, indent=2))
        return 0 if receipt["ok"] else 1
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

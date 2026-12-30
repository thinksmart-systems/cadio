#!/usr/bin/env python3
"""Run parallel static checks + targeted clippy/unit tests on affected workspace crates."""

from collections import deque
import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile

ANSI_ESCAPE_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
NEXTEST_SUMMARY_RE = re.compile(r"\bSummary\s+\[[^\]]+\]\s+(\d+)\s+tests?\s+run:")
CARGO_TEST_SUMMARY_RE = re.compile(
    r"test result:\s+(?:ok|FAILED)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;"
)

GLOBAL_FILES = {
    "Cargo.toml",
    "Cargo.lock",
    "clippy.toml",
    "rust-toolchain.toml",
    "justfile",
    "deny.toml",
    "mise.toml",
}

GLOBAL_PREFIXES = (
    ".cargo/",
    ".config/",
    "scripts/",
    "ast-grep/",
    "tools/",
    "fixtures/",
)

# External files/directories embedded via include_str!/include_bytes! or read by crate tests.
# Checked before NON_CRATE_* so bundled inputs never skip Clippy or tests on their consumers.
EXTERNAL_CRATE_INPUTS = (
    ("examples/", ("cadio-app", "cadio-design")),
    ("docs/evidence/", ("cadio-app",)),
    ("docs/agent-workflow.md", ("cadio-app",)),
    ("docs/architecture.md", ("cadio-app",)),
    ("docs/roadmap.md", ("cadio-app",)),
    ("docs/exchange/step-subset.md", ("cadio-exchange",)),
    ("skills/", ("cadio-app",)),
    ("fuzz/corpus/step_parser/", ("cadio-exchange",)),
    ("fuzz/corpus/dsl_eval/", ("cadio-design",)),
)

NON_CRATE_FILES = {
    "README.md",
    "AGENTS.md",
    "CLAUDE.md",
    "CONTEXT.md",
    "CONTRIBUTING.md",
    "CHANGELOG.md",
    "SECURITY.md",
    "LICENSE",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    ".gitignore",
}

NON_CRATE_PREFIXES = (
    "docs/",
    "website/",
    "openspec/",
    "formal/",
    ".github/",
    ".githooks/",
)


def run_capture(cmd, cwd):
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)


def collect_changed_files(repo_root, base_ref):
    """Return (changed_paths, base_resolved)."""
    paths = set()
    base_resolved = True

    mb = run_capture(["git", "merge-base", base_ref, "HEAD"], cwd=repo_root)
    if mb.returncode == 0 and mb.stdout.strip():
        merge_base = mb.stdout.strip()
        diff = run_capture(
            ["git", "diff", "--name-only", "--no-renames", "-z", f"{merge_base}..HEAD"],
            cwd=repo_root,
        )
        if diff.returncode == 0:
            paths.update(p for p in diff.stdout.split("\0") if p)
        else:
            base_resolved = False
    else:
        base_resolved = False

    for extra_cmd in (
        ["git", "diff", "--name-only", "--no-renames", "-z"],
        ["git", "diff", "--name-only", "--no-renames", "--cached", "-z"],
        ["git", "ls-files", "--others", "--exclude-standard", "-z"],
    ):
        res = run_capture(extra_cmd, cwd=repo_root)
        if res.returncode == 0:
            paths.update(p for p in res.stdout.split("\0") if p)
        else:
            base_resolved = False

    return sorted(p.replace(os.sep, "/") for p in paths), base_resolved


def load_workspace_graph(repo_root):
    res = run_capture(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=repo_root,
    )
    if res.returncode != 0:
        sys.stderr.write(res.stderr)
        sys.exit(res.returncode)
    meta = json.loads(res.stdout)
    member_ids = set(meta["workspace_members"])
    members = [p for p in meta["packages"] if p["id"] in member_ids]
    member_names = {p["name"] for p in members}

    crate_dirs = {}
    for pkg in members:
        rel_dir = os.path.relpath(os.path.dirname(pkg["manifest_path"]), repo_root)
        crate_dirs[pkg["name"]] = rel_dir.replace(os.sep, "/").rstrip("/")

    rdeps = {name: set() for name in member_names}
    for pkg in members:
        src = pkg["name"]
        for dep in pkg.get("dependencies", []):
            dep_name = dep["name"]
            if dep_name in member_names:
                rdeps[dep_name].add(src)

    return sorted(member_names), crate_dirs, rdeps


def compute_affected(changed_files, member_names, crate_dirs, rdeps, base_resolved):
    if not base_resolved:
        return True, list(member_names), "base ref unresolved"

    direct = set()
    for path in changed_files:
        if path in GLOBAL_FILES or path.startswith(GLOBAL_PREFIXES):
            return True, list(member_names), f"global path changed ({path})"
        matched_crate = None
        for name, cdir in crate_dirs.items():
            if path == cdir or path.startswith(cdir + "/"):
                matched_crate = name
                break
        if matched_crate is not None:
            direct.add(matched_crate)
            continue
        matched_external = False
        for pattern, crates in EXTERNAL_CRATE_INPUTS:
            if path.startswith(pattern) if pattern.endswith("/") else path == pattern:
                if any(c not in crate_dirs for c in crates):
                    return True, list(member_names), f"unmapped external input ({path})"
                direct.update(crates)
                matched_external = True
                break
        if matched_external:
            continue
        if path in NON_CRATE_FILES or path.startswith(NON_CRATE_PREFIXES):
            continue
        return True, list(member_names), f"unclassified path changed ({path})"

    if not direct:
        return False, [], "no workspace crate files changed"

    affected = set(direct)
    queue = deque(direct)
    while queue:
        cur = queue.popleft()
        for rev in rdeps.get(cur, ()):
            if rev not in affected:
                affected.add(rev)
                queue.append(rev)

    ordered = sorted(affected)
    full = len(ordered) == len(member_names)
    reason = f"{len(changed_files)} changed file(s) -> {len(direct)} direct crate(s)"
    return full, ordered, reason


def cargo_prefix():
    sys_name = platform.system()
    if sys_name == "Linux":
        if shutil.which("ionice"):
            return ["nice", "-n", "10", "ionice", "-c", "3", "cargo"]
        return ["nice", "-n", "10", "cargo"]
    if sys_name == "Windows":
        return ["cargo"]
    return ["nice", "-n", "10", "cargo"]


def strip_ansi(text):
    return ANSI_ESCAPE_RE.sub("", str(text or ""))


def find_unmapped_rust_paths(changed_files, crate_dirs, repo_root=None):
    unmapped = []
    for path in changed_files:
        norm = re.sub(r"^(?:\./)+", "", path.replace(os.sep, "/"))
        if not norm.endswith(".rs"):
            continue
        if not norm.startswith("crates/"):
            continue
        if repo_root is not None and not os.path.exists(os.path.join(repo_root, norm)):
            continue
        if not any(norm == cdir or norm.startswith(cdir + "/") for cdir in crate_dirs.values()):
            unmapped.append(norm)
    return sorted(set(unmapped))


def assert_zero_work_plan(changed_files, crate_dirs, repo_root=None):
    unmapped = find_unmapped_rust_paths(changed_files, crate_dirs, repo_root=repo_root)
    if unmapped:
        raise RuntimeError(
            "zero-work guard failed: Rust path(s) under crates/ did not map to any workspace target: "
            + ", ".join(unmapped)
        )


def build_test_command_args(cargo, *, has_nextest, scope_flags, affected):
    if has_nextest:
        return [
            (
                "nextest",
                cargo + ["nextest", "run", "--no-tests=fail", *scope_flags, "--lib", "--offline", "--locked"],
            )
        ]
    cmds = []
    core = [c for c in affected if c != "cadio-app"]
    if core:
        core_flags = [a for c in core for a in ("-p", c)]
        cmds.append(("cargo-test", cargo + ["test", *core_flags, "--lib", "--offline", "--locked"]))
    if "cadio-app" in affected:
        cmds.append((
            "cargo-test",
            cargo + ["test", "-p", "cadio-app", "--lib", "--offline", "--locked", "--", "--test-threads=1"],
        ))
    return cmds


def parse_executed_test_count(output, runner):
    clean = strip_ansi(output)
    if runner == "nextest":
        matches = NEXTEST_SUMMARY_RE.findall(clean)
        if not matches:
            return False, 0
        return True, sum(int(m) for m in matches)
    if runner == "cargo-test":
        matches = CARGO_TEST_SUMMARY_RE.findall(clean)
        if not matches:
            return False, 0
        return True, sum(int(passed) + int(failed) for passed, failed, _ignored in matches)
    raise ValueError(f"unsupported test runner: {runner}")


def assert_non_zero_tests_executed(label, runner, output):
    matched, executed = parse_executed_test_count(output, runner)
    if not matched:
        raise RuntimeError(
            f"zero-work guard failed for tests ({label}): could not verify executed test count from {runner} output"
        )
    if executed <= 0:
        raise RuntimeError(
            f"zero-work guard failed for tests ({label}): {runner} reported 0 executed tests"
        )
    return executed


def run_step(cmd, cwd, env=None, *, test_runner=None, label="tests"):
    print(f"+ {' '.join(cmd)}", flush=True)
    if test_runner is None:
        res = subprocess.run(cmd, cwd=cwd, env=env)
        if res.returncode != 0:
            sys.exit(res.returncode)
        return
    res = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    if res.stdout:
        sys.stdout.write(res.stdout)
        sys.stdout.flush()
    if res.stderr:
        sys.stderr.write(res.stderr)
        sys.stderr.flush()
    if res.returncode != 0:
        sys.exit(res.returncode)
    combined = f"{res.stdout}\n{res.stderr}"
    try:
        executed = assert_non_zero_tests_executed(label, test_runner, combined)
    except RuntimeError as exc:
        sys.stderr.write(f"error: {exc}\n")
        sys.exit(1)
    print(f"    zero-work guard verified {executed} executed test(s) via {test_runner}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="origin/main", help="Git base ref (default: origin/main)")
    parser.add_argument("--full", action="store_true", help="Force full workspace verification regardless of changed paths")
    parser.add_argument("--skip-static", action="store_true", help="Skip `just static-checks` (already run by caller)")
    parser.add_argument("--dry-run", action="store_true", help="Print affected crates and commands only")
    args = parser.parse_args()

    top = run_capture(["git", "rev-parse", "--show-toplevel"], cwd=os.getcwd())
    if top.returncode != 0:
        sys.stderr.write(top.stderr or "error: not inside a git repository\n")
        sys.exit(1)
    repo_root = top.stdout.strip()

    member_names, crate_dirs, rdeps = load_workspace_graph(repo_root)
    if args.full:
        full, affected, reason = True, list(member_names), "forced full workspace (--full)"
    else:
        changed_files, base_resolved = collect_changed_files(repo_root, args.base)
        try:
            assert_zero_work_plan(changed_files, crate_dirs, repo_root=repo_root)
        except RuntimeError as exc:
            sys.stderr.write(f"error: {exc}\n")
            sys.exit(1)
        full, affected, reason = compute_affected(
            changed_files, member_names, crate_dirs, rdeps, base_resolved
        )

    scope_label = "full workspace" if full else (", ".join(affected) if affected else "none")
    print(f"verify-fast: scope={scope_label} ({reason})", flush=True)

    commands = []
    if not args.skip_static:
        commands.append((None, ["just", "static-checks"]))
    cargo = cargo_prefix()

    if full or affected:
        scope_flags = ["--workspace"] if full else [a for c in affected for a in ("-p", c)]
        commands.append((
            None,
            cargo + ["clippy", *scope_flags, "--all-targets", "--offline", "--locked", "--", "-D", "warnings"],
        ))
        commands.extend(
            build_test_command_args(
                cargo,
                has_nextest=bool(shutil.which("cargo-nextest")),
                scope_flags=scope_flags,
                affected=affected,
            )
        )

    if args.dry_run:
        for _runner, cmd in commands:
            print(f"[dry-run] {' '.join(cmd)}")
        return

    env = os.environ.copy()
    tmpdir = env.get("TMPDIR")
    if tmpdir:
        os.makedirs(tmpdir, exist_ok=True)
    data_home = tempfile.mkdtemp(prefix="cadio-verify-fast-", dir=tmpdir or None)
    try:
        env["CADIO_DATA_HOME"] = data_home
        for runner_kind, cmd in commands:
            run_step(cmd, cwd=repo_root, env=env, test_runner=runner_kind, label=scope_label)
    finally:
        shutil.rmtree(data_home, ignore_errors=True)


if __name__ == "__main__":
    main()

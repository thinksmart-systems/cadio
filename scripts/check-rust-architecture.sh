#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C

ROOT="${CADIO_QUALITY_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
BASELINE="$ROOT/scripts/rust-dependency-baseline.txt"
BASELINE_REL="scripts/rust-dependency-baseline.txt"
failed=0
mkdir -p "${TMPDIR:-/tmp}"
base_baseline="$(mktemp)"
metadata_json="$(mktemp)"
trap 'rm -f "$base_baseline" "$metadata_json"' EXIT

git_command=(git -C "$ROOT")
if [[ -n "${CADIO_QUALITY_GIT_DIR:-}" ]]; then
    git_command=(git --git-dir="$CADIO_QUALITY_GIT_DIR")
fi
base_ref="${CADIO_QUALITY_BASE_REF:-HEAD}"
if [[ "$base_ref" == "0000000000000000000000000000000000000000" ]]; then
    base_ref="HEAD"
fi

validate_dependency_baseline() {
    local baseline="$1"
    awk -F '|' '
        /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
        NF != 2 {
            printf "error: dependency baseline line %d must contain exactly one | separator\n", NR > "/dev/stderr"
            failed = 1
            next
        }
        $1 !~ /^cadio-[a-z0-9-]+$/ {
            printf "error: dependency baseline line %d has invalid package %s\n", NR, $1 > "/dev/stderr"
            failed = 1
        }
        previous_package != "" && $1 <= previous_package {
            printf "error: dependency baseline packages must be unique and sorted: %s\n", $1 > "/dev/stderr"
            failed = 1
        }
        {
            previous_package = $1
            if ($2 ~ /^ / || $2 ~ / $/ || $2 ~ /  /) {
                printf "error: dependency baseline for %s has invalid spacing\n", $1 > "/dev/stderr"
                failed = 1
            }
            count = split($2, dependencies, " ")
            previous_dependency = ""
            for (i = 1; i <= count; i++) {
                dependency = dependencies[i]
                if (dependency == "") {
                    continue
                }
                if (dependency == "cadio-app") {
                    printf "error: %s cannot depend on the cadio-app host crate\n", $1 > "/dev/stderr"
                    failed = 1
                } else if (dependency !~ /^cadio-[a-z0-9-]+$/) {
                    printf "error: dependency baseline for %s has invalid dependency %s\n", $1, dependency > "/dev/stderr"
                    failed = 1
                }
                if (previous_dependency != "" && dependency <= previous_dependency) {
                    printf "error: dependencies for %s must be unique and sorted: %s\n", $1, dependency > "/dev/stderr"
                    failed = 1
                }
                previous_dependency = dependency
            }
        }
        END { exit failed }
    ' "$baseline"
}

cd "$ROOT"

validate_dependency_baseline "$BASELINE"

if ! "${git_command[@]}" cat-file -e "$base_ref^{commit}" 2>/dev/null; then
    printf 'error: Rust dependency ratchet base is not a commit: %s\n' "$base_ref" >&2
    exit 1
fi

if "${git_command[@]}" cat-file -e "$base_ref:$BASELINE_REL" 2>/dev/null; then
    "${git_command[@]}" show "$base_ref:$BASELINE_REL" >"$base_baseline"
    validate_dependency_baseline "$base_baseline"
    awk -F '|' '
        /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
        NR == FNR {
            count = split($2, dependencies, " ")
            for (i = 1; i <= count; i++) {
                if (dependencies[i] != "") {
                    previous[$1 SUBSEP dependencies[i]] = 1
                }
            }
            next
        }
        {
            count = split($2, dependencies, " ")
            for (i = 1; i <= count; i++) {
                dependency = dependencies[i]
                if (dependency != "" && !(($1 SUBSEP dependency) in previous)) {
                    printf "error: Rust dependency allowance expanded: %s -> %s\n", $1, dependency > "/dev/stderr"
                    failed = 1
                }
            }
        }
        END { exit failed }
    ' "$base_baseline" "$BASELINE"
else
    printf 'Rust dependency ratchet baseline established relative to %s.\n' "$base_ref"
fi

if ! cargo metadata --offline --locked --all-features --format-version 1 >"$metadata_json" 2>/dev/null; then
    cargo metadata --locked --all-features --format-version 1 >"$metadata_json"
fi

if ! python3 -S - "$BASELINE" "$metadata_json" <<'PY'
from collections import deque
import json
import sys

baseline_path, metadata_path = sys.argv[1], sys.argv[2]

expectations = []
with open(baseline_path, "r", encoding="utf-8") as f:
    for raw in f:
        line = raw.rstrip("\r\n")
        if not line or line.startswith("#"):
            continue
        package, expected = line.split("|", 1)
        expectations.append((package, expected))

with open(metadata_path, "r", encoding="utf-8") as f:
    meta = json.load(f)

pkgs = {p["id"]: p for p in meta["packages"]}
ws_ids = meta["workspace_members"]
ws_id_by_name = {pkgs[pid]["name"]: pid for pid in ws_ids}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

def is_normal_dep(dep):
    kinds = dep.get("dep_kinds")
    if not kinds:
        return True
    return any(dk.get("kind") is None for dk in kinds)

def direct_cadio_dependencies(pkg_name):
    pid = ws_id_by_name.get(pkg_name)
    if pid is None or pid not in nodes:
        return ""
    deps = sorted({
        pkgs[d["pkg"]]["name"]
        for d in nodes[pid].get("deps", [])
        if is_normal_dep(d) and pkgs[d["pkg"]]["name"].startswith("cadio-")
    })
    return " ".join(deps)

trans_cache = {}
def transitive_normal_dependencies(pkg_name):
    if pkg_name in trans_cache:
        return trans_cache[pkg_name]
    pid = ws_id_by_name.get(pkg_name)
    if pid is None or pid not in nodes:
        trans_cache[pkg_name] = set()
        return trans_cache[pkg_name]
    visited = set()
    queue = deque()
    for d in nodes[pid].get("deps", []):
        if is_normal_dep(d) and d["pkg"] not in visited:
            visited.add(d["pkg"])
            queue.append(d["pkg"])
    while queue:
        cur = queue.popleft()
        for d in nodes[cur].get("deps", []):
            if is_normal_dep(d) and d["pkg"] not in visited:
                visited.add(d["pkg"])
                queue.append(d["pkg"])
    result = {pkgs[x]["name"] for x in visited}
    trans_cache[pkg_name] = result
    return result

failed = False

expected_packages = sorted({pkg for pkg, _ in expectations})
workspace_packages = sorted({pkgs[pid]["name"] for pid in ws_ids})
if workspace_packages != expected_packages:
    print("error: Rust architecture inventory does not cover the complete workspace", file=sys.stderr)
    print("  expected inventory:", file=sys.stderr)
    for pkg in expected_packages:
        print(pkg, file=sys.stderr)
    print("  actual workspace:", file=sys.stderr)
    for pkg in workspace_packages:
        print(pkg, file=sys.stderr)
    failed = True

for package, expected in expectations:
    actual = direct_cadio_dependencies(package)
    if actual != expected:
        print(
            f"error: {package} normal Cadio dependencies\n"
            f"  expected: {expected or '<none>'}\n"
            f"  actual:   {actual or '<none>'}",
            file=sys.stderr,
        )
        failed = True

# Explicit architectural invariants from docs/architecture.md:
# 1. cadio-model has zero workspace dependencies.
model_cadio_deps = direct_cadio_dependencies("cadio-model")
if model_cadio_deps:
    print(
        f"error: cadio-model must have zero workspace dependencies (found: {model_cadio_deps})",
        file=sys.stderr,
    )
    failed = True

def check_forbidden_deps(package, forbidden_list):
    global failed
    deps = transitive_normal_dependencies(package)
    for forbidden in forbidden_list:
        if forbidden in deps:
            print(
                f"error: {package} must not depend on {forbidden} (direct or transitive)",
                file=sys.stderr,
            )
            failed = True

# 2. cadio-exchange and cadio-viewer are mutually independent.
check_forbidden_deps("cadio-exchange", ("cadio-viewer", "cadio-design", "cadio-app"))
check_forbidden_deps("cadio-viewer", ("cadio-exchange", "cadio-design", "cadio-app"))

# 3. cadio-kernel depends only on cadio-model among workspace crates.
check_forbidden_deps("cadio-kernel", ("cadio-exchange", "cadio-viewer", "cadio-design", "cadio-app"))

core_crates = ("cadio-model", "cadio-kernel", "cadio-exchange", "cadio-viewer", "cadio-design")

# 4. Windowing and GPU toolkits stay confined to cadio-app (so future NSH + wgpu migration stays clean).
ui_gpu_crates = (
    "gpui",
    "winit",
    "wgpu",
    "raw-window-handle",
    "nsh-core",
    "nsh-base",
    "nsh-gpu",
    "nsh-engine",
    "nsh-platform-macos",
    "nsh-platform-linux",
    "nsh-platform-windows",
    "nsh-platform-web",
    "nsh-ui-sdk",
    "nsh-ui-agent",
    "nsh-ui-behaviors",
    "wasm-bindgen",
    "web-sys",
    "js-sys",
    "web-time",
)
for core_crate in core_crates:
    check_forbidden_deps(core_crate, ui_gpu_crates)

# 5. Core crates stay free of cloud/network runtimes, HTTP clients, and Wasm plugin engines (AGENTS.md).
for core_crate in core_crates:
    check_forbidden_deps(core_crate, ("reqwest", "hyper", "tokio", "wasmi", "wasmtime", "wasmer"))

sys.exit(1 if failed else 0)
PY
then
    failed=1
fi

if [[ "$failed" -ne 0 ]]; then
    exit 1
fi

printf 'Rust architecture dependency gate passed.\n'

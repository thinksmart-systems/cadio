#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C

ROOT="${CADIO_QUALITY_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
BASELINE="$ROOT/scripts/rust-dependency-baseline.txt"
BASELINE_REL="scripts/rust-dependency-baseline.txt"
failed=0
mkdir -p "${TMPDIR:-/tmp}"
base_baseline="$(mktemp)"
trap 'rm -f "$base_baseline"' EXIT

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

direct_cadio_dependencies() {
    cargo tree -p "$1" --locked --all-features --depth 1 --edges normal --prefix none \
        --no-dedupe \
        --target all \
        | awk 'NR > 1 && $1 ~ /^cadio-/ { print $1 }' \
        | sort -u \
        | paste -sd ' ' -
}

transitive_normal_dependencies() {
    cargo tree -p "$1" --locked --all-features --edges normal --prefix none \
        --target all \
        | awk 'NR > 1 { print $1 }' \
        | sort -u
}

check_dependencies() {
    local package="$1"
    local expected="$2"
    local actual
    actual="$(direct_cadio_dependencies "$package")"
    if [[ "$actual" != "$expected" ]]; then
        printf 'error: %s normal Cadio dependencies\n  expected: %s\n  actual:   %s\n' \
            "$package" "${expected:-<none>}" "${actual:-<none>}" >&2
        failed=1
    fi
}

check_forbidden_deps() {
    local package="$1"
    shift
    local deps
    deps="$(transitive_normal_dependencies "$package")"
    local forbidden
    for forbidden in "$@"; do
        if printf '%s\n' "$deps" | grep -Fqx "$forbidden"; then
            printf 'error: %s must not depend on %s (direct or transitive)\n' "$package" "$forbidden" >&2
            failed=1
        fi
    done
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

dependency_expectations=()
while IFS= read -r expectation; do
    if [[ -z "$expectation" || "$expectation" == \#* ]]; then
        continue
    fi
    dependency_expectations+=("$expectation")
done < "$BASELINE"

expected_packages="$({
    for expectation in "${dependency_expectations[@]}"; do
        printf '%s\n' "${expectation%%|*}"
    done
} | sort -u)"
workspace_packages="$(
    cargo tree --workspace --locked --all-features --depth 0 --prefix none \
        | awk 'NF { print $1 }' \
        | sort -u
)"
if [[ "$workspace_packages" != "$expected_packages" ]]; then
    printf 'error: Rust architecture inventory does not cover the complete workspace\n' >&2
    printf '  expected inventory:\n%s\n' "$expected_packages" >&2
    printf '  actual workspace:\n%s\n' "$workspace_packages" >&2
    failed=1
fi

for expectation in "${dependency_expectations[@]}"; do
    check_dependencies "${expectation%%|*}" "${expectation#*|}"
done

# Explicit architectural invariants from docs/architecture.md:
# 1. cadio-model has zero workspace dependencies.
model_cadio_deps="$(direct_cadio_dependencies cadio-model)"
if [[ -n "$model_cadio_deps" ]]; then
    printf 'error: cadio-model must have zero workspace dependencies (found: %s)\n' "$model_cadio_deps" >&2
    failed=1
fi

# 2. cadio-exchange and cadio-viewer are mutually independent.
check_forbidden_deps cadio-exchange cadio-viewer cadio-design cadio-app
check_forbidden_deps cadio-viewer cadio-exchange cadio-design cadio-app

# 3. cadio-kernel depends only on cadio-model among workspace crates.
check_forbidden_deps cadio-kernel cadio-exchange cadio-viewer cadio-design cadio-app

# 4. Windowing and GPU toolkits stay confined to cadio-app (so future NSH + wgpu migration stays clean).
for core_crate in cadio-model cadio-kernel cadio-exchange cadio-viewer cadio-design; do
    check_forbidden_deps "$core_crate" gpui winit wgpu raw-window-handle nsh-core nsh-base nsh-gpu nsh-engine nsh-platform-macos nsh-platform-linux nsh-platform-windows nsh-ui-sdk nsh-ui-agent nsh-ui-behaviors
done

# 5. Core crates stay free of cloud/network runtimes and HTTP clients (AGENTS.md).
for core_crate in cadio-model cadio-kernel cadio-exchange cadio-viewer cadio-design; do
    check_forbidden_deps "$core_crate" reqwest hyper tokio
done

if [[ "$failed" -ne 0 ]]; then
    exit 1
fi

printf 'Rust architecture dependency gate passed.\n'

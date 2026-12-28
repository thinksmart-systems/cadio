#!/usr/bin/env bash
set -euo pipefail

unset CADIO_QUALITY_BASE_REF CADIO_QUALITY_ROOT CADIO_QUALITY_GIT_DIR

export LC_ALL=C

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "${TMPDIR:-/tmp}"
TMP_ROOT="$(mktemp -d)"
trap 'rm -rf "$TMP_ROOT"' EXIT

assert_pass() {
    local label="$1"
    shift
    local output
    if ! output="$("$@" 2>&1)"; then
        printf 'FAIL [%s]: expected pass, got failure:\n%s\n' "$label" "$output" >&2
        exit 1
    fi
}

assert_fail_contains() {
    local label="$1"
    local expected="$2"
    shift 2
    local output
    if output="$("$@" 2>&1)"; then
        printf 'FAIL [%s]: expected failure containing %q, but command passed:\n%s\n' "$label" "$expected" "$output" >&2
        exit 1
    fi
    if ! printf '%s\n' "$output" | grep -Fq "$expected"; then
        printf 'FAIL [%s]: failure output did not contain %q:\n%s\n' "$label" "$expected" "$output" >&2
        exit 1
    fi
}

make_lines() {
    local count="$1"
    local file="$2"
    awk -v n="$count" 'BEGIN { for (i = 1; i <= n; i++) print "// line " i }' > "$file"
}

init_temp_git_repo() {
    local dir="$1"
    git -C "$dir" init -q
    git -C "$dir" config user.email "test@cadio.local"
    git -C "$dir" config user.name "Cadio Governance Test"
}

# 1. Verify both governance scripts pass on the clean repository state.
assert_pass "repo: check-rust-source-size.sh" "$ROOT/scripts/check-rust-source-size.sh"
assert_pass "repo: check-rust-architecture.sh" "$ROOT/scripts/check-rust-architecture.sh"

# 2. Synthetic tests for check-rust-source-size.sh.
SIZE_REPO="$TMP_ROOT/size-repo"
mkdir -p "$SIZE_REPO/scripts" "$SIZE_REPO/crates/cadio-model/src"
cp "$ROOT/scripts/check-rust-source-size.sh" "$SIZE_REPO/scripts/check-rust-source-size.sh"
chmod +x "$SIZE_REPO/scripts/check-rust-source-size.sh"
make_lines 10 "$SIZE_REPO/crates/cadio-model/src/small.rs"
make_lines 1600 "$SIZE_REPO/crates/cadio-model/src/legacy.rs"
printf 'crates/cadio-model/src/legacy.rs 1600\n' > "$SIZE_REPO/scripts/rust-source-size-baseline.txt"
init_temp_git_repo "$SIZE_REPO"
git -C "$SIZE_REPO" add .
git -C "$SIZE_REPO" commit -q -m "initial baseline"

assert_pass "size: clean synthetic repo" "$SIZE_REPO/scripts/check-rust-source-size.sh"

# 2a. New file > 1500 lines must fail.
make_lines 1501 "$SIZE_REPO/crates/cadio-model/src/too_big.rs"
assert_fail_contains \
    "size: new file over 1500 lines" \
    "new Rust files must be <= 1500 lines" \
    "$SIZE_REPO/scripts/check-rust-source-size.sh"
rm -f "$SIZE_REPO/crates/cadio-model/src/too_big.rs"

# 2b. Growing a baselined file (even if baseline is bumped) must fail.
make_lines 1601 "$SIZE_REPO/crates/cadio-model/src/legacy.rs"
printf 'crates/cadio-model/src/legacy.rs 1601\n' > "$SIZE_REPO/scripts/rust-source-size-baseline.txt"
assert_fail_contains \
    "size: baselined file grew" \
    "source-size debt grew from 1600 to 1601 lines" \
    "$SIZE_REPO/scripts/check-rust-source-size.sh"

# 2c. Shrinking a baselined file and tightening the baseline must pass.
make_lines 1550 "$SIZE_REPO/crates/cadio-model/src/legacy.rs"
printf 'crates/cadio-model/src/legacy.rs 1550\n' > "$SIZE_REPO/scripts/rust-source-size-baseline.txt"
assert_pass "size: baselined file shrunk and tightened" "$SIZE_REPO/scripts/check-rust-source-size.sh"

# 3. Synthetic tests for check-rust-architecture.sh.
ARCH_REPO="$TMP_ROOT/arch-repo"
mkdir -p "$ARCH_REPO/scripts"
cp "$ROOT/scripts/check-rust-architecture.sh" "$ARCH_REPO/scripts/check-rust-architecture.sh"
cp "$ROOT/scripts/rust-dependency-baseline.txt" "$ARCH_REPO/scripts/rust-dependency-baseline.txt"
chmod +x "$ARCH_REPO/scripts/check-rust-architecture.sh"

cat > "$ARCH_REPO/Cargo.toml" <<'EOF'
[workspace]
resolver = "2"
members = [
    "crates/cadio-model",
    "crates/cadio-kernel",
    "crates/cadio-exchange",
    "crates/cadio-viewer",
    "crates/cadio-design",
    "crates/cadio-app",
]
EOF

write_stub_crate() {
    local name="$1"
    shift
    mkdir -p "$ARCH_REPO/crates/$name/src"
    printf 'pub fn stub() {}\n' > "$ARCH_REPO/crates/$name/src/lib.rs"
    {
        printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n' "$name"
        local dep
        for dep in "$@"; do
            printf '%s = { path = "../%s" }\n' "$dep" "$dep"
        done
    } > "$ARCH_REPO/crates/$name/Cargo.toml"
}

write_stub_crate cadio-model
write_stub_crate cadio-kernel cadio-model
write_stub_crate cadio-exchange cadio-kernel cadio-model
write_stub_crate cadio-viewer
write_stub_crate cadio-design cadio-exchange cadio-kernel cadio-model
write_stub_crate cadio-app cadio-design cadio-exchange cadio-kernel cadio-model cadio-viewer

(cd "$ARCH_REPO" && cargo generate-lockfile --offline >/dev/null 2>&1)
init_temp_git_repo "$ARCH_REPO"
git -C "$ARCH_REPO" add .
git -C "$ARCH_REPO" commit -q -m "initial architecture baseline"

assert_pass "arch: clean synthetic workspace" "$ARCH_REPO/scripts/check-rust-architecture.sh"

# 3a. Adding a forbidden edge (cadio-viewer -> cadio-exchange) must fail.
write_stub_crate cadio-viewer cadio-exchange
(cd "$ARCH_REPO" && cargo update --workspace --offline >/dev/null 2>&1)
assert_fail_contains \
    "arch: forbidden edge cadio-viewer -> cadio-exchange" \
    "cadio-viewer normal Cadio dependencies" \
    "$ARCH_REPO/scripts/check-rust-architecture.sh"

# 3b. Attempting to expand the baseline to allow cadio-viewer -> cadio-exchange must still fail.
awk -F '|' '
    $1 == "cadio-viewer" { print "cadio-viewer|cadio-exchange"; next }
    { print }
' "$ARCH_REPO/scripts/rust-dependency-baseline.txt" > "$ARCH_REPO/scripts/rust-dependency-baseline.txt.tmp"
mv "$ARCH_REPO/scripts/rust-dependency-baseline.txt.tmp" "$ARCH_REPO/scripts/rust-dependency-baseline.txt"
assert_fail_contains \
    "arch: expanding baseline allowance" \
    "Rust dependency allowance expanded: cadio-viewer -> cadio-exchange" \
    "$ARCH_REPO/scripts/check-rust-architecture.sh"

# 3c. Adding a forbidden cloud/network crate (tokio/reqwest/hyper) to a core crate must fail.
git -C "$ARCH_REPO" checkout -- crates/cadio-viewer/Cargo.toml scripts/rust-dependency-baseline.txt
write_external_stub() {
    local name="$1"
    mkdir -p "$ARCH_REPO/crates/$name/src"
    printf 'pub fn stub() {}\n' > "$ARCH_REPO/crates/$name/src/lib.rs"
    printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2024"\n' "$name" > "$ARCH_REPO/crates/$name/Cargo.toml"
}
for forbidden_crate in tokio reqwest hyper; do
    write_external_stub "$forbidden_crate"
    write_stub_crate cadio-kernel cadio-model "$forbidden_crate"
    (cd "$ARCH_REPO" && cargo update --workspace --offline >/dev/null 2>&1)
    assert_fail_contains \
        "arch: forbidden core dep $forbidden_crate" \
        "cadio-kernel must not depend on $forbidden_crate (direct or transitive)" \
        "$ARCH_REPO/scripts/check-rust-architecture.sh"
done
git -C "$ARCH_REPO" checkout -- crates/cadio-kernel/Cargo.toml
rm -rf "$ARCH_REPO/crates/tokio" "$ARCH_REPO/crates/reqwest" "$ARCH_REPO/crates/hyper"
(cd "$ARCH_REPO" && cargo update --workspace --offline >/dev/null 2>&1)
assert_pass "arch: clean after removing forbidden core deps" "$ARCH_REPO/scripts/check-rust-architecture.sh"

# 4. Positive case: all-zero git push `before` SHA falls back cleanly to HEAD.
assert_pass \
    "source-size: all-zero base ref fallback" \
    env CADIO_QUALITY_BASE_REF="0000000000000000000000000000000000000000" \
    "$ROOT/scripts/check-rust-source-size.sh"

# 5. Release, promotion, macOS bundling, and verify-changed self-tests (offline).
assert_pass "release: test_release_publish.py" python3 "$ROOT/scripts/tests/test_release_publish.py"
assert_pass "release: test_promote_release.py" python3 "$ROOT/scripts/tests/test_promote_release.py"
assert_pass "harness: test_verify_changed.py" python3 "$ROOT/scripts/tests/test_verify_changed.py"

# Keep the comparison scorer offline. No model, API key or CAD installation is needed.
assert_pass "benchmark: frozen task scoring" python3 -B "$ROOT/scripts/tests/test_agent_bench.py"
assert_pass "blend-lab: kernel eval scorer" python3 -B "$ROOT/scripts/tests/test_kernel_eval.py"

printf 'Governance scripts self-test passed.\n'

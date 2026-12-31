# Keep build artifacts and temporary scratch files outside the repository and /tmp
# (many Linux systems mount /tmp as a small tmpfs).
export CARGO_TARGET_DIR := env("CARGO_TARGET_DIR", home_directory() / ".cache" / "cadio-target")
export TMPDIR := env("TMPDIR", home_directory() / ".cache" / "cadiotmp")

# Default to auto-scaled build concurrency (CPUs - 2, minimum 4) and low scheduling
# priority so background gates keep the desktop responsive; override with CADIO_JOBS=<n>.
export CARGO_BUILD_JOBS := if env("CADIO_JOBS", "") != "" { env("CADIO_JOBS") } else { `c=$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4); j=$((c - 2)); [ "$j" -lt 4 ] && j=4; echo "$j"` }
cargo := if os() == "linux" { "nice -n 10 ionice -c 3 cargo" } else { "nice -n 10 cargo" }

# Run independent read-only checks concurrently and emit deterministic output on completion.
_parallel +recipes:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p "$TMPDIR"
    work="$(mktemp -d)"
    pids=()
    names=()
    trap 'rm -rf "$work"' EXIT
    trap 'kill "${pids[@]}" 2>/dev/null || true; exit 130' INT TERM
    for recipe in {{recipes}}; do
        names+=("$recipe")
        just --justfile "{{justfile()}}" --working-directory "{{justfile_directory()}}" "$recipe" \
            >"$work/$recipe.log" 2>&1 &
        pids+=("$!")
    done
    status=0
    for i in "${!pids[@]}"; do
        rc=0
        wait "${pids[i]}" || rc=$?
        name="${names[i]}"
        if (( rc != 0 )); then
            status="$rc"
            printf '=== FAIL: %s (exit %d) ===\n' "$name" "$rc" >&2
            cat "$work/$name.log" >&2
        elif [[ -s "$work/$name.log" ]]; then
            cat "$work/$name.log"
        fi
    done
    exit "$status"

default:
    @just --list

# Check repository structure and code without network access.
check: deterministic-collections test-layout source-size arch-check governance-test release-check ast-check fmt-check clippy deny installer-check test doc-check spec-check

# Fast inner-loop static, architectural, spec, governance, and AST checks (parallel).
fast-check:
    @just --justfile "{{justfile()}}" --working-directory "{{justfile_directory()}}" _parallel static-checks governance-test spec-check ast-check

# Targeted inner-loop verification: parallel static checks + clippy + unit tests on affected crates.
verify-fast base="origin/main":
    python3 scripts/verify-changed.py --base {{base}}

fmt:
    {{cargo}} fmt --all

fmt-check:
    {{cargo}} fmt --all -- --check

clippy:
    {{cargo}} clippy --workspace --all-targets --offline --locked -- -D warnings

test:
    @mkdir -p "$TMPDIR"
    if command -v cargo-nextest >/dev/null 2>&1; then \
        {{cargo}} nextest run -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --offline --locked && \
        CADIO_DATA_HOME=$(mktemp -d) {{cargo}} nextest run -p cadio-app --lib --bins --offline --locked && \
        {{cargo}} test --doc --workspace --offline --locked && \
        CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --tests --offline --locked -- --test-threads=1; \
    else \
        {{cargo}} test -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --offline --locked && \
        CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --offline --locked -- --test-threads=1; \
    fi

doc-check:
    RUSTDOCFLAGS="-D warnings" {{cargo}} doc --workspace --no-deps --offline --locked

spec-check:
    openspec validate --all --strict --no-interactive

# Check that core modeling crates compile cleanly to wasm32-unknown-unknown without host-OS features
# and verify pure-core radial-5 kinematic evaluation offline.
wasm-check:
    @if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then \
        echo "error: wasm32-unknown-unknown target is not installed (install with: rustup target add wasm32-unknown-unknown)" >&2; \
        exit 1; \
    fi
    RUSTFLAGS="-D warnings" {{cargo}} check --offline --locked --target wasm32-unknown-unknown \
        -p cadio-model -p cadio-kernel -p cadio-design --no-default-features
    {{cargo}} test --offline --locked --profile ci -p cadio-design --no-default-features --test wasm_core_preview

# Check that the full Cadio NSH + wgpu application shell compiles cleanly to wasm32-unknown-unknown.
web-check:
    @if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then \
        echo "error: wasm32-unknown-unknown target is not installed (install with: rustup target add wasm32-unknown-unknown)" >&2; \
        exit 1; \
    fi
    RUSTFLAGS="-D warnings" {{cargo}} check --offline --locked --target wasm32-unknown-unknown \
        -p cadio-app --no-default-features --features nsh-web

# Build the full Cadio NSH WebAssembly cdylib bundle (.wasm + nsh.js + bindgen glue + index.html).
web-build out="website/public/app" profile="wasm-release":
    @if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then \
        echo "error: wasm32-unknown-unknown target is not installed (install with: rustup target add wasm32-unknown-unknown)" >&2; \
        exit 1; \
    fi
    python3 scripts/build-web-nsh.py --out {{out}} --profile {{profile}}

# Run deterministic Golden User Journeys (C1-C6) E2E suite against warm Cargo builds.
[positional-arguments]
e2e *args:
    @exec python3 scripts/run_golden_e2e.py "$@"

# Run exact-SHA Cadio Eval Scorecard (`kernel_eval` + `agent-bench` + `agent-demo`), receipt verifier, or next-version bumper.
[positional-arguments]
eval *args:
    @exec python3 scripts/run_eval_scorecard.py "$@"

# Score the offline Blend Lab sections with per-attempt subprocess isolation and emit one JSON report.
kernel-eval:
    #!/usr/bin/env bash
    set -euo pipefail
    {{cargo}} build --quiet --offline --locked --profile ci -p cadio-kernel --example blend_lab
    bin="${CARGO_TARGET_DIR}/ci/examples/blend_lab"
    if [[ -x "${bin}.exe" ]]; then bin="${bin}.exe"; fi
    python3 scripts/kernel_eval.py --manifest fixtures/kernel/blend-lab-manifest.json --run "$bin"

# Report Cadio's build footprint; `just disk prune` drops stale ones.
disk action="report":
    @sh scripts/disk.sh {{action}}

# Run the desktop shell. Needs a display; the core crates do not.
#
# Optimised, because this is the thing being judged: one frame with a body costs 27.6 ms in debug and
# 4.25 ms in release, and the difference is almost all layout and paint (20.7 ms against 0.57 ms). A
# recipe called `ui` should launch the build a person will use — `docs/decisions/just-ui-default.md`.
ui:
    {{cargo}} run -p cadio-app --release --offline --locked

# Run the shell unoptimised: minutes faster to build, and about ten times slower to run. For iterating
# on a compile error, not for judging how the window feels.
ui-debug:
    {{cargo}} run -p cadio-app --offline --locked

# Check the desktop shell and the rules that keep it layered.
# Run the worked example in docs/agent-workflow.md against a real channel, and check its numbers.
# The commands are extracted from the document and executed, so the two cannot drift apart.
agent-demo:
    {{cargo}} build -q -p cadio-app --offline --locked
    CADIO_BIN={{CARGO_TARGET_DIR}}/debug/cadio python3 scripts/agent-demo.py

# Run a script of commands headlessly, the way an agent would.
plan file:
    {{cargo}} run -q -p cadio-app --offline --locked -- run {{file}}

ui-check: ui-tokens ui-type ui-layering
    CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --offline --locked -- --test-threads=1

# Keep the pre-commit checks aligned with test-fast and CI (parallel).
static-checks:
    @just --justfile "{{justfile()}}" --working-directory "{{justfile_directory()}}" _parallel deterministic-collections ui-tokens ui-type ui-layering test-layout source-size arch-check

# Fast gate: parallel static/governance/spec checks plus workspace library unit tests.
test-fast:
    @just --justfile "{{justfile()}}" --working-directory "{{justfile_directory()}}" _parallel static-checks governance-test spec-check
    @mkdir -p "$TMPDIR"
    if command -v cargo-nextest >/dev/null 2>&1; then \
        CADIO_DATA_HOME=$(mktemp -d) {{cargo}} nextest run --workspace --lib --offline --locked; \
    else \
        {{cargo}} test -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --lib --offline --locked && \
        CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --lib --offline --locked -- --test-threads=1; \
    fi

# Keep cadio-app integration tests consolidated in the 6 domain suites (no stray top-level *.rs).
test-layout:
    @stray=$(find crates/cadio-app/tests -maxdepth 1 -type f -name '*.rs'); \
    if [ -n "$stray" ]; then \
        echo "test-layout: stray top-level integration test(s) under crates/cadio-app/tests/:" && echo "$stray" && exit 1; \
    fi

# UI, UX, and GPU display integration suites.
test-ui:
    @mkdir -p "$TMPDIR"
    CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --test ui_ux --test gpu_display --offline --locked -- --test-threads=1

# Agent channel, MCP, driver, and citation suites.
test-agent:
    @mkdir -p "$TMPDIR"
    CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --test agent --offline --locked -- --test-threads=1

# Design DSL crate tests and cadio-app DSL integration suite.
test-dsl:
    @mkdir -p "$TMPDIR"
    if command -v cargo-nextest >/dev/null 2>&1; then \
        {{cargo}} nextest run -p cadio-design --offline --locked && \
        {{cargo}} test --doc -p cadio-design --offline --locked; \
    else \
        {{cargo}} test -p cadio-design --offline --locked; \
    fi
    CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --test dsl --offline --locked -- --test-threads=1

# Core, session, and rendering code must use ordered collections (BTreeMap/BTreeSet) for K0 determinism.
deterministic-collections:
    @! LC_ALL=C grep -rnE '\b(HashMap|HashSet)\b' crates \
        --include='*.rs' \
        --exclude='icons.rs' \
        --exclude-dir='tests' \
        | LC_ALL=C grep -v '^\s*//' \
        || (echo "deterministic-collections: use BTreeMap/BTreeSet instead of HashMap/HashSet in crate src/ (K0 determinism)" && exit 1)

# Feature code may not name a colour; every colour comes from theme tokens.
ui-tokens:
    @! LC_ALL=C grep -rnE 'rgba?\(0x|rgba?\([0-9]|#[0-9a-fA-F]{6}\b|Rgba::new\([[:space:]]*[0-9]' crates/cadio-app/src \
        --include='*.rs' --exclude='theme.rs' \
        | LC_ALL=C grep -v '^\s*//' \
        || (echo "ui-tokens: a colour literal escaped the theme module" && exit 1)

# Every label comes from the type scale, not from a number at the call site.
ui-type:
    @! LC_ALL=C grep -rnE '(text_size|font_size)\((px\()?([0-9]|[.][0-9])' crates/cadio-app/src --include='*.rs' --exclude='theme.rs' \
        | LC_ALL=C grep -v '^\s*//' \
        || (echo "ui-type: a text size escaped the type scale" && exit 1)

# No core crate and no session module may depend on a windowing toolkit.
ui-layering:
    @! LC_ALL=C grep -rnE '\bgpui|winit|wgpu|raw.window|nsh[-_](core|gpu|engine|platform|ui|base)' crates/cadio-model crates/cadio-kernel \
        crates/cadio-exchange crates/cadio-viewer crates/cadio-design crates/cadio-app/src/session \
        --include='*.rs' --include='Cargo.toml' \
        || (echo "ui-layering: a core crate names a windowing toolkit" && exit 1)
    @! LC_ALL=C grep -rln '\bwgpu' crates --include='*.rs' --include='Cargo.toml' \
        | LC_ALL=C grep -vE '^crates/cadio-app/' \
        || (echo "ui-layering: wgpu is named outside cadio-app" && exit 1)

# Enforce Rust source-size ratchet (1,500-line cap for new/untouched files; baselined files may only shrink).
source-size:
    @bash scripts/check-rust-source-size.sh

# Enforce workspace crate-DAG ratchet and docs/architecture.md boundaries.
arch-check:
    @bash scripts/check-rust-architecture.sh

# Run self-sufficient ast-grep Rust lint rules (no-std-hashmap, no-prod-unwrap-expect, no-println-in-lib).
ast-check:
    @if command -v ast-grep >/dev/null 2>&1; then \
        ast-grep scan --config ast-grep/sgconfig.yml crates; \
    elif command -v sg >/dev/null 2>&1 && sg --version 2>/dev/null | grep -qi "ast-grep"; then \
        sg scan --config ast-grep/sgconfig.yml crates; \
    else \
        npx -y --package @ast-grep/cli ast-grep scan --config ast-grep/sgconfig.yml crates; \
    fi

# Self-test governance ratchet scripts (clean pass + synthetic violation failures).
governance-test:
    @bash scripts/test-governance-scripts.sh

# Audit dependency advisories, licenses, bans, and sources via cargo-deny.
deny:
    cargo deny check

# Gate the standalone `tools/cadio-installer` updater crate with tests, clippy, and cargo-deny.
installer-check:
    {{cargo}} test --manifest-path tools/cadio-installer/Cargo.toml --offline --locked
    {{cargo}} clippy --manifest-path tools/cadio-installer/Cargo.toml --all-targets --offline --locked -- -D warnings
    cargo deny --manifest-path tools/cadio-installer/Cargo.toml --config tools/cadio-installer/deny.toml check

# Run offline release publication, zero-rebuild promotion, Golden E2E, and Eval Scorecard test suites.
release-check:
    python3 scripts/tests/test_release_publish.py
    python3 scripts/tests/test_promote_release.py
    python3 scripts/tests/test_release_promotion_workflows.py
    python3 scripts/tests/test_golden_e2e.py
    python3 scripts/tests/test_eval_scorecard.py
    python3 scripts/tests/test_eval_llmfs_bridge.py
    python3 scripts/tests/test_local_daily_eval.py

# Check standalone fuzz targets compile.
fuzz-check:
    cargo check --manifest-path fuzz/Cargo.toml

# Detect unused dependencies across workspace crates via cargo-machete.
unused-deps:
    cargo machete crates

# Install repository git hooks from .githooks/.
hooks-install:
    git config core.hooksPath .githooks
    chmod +x .githooks/pre-commit .githooks/pre-push

# Run local flagship heterogeneous blind review (pass flags after recipe name).
[positional-arguments]
blind-review *args:
    @exec python3 scripts/blind_review.py "$@"

# Operate Cadio's local single-writer merge queue (classify|enqueue|drain|status).
[positional-arguments]
merge-queue *args:
    @exec python3 scripts/merge_queue.py "$@"

# Install locally built cadio-dev CLI without touching installed cadio or user stores.
[positional-arguments]
install-dev *args:
    @exec bash scripts/install-dev-cli.sh "$@"

# Typecheck and simulate the Quint formal specification (requires `quint`).
formal-check:
    @if ! command -v quint >/dev/null 2>&1; then \
        echo "error: quint is not installed (install with: npm install -g @informalsystems/quint@0.35.0)" >&2; \
        exit 1; \
    fi; \
    quint typecheck formal/plan_coedit.qnt && \
    quint test --backend=typescript formal/plan_coedit.qnt && \
    quint run --backend=typescript --invariant=invAll --max-samples=1000 --max-steps=40 --verbosity=1 formal/plan_coedit.qnt

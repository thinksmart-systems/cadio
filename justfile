# Keep build artifacts and temporary scratch files outside the repository and /tmp
# (many Linux systems mount /tmp as a small tmpfs).
export CARGO_TARGET_DIR := env("CARGO_TARGET_DIR", home_directory() / ".cache" / "cadio-target")
export TMPDIR := env("TMPDIR", home_directory() / ".cache" / "cadiotmp")

# Default to modest build concurrency and low scheduling priority so background gates
# keep the desktop responsive; override with CADIO_JOBS=<n>.
export CARGO_BUILD_JOBS := env("CADIO_JOBS", "2")
cargo := if os() == "linux" { "nice -n 10 ionice -c 3 cargo" } else { "nice -n 10 cargo" }

default:
    @just --list

# Check repository structure and code without network access.
check: deterministic-collections naming test-layout source-size arch-check governance-test fmt-check clippy deny test doc-check spec-check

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
        {{cargo}} test --doc -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --offline --locked; \
    else \
        {{cargo}} test -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --offline --locked; \
    fi
    CADIO_DATA_HOME=$(mktemp -d) {{cargo}} test -p cadio-app --offline --locked -- --test-threads=1

doc-check:
    RUSTDOCFLAGS="-D warnings" {{cargo}} doc --workspace --no-deps --offline --locked

spec-check:
    openspec validate --all --strict --no-interactive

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

# Fast gate: static checks plus workspace library unit tests.
test-fast: deterministic-collections ui-tokens ui-type ui-layering naming test-layout source-size arch-check governance-test spec-check
    if command -v cargo-nextest >/dev/null 2>&1; then \
        {{cargo}} nextest run -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --lib --offline --locked; \
    else \
        {{cargo}} test -p cadio-model -p cadio-kernel -p cadio-exchange -p cadio-viewer -p cadio-design --lib --offline --locked; \
    fi
    {{cargo}} test -p cadio-app --lib --offline --locked -- --test-threads=1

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
    @! grep -rnE '\b(HashMap|HashSet)\b' crates \
        --include='*.rs' \
        --exclude='icons.rs' \
        --exclude-dir='tests' \
        | grep -v '^\s*//' \
        || (echo "deterministic-collections: use BTreeMap/BTreeSet instead of HashMap/HashSet in crate src/ (K0 determinism)" && exit 1)

# Rust names its own things from CONTEXT.md: no third-party vendor prefixes in crates/.
naming:
    @! grep -rnE '\b(CAT[A-Z][a-z][A-Za-z0-9_]*|PK_[A-Z][A-Za-z0-9_]*)\b' crates --include='*.rs' \
        || (echo "naming: an identifier in crates/ carries a third-party prefix (see docs/provenance.md)" && exit 1)

# Feature code may not name a colour; every colour comes from theme tokens.
ui-tokens:
    @! grep -rnE 'rgba?\(0x|rgba?\([0-9]|#[0-9a-fA-F]{6}\b|Rgba::new\([[:space:]]*[0-9]' crates/cadio-app/src \
        --include='*.rs' --exclude='theme.rs' \
        | grep -v '^\s*//' \
        || (echo "ui-tokens: a colour literal escaped the theme module" && exit 1)

# Every label comes from the type scale, not from a number at the call site.
ui-type:
    @! grep -rnE '(text_size|font_size)\((px\()?([0-9]|[.][0-9])' crates/cadio-app/src --include='*.rs' --exclude='theme.rs' \
        | grep -v '^\s*//' \
        || (echo "ui-type: a text size escaped the type scale" && exit 1)

# No core crate and no session module may depend on a windowing toolkit.
ui-layering:
    @! grep -rnE '\bgpui|winit|wgpu|raw.window|nsh[-_](core|gpu|engine|platform|ui|base)' crates/cadio-model crates/cadio-kernel \
        crates/cadio-exchange crates/cadio-viewer crates/cadio-design crates/cadio-app/src/session \
        --include='*.rs' --include='Cargo.toml' \
        || (echo "ui-layering: a core crate names a windowing toolkit" && exit 1)
    @! grep -rln '\bwgpu' crates --include='*.rs' --include='Cargo.toml' \
        | grep -vE '^crates/cadio-app/' \
        || (echo "ui-layering: wgpu is named outside cadio-app" && exit 1)

# Enforce Rust source-size ratchet (1,500-line cap for new/untouched files; baselined files may only shrink).
source-size:
    @bash scripts/check-rust-source-size.sh

# Enforce workspace crate-DAG ratchet and docs/architecture.md boundaries.
arch-check:
    @bash scripts/check-rust-architecture.sh

# Self-test governance ratchet scripts (clean pass + synthetic violation failures).
governance-test:
    @bash scripts/test-governance-scripts.sh

# Audit dependency licenses, bans, and sources offline via cargo-deny.
deny:
    cargo deny --offline check licenses bans sources

# Detect unused dependencies across the workspace via cargo-machete.
unused-deps:
    cargo machete

# Install repository git hooks from .githooks/.
hooks-install:
    git config core.hooksPath .githooks
    chmod +x .githooks/pre-commit

# Typecheck and simulate the Quint formal specification (requires `quint`).
formal-check:
    @if command -v quint >/dev/null 2>&1; then \
        quint typecheck formal/plan_coedit.qnt && \
        quint run --invariant=invAll --max-samples=200 --max-steps=20 formal/plan_coedit.qnt; \
    else \
        echo "formal-check: quint is not installed; install with: npm install -g @informalsystems/quint"; \
    fi

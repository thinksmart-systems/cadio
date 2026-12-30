# Proposal: Deliver Custom Feature Packages (First-Class `.rs` DSL + Optional Sandboxed `.wasm` Compute Backend)

## Why

Cadio already has a typed `CustomFeatureSchema` / `CustomFeatureInstance` contract in `cadio-model`, canonical `! custom_feature <id> <json>` persistence under `# cadio-document 2`, an in-process `syn`-based Rust DSL evaluator (`cadio_design::eval_rust_dsl`), and a proven zero-import Wasm sandbox benchmark (`tools/blend-solver-lab/`, `#471`).

To deliver programmable parametric custom feature packages cleanly for both human engineers and AI agents:
1. **First-Class Primary Backend — Open-Source `.rs` DSL Feature Packages**: Most parametric engineering features should be readable, diffable, Git-friendly, AI-agent-editable `.rs` files declaring metadata (`type_id`, `display_name`, `category`, `summary`) and typed parameters (`id`, `label`, `kind`, `min`, `max`, `default`, `unit`) evaluated directly by `cadio-design`'s DSL interpreter with zero compile step and zero opaque binaries.
2. **Optional Secondary Backend — Sandboxed Zero-Import `.wasm` Compute Modules**: Heavy numerical or algorithmic custom features that exceed the DSL interpreter subset can run as compiled `.wasm` modules inside a deterministic pure-Rust `wasmi` interpreter confined strictly to `cadio-app`, enforcing zero ambient host imports, fuel/step limits, linear-memory caps, execution timeouts, output-size limits, and closed-schema geometry recipe validation through `cadio-kernel`.
3. **One Unified Schema & Mouse-Only Focus UI**: Both `.rs` DSL packages and `.wasm` compute modules share the exact same `CustomFeatureSchema`, unified registry/host, Focus Create one-click insertion (`focus_create.rs`), Adaptive Context Rail entry (`adaptive_rail.rs`), Focus Inspector live parameter editor (`focus_feature_params.rs`), `# cadio-document 2` persistence, deterministic replay, and single-step `doc.undo`/`doc.redo`.

## What Changes

1. **Unified Custom Feature Package Host (`crates/cadio-app/src/plugins/`)**:
   - Introduce `CustomFeaturePluginHost` inside `cadio-app` (keeping all five core crates `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design` 100% free of Wasm runtime, windowing, GPU, and browser/JS crates; guarded permanently in `scripts/check-rust-architecture.sh`).
   - **Primary `.rs` DSL Package Backend (`dsl_package.rs`)**:
     - Parses `@cadio-feature` metadata and `@param` typed schema declarations (covering `length`, `angle`, `count`, `bool` with `min`/`max`/`default`/`unit`) from readable `.rs` source files, validates defaults and pure-modeling record allowlists, substitutes validated parameter values deterministically, evaluates via `cadio_design::eval_rust_dsl`, and scopes all emitted record ids under `{instance_id}__<local_id>`.
     - Ships a real bundled `.rs` example custom feature: **Parametric Mounting Gusset** (`cadio.dsl/mounting_gusset`, `crates/cadio-app/assets/plugins/mounting_gusset.rs`).
   - **Optional `.wasm` Compute Backend (`wasm_sandbox.rs`, `abi.rs`)**:
     - Adds `wasmi = "2.0.6"` (MIT/Apache-2.0, pure-Rust interpreter with `validate`, `deterministic`, `prefer-btree-collections`, `portable-dispatch`, native + `wasm32-unknown-unknown` compatible) strictly to `crates/cadio-app/Cargo.toml`.
     - Implements zero-import ABI `cadio_cf_v1` with enforced zero host imports, deterministic fuel cap, linear-memory cap, cooperative wall-clock timeout, output-size cap, and closed-schema geometry recipe lowering (`ProfileExtrude`, `Box`, `Cylinder`, `Place`, `Boolean`, `Cut`, `Fillet`).
     - Ships a real reference Wasm compute feature: **Parametric Finned Heatsink** (`cadio.wasm/finned_heatsink`) built from pure-safe-Rust (`unsafe_code = "forbid"`, zero external deps) in `tools/wasm-custom-features/` and embedded at `crates/cadio-app/assets/plugins/finned_heatsink.wasm`.
   - Registers closed-schema command `doc.register_custom_feature` accepting inline `.rs` `source`, policy-scoped file `path` (`.rs` or `.wasm`, marked `"format": "path"` for `allow_paths`), or inline `wasm_base64` (plus optional narrowed Wasm sandbox bounds), and extends `doc.list_custom_features` with per-package metadata (`runtime`, `sha256`, `units`, and inspectable `source` for `.rs` DSL packages).
2. **Document Program Persistence & Replay (`document-program`)**:
   - Both `.rs` DSL packages and `.wasm` modules lower into ordinary `+` program records paired with canonical `! custom_feature <id> <json>` metadata under `# cadio-document 2`.
   - Guarantee deterministic replay across fresh sessions (including portable replay without the authoring package loaded), atomic `doc.undo`/`doc.redo`, and zero partial mutation on any DSL evaluation error or Wasm sandbox violation.
3. **Focus UI Integration (`cad-desktop-shell`)**:
   - Surface registered standalone custom features (`.rs` DSL packages and `.wasm` modules alike) inside **Focus Create** (`focus_create.rs`) for one-click insertion, auto-selecting the created solid and opening the Focus `Parameters` inspector.
   - Surface `Edit Feature` (`focus:rail:custom_params`) in the **Adaptive Context Rail** (`adaptive_rail.rs`) when a custom-feature solid is selected.
   - Render custom-feature typed parameter schemas directly in **Focus Inspector** (`focus_feature_params.rs`) with runtime badge (`DSL`/`WASM`/`STD`), units, `−`/`+` steppers, live numeric entry, inline bounds validation, boolean toggles, suppress/unsuppress toggle, and single-step `doc.undo`/`doc.redo`.

### Non-Goals

- Does NOT add any Wasm runtime, JIT, windowing, or GPU dependency to core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`).
- Does NOT expose WASI, ambient filesystem, network, clock, randomness, or arbitrary command execution to custom feature packages.
- Does NOT alter `# cadio-document 2` serialization for documents without custom features.

## Impact

- Affected specs: `cad-desktop-shell`, `document-program`.
- Affected workspace crates: `cadio-app` only (core crates untouched).
- New standalone Wasm plugin source crate (outside workspace): `tools/wasm-custom-features/`.
- Affected docs/contracts: `docs/agent-workflow.md`, `docs/roadmap.md`, `docs/product/roadmap.md`, `crates/cadio-app/tests/agent/custom_feature_contracts.rs`, `reviewed_scoped_commands` lists.

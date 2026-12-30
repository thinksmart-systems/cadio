# Design: Custom Feature Packages (`.rs` DSL Primary + Optional `.wasm` Compute Backend)

## 1. Architecture & Core Independence

Per `docs/architecture.md` and `AGENTS.md`, all five core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) remain free of Wasm runtimes, windowing, GPU, and browser/JS dependencies. `scripts/check-rust-architecture.sh` blocks `wasmi`, `wasmtime`, and `wasmer` from all core crates.

```text
  Primary: Open-Source .rs DSL Package          Optional Secondary: .wasm Compute Module
  (assets/plugins/mounting_gusset.rs)           (tools/wasm-custom-features/ -> finned_heatsink.wasm)
       │ readable, diffable, zero compile             │ compiled wasm32-unknown-unknown, zero imports
       ▼                                              ▼
  dsl_package.rs (cadio-design eval_rust_dsl)   wasm_sandbox.rs (wasmi 2.0.6, fuel/mem/timeout caps)
       └──────────────────────────┬───────────────────┘
                                  ▼
         crates/cadio-app/src/plugins/ (Unified CustomFeaturePluginHost)
             Shared CustomFeatureSchema · SHA-256 · Modeling Allowlist · Scoped IDs
                                  │
                                  ▼
         crates/cadio-app/src/session/custom_features.rs
             doc.register_custom_feature · doc.list_custom_features
             doc.apply_custom_feature · doc.edit_custom_feature · doc.set_custom_feature_suppressed
             Lowers to ordinary cadio-model Record entries -> cadio-kernel replay_editable
                                  │
                                  ▼
         crates/cadio-app/src/shell_nsh/{focus_create,adaptive_rail,focus_feature_params}.rs
             One-click Focus Create · Adaptive Rail Edit Feature · Focus Inspector live validation
```

## 2. Unified Schema & Package Contract (`abi.rs`)

Both backends produce the exact same validated `PackageSchema`:
- Metadata: `type_id` (namespaced, e.g. `cadio.dsl/mounting_gusset`, `cadio.wasm/finned_heatsink`), `version`, `display_name`, `category`, `summary`.
- Ordered `params: Vec<PackageParamSchema>`, each carrying:
  - `id` (unique identifier matching `[a-zA-Z0-9_-]`),
  - `label` (human-readable Focus Inspector label),
  - `kind` (`length` | `angle` | `count` | `bool`),
  - `min` / `max` (optional finite bounds, `min <= max`),
  - `default` (validated against `kind` and `min..=max` at registration time),
  - `unit` (validated against `kind`: e.g. `"mm"`, `"deg"`, `"ea"`, `""`),
  - optional `description`.
- Converts losslessly into `cadio_model::CustomFeatureSchema` for `doc.list_custom_features`, `CustomFeatureInstance` persistence, and `Pro`/`Focus` inspectors while preserving explicit `unit` strings and runtime metadata (`Dsl` vs `Wasm` vs `Builtin`).

## 3. Primary Backend: Open-Source `.rs` DSL Feature Package (`dsl_package.rs`)

- **Format**: Ordinary readable `.rs` source file with a structured `//! @cadio-feature` doc-comment header declaring metadata (`type_id`, `version`, `display_name`, `category`, `summary`) and `@param <id> | <label> | <kind> | ...` descriptors paired with top-level `#[param(range = ...)] const <id>: <ty> = <default>;` / `const <id>: bool = <default>;` declarations and a `pub fn ...() -> Part` builder.
- **Zero Compile Step & Agent-Editable**: Registered directly from text (`source`) or `.rs` file (`path`). The exact source text is retained in package metadata (`doc.list_custom_features`) so humans and AI agents can inspect, diff, modify, and re-register live without invoking `rustc`.
- **Safe Evaluation**:
  1. Validates parameter map against `PackageSchema`.
  2. Deterministically rewrites top-level `const` default literals (`rewrite_param_literal` for numeric/count params; exact literal replacement for `bool` constants).
  3. Evaluates via `cadio_design::eval_rust_dsl(&specialized_source)` (pure-Rust `syn` AST interpreter with bounded loop iterations, zero filesystem/network access, works identically on native desktop and `wasm32`).
  4. Evaluates document parameters and resolves bindings on the emitted `Document`, verifies every emitted `Record` belongs strictly to the pure modeling allowlist (rejecting any file I/O, export, save, or non-modeling command), and scopes every record id and operand reference under `{instance_id}__<local_id>` stamped `dsl:{type_id}`.
- **Bundled Reference `.rs` Package**: `crates/cadio-app/assets/plugins/mounting_gusset.rs` (`cadio.dsl/mounting_gusset`) — parametric right-angle mounting gusset bracket with triangular bevel rib (`rib_angle`), `bolt_count` (`1..=4`) base mounting holes, and optional `lightening_hole` (`bool`), verified against exact closed-form analytical volume.

## 4. Optional Secondary Backend: Sandboxed Zero-Import `.wasm` Compute Module (`wasm_sandbox.rs`)

- **Runtime**: `wasmi = "2.0.6"` (`default-features = false`, `features = ["std", "validate", "deterministic", "prefer-btree-collections", "portable-dispatch"]`), pure-Rust interpreter compiling cleanly to both native targets and `wasm32-unknown-unknown` (`just web-check`).
- **Zero-Import ABI (`cadio_cf_v1`)**:
  - Module size cap (`4 MiB`), zero permitted imports (`module.imports()` must be empty; any import refuses explicitly with `DisallowedImport`), declared initial linear memory checked against `max_memory_bytes`.
  - Required exports (exact name first, or unique pure-safe-Rust `--export-all` mangled match): `memory`, `cadio_cf_abi_version() -> i32` (must return `1`), `cadio_cf_alloc(i32) -> i32`, `cadio_cf_schema() -> i32`, `cadio_cf_build(i32, i32) -> i32`, `cadio_cf_output_ptr() -> i32`.
- **Fresh-Store Isolation & Bounds (`WasmSandboxLimits`)**:
  - Every call runs in a fresh `wasmi::Store` + `wasmi::Instance` (zero mutable state across calls).
  - Fuel cap (`default = 10_000_000`, `min = 1_000`, `hard_max = 50_000_000`) executed in cooperative fuel quanta (`50_000`) via `TypedFunc::call_resumable`, checking `crate::time::Instant::now() >= deadline` at every quantum boundary so BOTH deterministic fuel limits AND wall-clock timeouts (`default = 250 ms`, `hard_max = 2_000 ms`) are enforced on native AND `wasm32` with zero OS threads and zero `unsafe`.
  - Linear memory cap (`default = 4 MiB`, `min = 64 KiB`, `hard_max = 16 MiB`) enforced via `wasmi::StoreLimitsBuilder` and initial memory check.
  - Output payload cap (`default = 256 KiB`) checked with overflow-safe bounds arithmetic before decoding strict `#[serde(deny_unknown_fields)]` JSON `WasmBuildResponse` (`ProfileExtrude`, `Box`, `Cylinder`, `Place`, `Boolean`, `Cut`, `Fillet`, capped at `64` ops and `512` profile points).
- **Bundled Reference `.wasm` Module**: `tools/wasm-custom-features/` (`unsafe_code = "forbid"`, zero third-party deps, Apache-2.0) compiled to `crates/cadio-app/assets/plugins/finned_heatsink.wasm` (`cadio.wasm/finned_heatsink`), cached via `LazyLock` for fast `Session::new()` while still instantiating a fresh `Store` on every evaluation.

## 5. Command Surface, Security Policy, and Focus UI

- **Command `doc.register_custom_feature`** (`Group::Modify`, closed schema): accepts exactly one of `source` (inline `.rs` DSL), `path` (`.rs` or `.wasm`, annotated `#[schemars(extend("format" = "path"))]` so `agent::policy::scoped_commands` enforces `allow_paths`), or `wasm_base64`, plus optional narrowed Wasm limits (`max_fuel`, `max_memory_bytes`, `timeout_ms`).
- **Focus Create (`focus_create.rs`)**: Displays a hairline-divided `Custom features` section below `More shapes ▸` listing standalone registered custom features (`.rs` DSL packages with `DSL` tag, `.wasm` compute modules with `WASM` tag, and standalone built-ins) with one-click insert -> select primary output solid -> open Focus Inspector (`Parameters` drawer, `Params` tab). Scroll clamping preserves short-viewport containment and top-edge alignment.
- **Adaptive Context Rail (`adaptive_rail.rs`)**: When a custom-feature solid is selected, exposes `Edit Feature` (`focus:rail:custom_params`) to open Focus Inspector directly.
- **Focus Inspector (`focus_feature_params.rs`)**: Detects `CustomFeatureInstance` ownership of the inspected target and renders its typed schema (`length`, `angle`, `count`, `bool`, `enum`, `string`/`body_ref`) with runtime badge (`DSL`/`WASM`/`STD`), declared units, `−`/`+` steppers, live numeric inputs, inline `min`/`max` validation, suppress toggle, single-step `doc.undo`/`doc.redo`, and read-only fallback when the authoring package is absent.

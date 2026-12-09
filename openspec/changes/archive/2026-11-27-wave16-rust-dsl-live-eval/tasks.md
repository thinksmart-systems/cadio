# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave16-rust-dsl-live-eval/` (`proposal.md`, `design.md`, `tasks.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. Safe Rust DSL Evaluator and Strict AST Ownership (`crates/cadio-design`)

- [x] 2.1 Implement pure-Rust `syn`-based `eval_rust_dsl` in `crates/cadio-design/src/eval.rs` supporting `let` bindings, arithmetic/math expressions, `for` loops (`a..b`, `a..=b`, array tuples), all `Part` L1/L2 builders + `Sketch` + `Assembly::{new, place, fit}`, lowering to canonical `Document` (`parameters`/`bindings`) and `AstBindingMap`, with line/column `DslEvalError` diagnostics for unsupported Rust.
- [x] 2.2 Implement Strict AST Ownership `rewrite_ast_binding` in `crates/cadio-design/src/eval.rs` permitting in-place writes ONLY for `DirectLiteral` and `SingleVar` (`let name = lit`) while refusing `FormulaLocked` and `LoopLocked` with defining line diagnostics, and export from `crates/cadio-design/src/lib.rs`.
- [x] 2.3 Add public-interface tests in `crates/cadio-design/tests/eval_dsl.rs` covering lifted benchmark round-trips, `let` formulas, tuple `for` loops, L2 `Sketch` + constraints, `DirectLiteral`/`SingleVar` rewrites, `FormulaLocked`/`LoopLocked` refusals, and unsupported-syntax negative controls.

## 3. Session Integration, Closed-Schema Commands, Live Editor, and Badges (`crates/cadio-app`)

- [x] 3.1 Store user-authored Rust DSL source and `AstBindingMap` in `Session` (preserved across undo/redo snapshots) with zero windowing dependencies (`just ui-layering`).
- [x] 3.2 Register closed-schema, `.off_tile()`, zero-path commands `doc.apply_rust_dsl` (atomic 1-undo-step replay, non-mutating refusal on error) and `observe.ast_ownership` in `crates/cadio-app/src/session/builtin.rs`, enforcing `rewrite_ast_binding` on UI write-back.
- [x] 3.3 Implement `source:rust:edit`, Apply / `Ctrl+Enter` hot-reload, and inline non-clobbering diagnostics in `crates/cadio-app/src/shell/panes.rs` and `shell/mod.rs`.
- [x] 3.4 Render read-only `= <expr>` / `loop L<line>` badges with click-to-jump-to-definition across `Inspector` and `Rust DSL` tabs in `crates/cadio-app/src/shell/properties.rs` and `panes.rs`, preserving `112 px` / `66 px` fixed chrome heights.
- [x] 3.5 Add public-interface tests in `crates/cadio-app/tests/wave16_rust_dsl_live_eval.rs` covering `doc.apply_rust_dsl`, 1-step undo/redo buffer preservation, non-clobbering error handling, `observe.ast_ownership`, `source:rust:edit`, locked badge rendering, click-to-jump, and closed-schema/pathless policy checks.

## 4. Verification

- [x] 4.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and affected `cadio-design` and `cadio-app` test suites.

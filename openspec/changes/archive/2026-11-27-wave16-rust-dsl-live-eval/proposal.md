# Change: Wave 16 Live Rust DSL Evaluator, Strict AST Ownership, and In-Pane Editor

## Why

Wave 15 introduced first-class `Document` parameters, bindings, and `lift_document` parameter emission, while `upgrade-rust-dsl-workbench` added a read-only `Rust DSL` view with literal scrubbing over lifted `.cadio` text. Two authoring gaps remain:

1. **No fast, safe in-process Rust DSL evaluation**: Editing Rust DSL currently requires an external `rustc`/Cargo build or falls back to lifted `.cadio` text, preventing sub-second live editing of parametric `let` variables, math formulas, `for` loops, `Part` L1/L2 builders, and `Assembly` compositions in the desktop workbench.
2. **No Strict AST Ownership boundary for UI write-back**: When a numeric value comes from a computed formula (`let w = base * 2.0;`) or a `for` loop iteration, UI scrubbing or Inspector edits lack a mechanical ownership model distinguishing directly editable literals and single-variable `let` bindings from formula-locked and loop-locked expressions.

This change delivers an in-process `syn`-based Rust DSL subset evaluator (`eval_rust_dsl`), Strict AST Ownership (`AstBindingMap` + `rewrite_ast_binding`), and live in-pane editing with non-clobbering diagnostics and locked badges in `cadio-app`. Arbitrary Rust outside the safe subset continues to require an external `cargo` build and is refused cleanly with line/column diagnostics.

## What Changes

- **Design Source (`crates/cadio-design`)**:
  - Add pure-Rust `syn`-based `eval_rust_dsl` evaluating `let <name>[: f64] = <expr>;`, arithmetic and math expressions (`+ - * /`, unary `-`, parens, `mm(...)`, `pi`, trig/`sqrt`/`min`/`max`/`abs`), `for` loops (`a..b`, `a..=b`, array tuples), all `Part` L1/L2 builders, and `Assembly::{new, place, fit}` into a canonical `Document` (`parameters`/`bindings`).
  - Produce an `AstBindingMap` classifying every emitted numeric input as `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked`, and refuse unsupported Rust syntax with line/column diagnostics.
  - Add `rewrite_ast_binding` enforcing Strict AST Ownership: in-place source mutation ONLY for `DirectLiteral` and `SingleVar` (`let name = lit`), refusing `FormulaLocked` and `LoopLocked` with a clear diagnostic naming the defining line.
- **Desktop Shell (`crates/cadio-app`)**:
  - Register closed-schema, `.off_tile()`, zero-path commands `doc.apply_rust_dsl` (atomic 1-undo-step replay preserving user-authored Rust buffer and `AstBindingMap`) and `observe.ast_ownership`.
  - Upgrade the `Rust DSL` mode in `text:pane` into a live editor (`source:rust:edit`, Apply / `Ctrl+Enter` hot-reload) displaying inline diagnostics without clobbering 3D geometry on error.
  - Display locked read-only formula/loop badges (`= <expr>` / `loop L<line>`) with click-to-jump-to-definition across the `Inspector` and `Rust DSL` tabs while preserving `112 px` / `66 px` fixed chrome heights.

## Impact

- Affected specs: `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-design`, `cadio-app`.
- Preserves `docs/architecture.md` crate dependency direction (`cadio-design` remains independent of `cadio-app`; `cadio-app/src/session/` remains free of windowing dependencies), `the_scoped_commands_are_the_reviewed_ones`, and `112 px` / `66 px` shell chrome invariants.

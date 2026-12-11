# Design: Wave 16 Live Rust DSL Evaluator, Strict AST Ownership, and In-Pane Editor

## 1. Safe `syn`-Based Rust DSL Evaluator & Strict AST Ownership (`crates/cadio-design`)

1. **In-Process Subset Evaluator (`crates/cadio-design/src/eval.rs`)**:
   - `eval_rust_dsl(source: &str) -> Result<EvaluatedDesign, DslEvalError>` parses Rust source with `syn::parse_file` and computes exact 1-based line/column and byte offsets from source text (reusing the span-offset helpers established in `crates/cadio-design/src/source.rs`). No `rustc` subprocess is spawned.
   - Supported constructs:
     - Top-level `fn <name>() -> Part`, `fn <name>() -> Assembly`, or `fn <name>() -> Result<Assembly, String>`.
     - `let [mut] <name>[: <type>] = <expr>;` bindings supporting `f64` literals, `+ - * /`, unary `-`, parentheses, `mm(...)`, `pi` / `std::f64::consts::PI`, and `abs`, `min`, `max`, `sqrt`, `sin`, `cos`, `tan`, `powi`, `powf`, `pow`, `floor`, `ceil`, `round`, `to_radians`, `to_degrees`.
     - `for <pat> in <start>..<end>` / `<start>..=<end>` / `[...]` (including tuple patterns such as `(x, y, z)`) running body statements over `part = part.<method>(...);` and `assembly = assembly.place(...)?;`.
     - All `Part` L1/L2 builders (`box_`, `box_on`, `box_named`, `box_on_named`, `cylinder`, `cylinder_named`, `slot`, `slot_on`, `slot_named`, `slot_on_named`, `revolve`, `revolve_named`, `revolve_about`, `cut_hole`, `cut_hole_at`, `fillet`, `fillet_edges`, `shell`, `union`, `subtract`, `intersect`, `place_feature`, `hide`, `dimension`, `sketch`, `set_constraints`, `param`, `bind`, `rule`, and `.feature(...)`) plus `Sketch::on(Plane::...)` (`named`, `at`, `points`, `closed_loop`, `arc`, `hole`, `constrain(|c| ...)`, `extrude`, `extrude_symmetric`, `extrude_on`) and `Assembly::{new, place, fit}` with `Placement::{origin, at, turned, tilted, rolled}`.
   - Unsupported Rust constructs (arbitrary closures beyond `.constrain(|c| ...)`, trait impls, arbitrary `std` calls, or non-finite values) fail deterministically with `DslEvalError` carrying 1-based line and column diagnostics.
   - Lowers into a canonical `cadio_model::Document` (populating `parameters` for `let` bindings and resolving `bindings`) alongside `AstBindingMap`.

2. **AST Ownership Classification & Write-Back (`AstBindingMap`, `rewrite_ast_binding`)**:
   - Every emitted numeric input `(record_index, json_key)` is classified into one of four `AstOwnership` variants:
     - `DirectLiteral { line, byte_start, byte_end, value }`: literal argument directly on the builder/constraint call.
     - `SingleVar { name, def_line, byte_start, byte_end, value }`: identifier referencing a `let <name> = <literal>;` binding outside loops and without compound operators.
     - `FormulaLocked { expr, line, value }`: compound arithmetic/function expression or derived variable expression.
     - `LoopLocked { loop_line, expr, value }`: expression evaluated inside a `for` loop body or bound to a loop variable.
   - `rewrite_ast_binding(source: &str, target: &AstOwnership, new_value: f64) -> Result<String, EditError>` mutates ONLY `DirectLiteral` or `SingleVar` byte ranges in place, preserving all comments, formatting, loops, and formulas, and refuses `FormulaLocked` and `LoopLocked` with a diagnostic naming the formula or loop line.

## 2. Live Rust DSL Session Replay, Commands, Editor, and Badges (`crates/cadio-app`)

1. **Session State & Replay (`crates/cadio-app/src/session/`)**:
   - `Session` retains the optional user-authored Rust DSL source buffer and evaluated `AstBindingMap` alongside undo/redo snapshots so `doc.undo` / `doc.redo` and `doc.save` / `doc.open` interactions never lose authoring provenance or ownership state.
   - `crates/cadio-app/src/session/` remains strictly free of windowing/GPU dependencies (`just ui-layering`).

2. **Closed-Schema Commands (`crates/cadio-app/src/session/builtin.rs`)**:
   - `doc.apply_rust_dsl { source }` (`.off_tile()`, `#[serde(deny_unknown_fields)]`, zero host path fields, recorded): evaluates `source` via `eval_rust_dsl`, replays the lowered canonical `Document` atomically as **1 undo step**, and updates the stored Rust buffer and `AstBindingMap`. On syntax, evaluation, or kernel error, refuses cleanly without mutating `Session` geometry, `revision()`, `undo_depth()`, or `is_dirty()`.
   - `observe.ast_ownership {}` (`.off_tile()`, `#[serde(deny_unknown_fields)]`, zero host path fields, read-only): returns classified ownership entries (`record_index`, `json_key`, `kind`, `line`, `expr`/`name`, `value`) for the active document.
   - Existing `ui.source_scrub` / Inspector parameter writes route through `rewrite_ast_binding` when a user-authored Rust DSL buffer is active, refusing `FormulaLocked` and `LoopLocked` targets cleanly.

3. **In-Pane Editor & Cross-Tab Badges (`crates/cadio-app/src/shell/{panes.rs,properties.rs,mod.rs}`)**:
   - `text:pane` in `Rust DSL` mode renders an editable `source:rust:edit` text surface with an `Apply` button and `Ctrl+Enter` shortcut invoking `doc.apply_rust_dsl`. Failed applies display inline line/column diagnostics in the pane while keeping the existing 3D viewport model intact.
   - Inspector parameter rows and Rust DSL views display read-only badges (`= <expr>` for `FormulaLocked`, `loop L<line>` for `LoopLocked`) and click-to-jump actions that focus the Rust DSL tab and highlight `source:rust:line:{line}` (and vice versa from Rust DSL to Inspector), while preserving `112 px` top token sum and `66 px` bottom chrome heights.

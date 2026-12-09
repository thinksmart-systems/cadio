## ADDED Requirements

### Requirement: Pure-Rust syn-based safe Rust DSL subset evaluator

`eval_rust_dsl` SHALL evaluate a `syn`-parsed Rust DSL subset without `rustc`: `let` bindings, math (`+ - * /`, unary `-`, parens, `mm(...)`, `pi`, trig/`sqrt`/`min`/`max`/`abs`), `for` (`a..b`, `a..=b`, array tuples), `Part` L1/L2 (`box_*`, `cylinder*`, `slot*`, `revolve*`, `sketch`, `Sketch::on`, `.constrain`, `fillet*`, `shell`, `cut_hole*`, `union`/`subtract`/`intersect`, `place_feature`, `hide`, `dimension`), and `Assembly::{new, place, fit}`.

#### Scenario: Evaluate parametric let formulas, loops, L2 Sketch, and Assembly into a Document

- **WHEN** `eval_rust_dsl` evaluates a valid Rust DSL source using `let <name>[: f64] = <expr>;`, math expressions, `for` loops (`a..b`, `a..=b`, or tuple arrays), `Part` L1/L2 builders including `Sketch::on` + `.constrain(...)`, and `Assembly::{new, place, fit}`
- **THEN** evaluation succeeds in-process without spawning `rustc` and lowers to a canonical `Document` with `parameters` and `bindings`
- **AND** re-evaluating a lifted document produces geometry and parameters matching the source document

#### Scenario: Refuse unsupported Rust syntax with line and column diagnostics

- **WHEN** `eval_rust_dsl` receives unparsable Rust or unsupported arbitrary Rust constructs outside the safe DSL subset
- **THEN** it returns `DslEvalError` reporting the 1-based line and column diagnostic without panicking or mutating external state

### Requirement: Canonical Document lowering and AstBindingMap ownership classification

`eval_rust_dsl` SHALL lower the evaluated DSL to a canonical `Document` (`parameters` and `bindings`) paired with an `AstBindingMap` classifying every emitted numeric input as `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked`, and SHALL refuse unsupported Rust syntax with a line/column diagnostic.

#### Scenario: Classify DirectLiteral, SingleVar, FormulaLocked, and LoopLocked numeric inputs

- **WHEN** `eval_rust_dsl` evaluates a design mixing direct numeric literals, `let w = 40.0;` bindings, derived formulas (`let h = w / 2.0;` or `w + 5.0`), and expressions inside a `for` loop
- **THEN** `AstBindingMap` classifies each `(record_index, json_key)` input accurately as `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked` with exact line and byte-span metadata

### Requirement: Strict AST ownership write-back via rewrite_ast_binding

`rewrite_ast_binding` SHALL mutate Rust DSL source in place ONLY when the target entry is `DirectLiteral` or `SingleVar` (`let name = lit`), preserving formatting and comments, and SHALL refuse `FormulaLocked` and `LoopLocked` targets with a clear diagnostic naming the defining formula or loop line.

#### Scenario: Rewrite DirectLiteral and SingleVar targets in place preserving comments and structure

- **WHEN** `rewrite_ast_binding` writes a new finite `f64` value for a `DirectLiteral` or `SingleVar` (`let name = <lit>;`) entry
- **THEN** only that target literal byte range changes in the Rust source while surrounding comments, formatting, loops, and formulas remain intact

#### Scenario: Refuse UI write-back on FormulaLocked and LoopLocked targets with defining line

- **WHEN** `rewrite_ast_binding` is invoked on a `FormulaLocked` or `LoopLocked` entry
- **THEN** it returns an `EditError` refusing the overwrite and naming the defining formula expression or loop line, leaving the source string unchanged

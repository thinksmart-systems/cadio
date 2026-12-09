## ADDED Requirements

### Requirement: Part M4 builders and general_fuse boolean fallback in cadio-design

`Part` SHALL expose `datum_plane`, `datum_axis`, `chamfer`, `fillet_variable`, `draft`, `sweep`, and `loft` lowering to canonical `Document` records with `SourceLocation`, resolving named datums during evaluation, and falling back to `cadio_kernel::fuse::general_fuse` in `Part::{union, subtract, intersect}` on `KernelError::Unsupported`.

#### Scenario: Author and evaluate M4 Part features, named datums, and general_fuse fallback

- **WHEN** a `Part` constructs a named `datum_plane` or `datum_axis`, applies `chamfer`, `fillet_variable`, `draft`, `sweep`, or `loft` (referencing datums by name), or combines curved/non-prismatic solids via `union`, `subtract`, or `intersect` where `combine_bodies` returns `KernelError::Unsupported`
- **THEN** `Part` lowers each statement to its canonical `cadio_model::commands` record with `SourceLocation`, resolves datum references and M4 kernel geometry deterministically, and executes the boolean fallback via `cadio_kernel::fuse::general_fuse` while refusing invalid inputs cleanly

### Requirement: eval_rust_dsl, lift_document, and dsl_tokens support for M4 Rust DSL

`eval_rust_dsl` SHALL evaluate `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}` with `AstBindingMap` ownership and `rewrite_ast_binding`, `lift_document` SHALL lift M4 records with source links, and `tokenize_rust_dsl` SHALL classify M4 types/builders contiguously over `0..source.len()`.

#### Scenario: Evaluate, rewrite, lift, and highlight M4 Rust DSL programs deterministically

- **WHEN** `eval_rust_dsl` evaluates a Rust DSL program using `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}`, `rewrite_ast_binding` edits a writable scalar input, `lift_document` lifts the resulting `Document`, and `tokenize_rust_dsl` scans the source
- **THEN** `eval_rust_dsl` produces canonical `Document` records and accurate `AstBindingMap` ownership classifications (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`), `rewrite_ast_binding` preserves comments/formatting while refusing locked formulas/loops, `lift_document` round-trips M4 features with `LiftedLineLink`/`LiftedLiteralLink` provenance, and `tokenize_rust_dsl` classifies M4 parameter types under `DslTokenKind::TypeOrBuilder`

## ADDED Requirements

### Requirement: Direct B-Rep modeling, defeaturing, and explicit healing builders in cadio-design Rust DSL

`cadio-design` SHALL expose `Part::{offset_faces, move_faces, delete_faces, defeature, heal}`, evaluate them in `eval_rust_dsl` and `eval_rust_dsl_with_overrides` with `AstBindingMap` ownership classification, lift them back via `lift_document` with zero `UnliftedRecord`s, and highlight them contiguously via `dsl_tokens::tokenize_rust_dsl`.

#### Scenario: Evaluate, lift, rewrite literals, and tokenize Part direct modeling, defeature, and heal chains

- **WHEN** a `cadio-design` Rust source invokes `Part::offset_faces`, `Part::move_faces`, `Part::delete_faces`, `Part::defeature`, or `Part::heal`, is evaluated via `eval_rust_dsl`, lifted via `lift_document`, and scanned by `tokenize_rust_dsl`
- **THEN** `eval_rust_dsl` lowers each call into the corresponding typed `cadio_model::commands` record (`doc.offset_faces`, `doc.move_faces`, `doc.delete_faces`, `doc.defeature`, `doc.heal`) and registers scalar arguments (`distance`, translation components, `sew_tolerance`, `min_edge_length`) in `AstBindingMap` (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`)
- **AND** `lift_document` emits equivalent `Part` method calls with zero `UnliftedRecord`s, `rewrite_ast_binding` edits direct/single-var scalars while respecting locked expressions, and `tokenize_rust_dsl` produces contiguous ordered `DslToken` spans covering `0..source.len()`

#### Scenario: Refuse invalid parameters or out-of-closure direct/defeature/heal DSL arguments

- **WHEN** a Rust design source supplies non-finite parameters, empty face lists for `offset_faces`/`move_faces`/`delete_faces`, invalid `defeature` modes, or negative `heal` tolerances
- **THEN** `eval_rust_dsl` refuses cleanly with a structured diagnostic naming the offending argument without emitting invalid Document Program records

## ADDED Requirements

### Requirement: Assembly::mate fluent builder lowering to doc.mate

`Assembly::mate(...)` SHALL declare typed parent-child mates using `MateKind`, `TopologyAnchor`, and optional scalar values, validating parameters against `cadio-model` and lowering deterministically to `doc.mate` records with `SourceLocation` provenance.

#### Scenario: Author Assembly::mate chain and lower to doc.mate records

- **WHEN** an `Assembly` chains `.place(...)` and `.mate(...)` calls for supported `MateKind` variants
- **THEN** `Assembly::lower()` emits canonical `doc.mate` records following the placed occurrences with recorded `SourceLocation` metadata
- **AND** invalid anchors, non-finite values, or cycle-forming mates refuse cleanly with an explanatory error

### Requirement: lift_document emits .mate(...) chains with zero unlifted commands

`lift_document(&Document) -> LiftedDesign` SHALL lift `doc.mate` records into fluent `.mate(...)` calls on `Assembly` with zero unlifted commands (`is_complete() == true`) while preserving `LiftedLineLink` and `LiftedLiteralLink` provenance.

#### Scenario: Lift mated assembly document cleanly without unlifted records

- **WHEN** `lift_document` processes a `Document` containing `doc.occurrence` and `doc.mate` records
- **THEN** the lifted Rust source emits `.mate(...)` calls inside the assembly function with `unlifted` empty and `is_complete() == true`
- **AND** `LiftedLineLink` and `LiftedLiteralLink` map mate scalar arguments to their owning `doc.mate` records

### Requirement: eval_rust_dsl evaluates .mate(...) chains with AST ownership

`eval_rust_dsl` SHALL evaluate `.mate(...)` chains on `Assembly` in-process without `rustc`, lowering to canonical `doc.mate` records and classifying mate scalar arguments in `AstBindingMap` under Strict AST Ownership.

#### Scenario: Evaluate .mate(...) chains in Rust DSL and classify scalar inputs

- **WHEN** `eval_rust_dsl` evaluates a Rust DSL assembly containing `.mate(...)` calls with literals, `let` bindings, or math formulas
- **THEN** it produces canonical `Document` `doc.mate` records whose evaluated placements match `Assembly::lower()`
- **AND** `AstBindingMap` records `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked` ownership for each mate scalar

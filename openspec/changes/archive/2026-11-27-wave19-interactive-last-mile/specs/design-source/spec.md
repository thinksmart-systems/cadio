## ADDED Requirements

### Requirement: Deterministic Rust DSL tokenizer and syntax-highlight categories

`cadio-design` SHALL provide a pure-Rust tokenizer classifying `cadio-design` L1/L2/L3 Rust DSL source into contiguous, ordered byte-span categories (`Keyword`, `TypeOrBuilder`, `Number`, `String`, `Comment`, `Operator`, `Identifier`, `Whitespace`) without weakening `AstBindingMap` ownership or literal/lock spans.

#### Scenario: Tokenize L1/L2/L3 Rust DSL contiguously with exact byte spans

- **WHEN** the `cadio-design` tokenizer scans a valid or partially edited L1/L2/L3 Rust DSL source buffer containing `let` bindings, `for` loops, `Part`/`Sketch`/`Assembly` calls, unit helpers, comments, strings, and numeric literals
- **THEN** emitted tokens cover `0..source.len()` contiguously in ascending byte order with accurate categories and deterministic bytes across repeated runs
- **AND** `AstBindingMap` classification (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`), literal byte spans, and `rewrite_ast_binding` Strict AST Ownership checks remain unchanged

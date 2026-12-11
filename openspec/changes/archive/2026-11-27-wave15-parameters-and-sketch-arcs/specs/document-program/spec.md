## ADDED Requirements

### Requirement: First-class document parameters and bindings with byte-identical empty serialization

`Document` SHALL hold `parameters` (`! param <name> = <expr>`) and `bindings` (`! bind <target> = <expr>`) serialized in sorted canonical order ONLY when non-empty. Documents with empty `parameters` and `bindings` SHALL yield byte-identical `to_text()` and `digest()` output to baseline Schema 2 documents.

#### Scenario: Save and round-trip a document with parameters and bindings

- **WHEN** a document defines `! param` and `! bind` entries and is serialized via `to_text()` and parsed via `Document::parse`
- **THEN** `to_text()` emits sorted `! param <name> = <expr>` and `! bind <target> = <expr>` directives under `# cadio-document 2`
- **AND** re-serialising the parsed document produces identical bytes and an identical `digest()`

#### Scenario: Empty parameters and bindings preserve byte-identical Schema 2 output

- **WHEN** a document has empty `parameters` and `bindings`
- **THEN** `to_text()` emits zero `! param` or `! bind` lines
- **AND** `to_text()` and `digest()` are byte-identical to pre-parameter Schema 2 documents

#### Scenario: Malformed parameter or binding directives refuse on load

- **WHEN** `Document::parse` encounters an invalid parameter identifier, empty expression, or malformed `! param` / `! bind` syntax
- **THEN** loading fails with a structured `DocumentError` naming the line without producing a partial document

### Requirement: Topological cycle-checked mathematical expression evaluation

Document parameters SHALL evaluate via a pure-Rust deterministic parser supporting `+`, `-`, `*`, `/`, unary `-`, parentheses, `pi`, and `abs`, `min`, `max`, `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `floor`, `ceil`, `round`, `pow`, `to_rad`, and `to_deg` in topological order, refusing cycles and math errors by name.

#### Scenario: Evaluate chained parameters with operator precedence and functions

- **WHEN** parameters reference earlier or later parameters using arithmetic precedence, unary `-`, parentheses, `pi`, and supported math functions
- **THEN** `evaluate_parameters` sorts dependencies topologically and returns deterministic finite `f64` values for every parameter

#### Scenario: Cycles, unknown identifiers, and invalid math refuse cleanly

- **WHEN** a parameter expression contains a self-reference, dependency cycle, unknown identifier, unknown function, wrong arity, division by zero, or non-finite result
- **THEN** evaluation returns a named `ExpressionError` identifying the failure without panicking

### Requirement: Binding resolution applies finite scalars before kernel evaluation

Before kernel evaluation, `Document` SHALL evaluate each `! bind <target> = <expr>` against evaluated parameters and apply the finite `f64` scalar to the addressed `Record` field or nested element in `program`, refusing unknown records or invalid paths without partial mutation.

#### Scenario: Resolve bindings onto top-level and nested record fields

- **WHEN** `resolve_bindings` runs on bindings targeting top-level fields (`h1.width`) and nested constraint or point array fields (`h2.constraints[2].value`)
- **THEN** each target record's parameter JSON updates to the evaluated finite `f64` scalar before kernel evaluation

#### Scenario: Unknown binding targets or non-finite values refuse cleanly

- **WHEN** a binding references an unknown record id, missing field, out-of-bounds array index, or an expression evaluating to `NaN` or `inf`
- **THEN** `resolve_bindings` returns `ExpressionError` and leaves the document's program unchanged

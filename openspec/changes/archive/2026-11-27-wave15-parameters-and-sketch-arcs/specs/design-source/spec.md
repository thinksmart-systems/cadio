## ADDED Requirements

### Requirement: Part parameters and Sketch radius constraint lowering

`Part::param(name, expr)` SHALL declare named parameter expressions on a part and `ConstraintBuilder::radius(arc, value)` SHALL declare arc radius constraints on L2 `Sketch`, lowering deterministically to `Document` parameters, bindings, and `doc.set_constraints` records.

#### Scenario: Author Part::param and ConstraintBuilder::radius and lower to Document

- **WHEN** a `Part` declares parameters via `Part::param(name, expr)` and attaches an L2 `Sketch` using `ConstraintBuilder::radius(arc, value)` inside `.constrain(|c| ...)`
- **THEN** lowering populates `Document::parameters` (and matching `Document::bindings` where bound) and emits `doc.set_constraints` containing `{ "kind": "radius", "arc": arc, "value": value }`
- **AND** existing `Part`, `Sketch`, and `Rule` APIs remain backward-compatible

#### Scenario: Invalid parameter declarations or radius constraints refuse before build

- **WHEN** `Part::param` defines a cyclic or malformed expression, or `ConstraintBuilder::radius` specifies a non-positive or non-finite value
- **THEN** lowering/validation refuses cleanly with an explanatory error naming the parameter or constraint

### Requirement: Clean lift_document emission for parameters, bound expressions, and arc radius

`lift_document(&Document) -> LiftedDesign` SHALL emit `let <name>: f64 = <expr>;` declarations for document parameters paired with bound expressions on feature and constraint arguments and `c.radius(...)` inside `Sketch::constrain` blocks while preserving link provenance.

#### Scenario: Lift parameterized document into let declarations, bound expressions, and radius constraints

- **WHEN** `lift_document` processes a `Document` carrying `parameters`, `bindings`, and `Radius` sketch constraints
- **THEN** the generated Rust source emits `let <name>: f64 = <expr>;` declarations, pairs bound record fields with their parameter expressions, and emits `c.radius(arc, value)` inside `Sketch::constrain(|c| ...)`
- **AND** `is_complete()` remains `true` with empty `unlifted` when all commands are supported

#### Scenario: Parameter declarations and bound arguments preserve line and literal links

- **WHEN** `lift_document` lifts parameter declarations, bound expressions, and `Radius` constraints
- **THEN** `LiftedLineLink` and `LiftedLiteralLink` record valid source spans mapped to their owning parameter or `doc.set_constraints` record without breaking literal scrubbing

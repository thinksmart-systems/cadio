## ADDED Requirements

### Requirement: Multi-view review sheet returns visual and numeric evidence in one call

The command surface SHALL provide `observe.review_sheet`, a read-only command that renders a deterministic 2×2 contact sheet (`Iso`, `Top`, `Front`, `Right`), an optional section cutaway when requested, and a structured engineering summary (`body_count`, `clash_count`, `rule_failures`, `refusals`) in a single invocation. Invalid section specifications SHALL be refused with a structured error before rendering.

#### Scenario: Agent requests a four-view review sheet with section cutaway

- **WHEN** an agent calls `observe.review_sheet` with `{ "section": { "axis": "z", "offset": 0.0 } }` on a loaded assembly
- **THEN** the command returns a single 2×2 contact-sheet image, the Z-section image, and the structured clash/rule counts in one response without mutating document revision or undo history

#### Scenario: Invalid section axis is refused explicitly

- **WHEN** an agent calls `observe.review_sheet` with `{ "section": { "axis": "w", "offset": 0.0 } }`
- **THEN** the command fails with a typed `invalid_params` refusal naming the supported axes (`x`, `y`, `z`)

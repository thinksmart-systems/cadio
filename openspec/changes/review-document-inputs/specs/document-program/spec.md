## ADDED Requirements

### Requirement: Review changes to authored inputs

Document comparison and patch review SHALL name changes to parameter expressions, bindings, configurations and the active row even when the displayed geometry does not change.

#### Scenario: Inactive configuration
- **WHEN** an agent adds an alternative width to the saved product
- **THEN** the plan comparison and the reviewed patch name the new row and show its contents with zero material change

#### Scenario: Same value with a new formula
- **WHEN** a binding or formula changes without moving a face
- **THEN** the comparison preserves the old and new expressions

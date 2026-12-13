## ADDED Requirements

### Requirement: Variant overrides use document identities

A floating-point override SHALL address the registered document parameter. Selecting a value SHALL NOT change which input a part depends on.

#### Scenario: A plate and a rail have separate local width variables
- **WHEN** the plate or rail input changes, including a change to the other part's default width
- **THEN** only the intended dimension changes and the program and measured bill agree on each width

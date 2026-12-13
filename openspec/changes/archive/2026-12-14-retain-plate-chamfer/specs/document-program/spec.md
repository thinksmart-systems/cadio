## ADDED Requirements

### Requirement: A chamfer on rectangular stock participates in rebuild

A change to the stock dimensions SHALL reapply the stated bevel on the generating edges after earlier face displacements.

#### Scenario: An edge bevel outgrows its support
- **WHEN** a proposed stock size cannot keep the chamfer
- **THEN** the resize is refused without changing geometry or undo history
- **AND** a valid size change after reopening keeps the bevel on the original edge

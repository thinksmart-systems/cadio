## ADDED Requirements

### Requirement: Reviews show changes to placement order and external inputs

A document diff SHALL report changed predecessors among surviving records and the before and after sources of changed links.

#### Scenario: Two placement operations exchange order
- **WHEN** a plate moves from X=80 to X=12 by exchanging two operations
- **THEN** review names the operations with the changed predecessors and undo restores X=80

#### Scenario: A link changes in place
- **WHEN** only the referenced plate version changes
- **THEN** the review identifies the definition, path and changed digest

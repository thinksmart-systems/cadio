## ADDED Requirements

### Requirement: Persistent Boolean operands

A successful Boolean creation SHALL record the resolved operands in order. Journalled cuts SHALL retain the cut command and combination tiles SHALL record their canonical Boolean operation.

#### Scenario: Replaying a selection in a fresh session

- **WHEN** a user selects a plate and a placed cutter, runs Cut with no explicit operands, saves and reopens the document
- **THEN** the reopened part has the same cut at the same position without selecting either body again

## ADDED Requirements

### Requirement: The Rust editor preserves unsupported operations

The desktop SHALL allow inspection of partial Rust output and SHALL refuse editing or applying that output as a replacement for the current document.

#### Scenario: A document contains an unsupported drawing
- **WHEN** the model contains a drawing command without a Rust constructor
- **THEN** the source pane can show and copy the lift, editing explains the unsupported command and Program remains available
- **AND** revision and undo depth are unchanged

#### Scenario: A drawing is added to a document with an open draft
- **WHEN** an operator applies the earlier draft by button or shortcut
- **THEN** the operation is refused and the drawing remains in the document

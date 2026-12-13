## ADDED Requirements

### Requirement: Linked files retain their resolution context
A rebuild SHALL resolve relative components from the owning document folder within its project boundary. Failed evaluation SHALL leave the active document and undo stack unchanged.

#### Scenario: Resize a plate in a linked assembly
- **WHEN** a saved plate with a linked motor is opened, resized and rebuilt on a worker
- **THEN** the motor stays at its recorded position and keeps the same geometry
- **AND** a missing component prevents committing a further resize

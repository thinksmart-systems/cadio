## ADDED Requirements

### Requirement: Undo starts with a recorded edit

Opening or recovering a saved document SHALL create no undo or redo actions from the evaluation of its records.

#### Scenario: Undo on a reopened assembly component
- **WHEN** a user opens or recovers a plate with a placed cut and requests undo before editing
- **THEN** the command is refused and the model and program remain intact
- **AND** the first placement change can be undone in one step
- **AND** saving after that undo retains the original program

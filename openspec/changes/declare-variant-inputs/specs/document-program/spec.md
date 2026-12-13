## ADDED Requirements

### Requirement: Declared variant inputs

A configuration SHALL override only declared parameters. Evaluating any row SHALL require a valid base parameter graph. The description belongs to that row and SHALL survive document and background replay.

#### Scenario: Invalid override
- **WHEN** an inactive row overrides an unknown parameter or a user deletes an input still overridden by a row
- **THEN** the operation identifies the configuration and refuses without changing history

#### Scenario: Masked cycle
- **WHEN** a base expression references itself while the selected row supplies a constant
- **THEN** the edit fails and undo still returns to the base plate

#### Scenario: Labelled plate
- **WHEN** a row with a quoted multiline description is resized, saved, reopened and rebuilt
- **THEN** the description, selection and evaluated volume agree

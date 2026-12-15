## ADDED Requirements

### Requirement: Git writes only replayable merges

The opt-in merge driver SHALL check the saved model and each named configuration through typed replay, replacing the current temporary file only after success.

#### Scenario: Independent edits on one line
- **WHEN** two branches edit different dimensions of a plate
- **THEN** the merged document opens as a single plate with both dimensions

#### Scenario: Conflicting edits
- **WHEN** two branches compete for the same dimension
- **THEN** the driver identifies the target and preserves the current side and all three index stages

#### Scenario: An inactive configuration breaks
- **WHEN** the merged inputs give one inactive configuration an invalid dimension
- **THEN** the driver returns a named conflict without overwriting the current side

#### Scenario: An active configuration changes the evaluated width
- **WHEN** one branch edits the default span and the other selects a configuration with a different span
- **THEN** the selected configuration and edited default both survive and all bound fields are recomputed
- **AND** two different edits to the same default still identify the conflicting parameter

#### Scenario: Every named row supplies its own width
- **WHEN** a selected family has a zero placeholder and every declared row overrides the width
- **THEN** the driver validates the base expressions and all declared rows without building an unselected placeholder model
- **AND** if the saved document has no selection the unconfigured geometry must also replay

#### Scenario: An assembly is outside Git's temporary directory
- **WHEN** a merged assembly refers to a part relative to the document path
- **THEN** the driver resolves the part beside that document
- **AND** a mismatch with the recorded part digest leaves Git's current file intact

## ADDED Requirements

### Requirement: Patch history restores document ownership

Undo and redo across an accepted patch SHALL restore the corresponding save path and link resolution scope.

#### Scenario: Two folders use the same local filename
- **WHEN** a patch is accepted, undone and redone between two assemblies linking different plates with the same filename
- **THEN** reload and default Save use the restored assembly folder at each step

#### Scenario: A regular edit precedes Save As
- **WHEN** a user undoes an ordinary edit after Save As
- **THEN** the chosen save destination stays active

## ADDED Requirements

### Requirement: Background refresh without a document edit

Rebuilding an unchanged document SHALL preserve its dirty state, revision, undo, redo and Rust source ownership. A changed program or changed linked geometry SHALL still be applied in a single undoable step.

#### Scenario: Rebuild after saving
- **WHEN** the current program is rebuilt, either implicitly or by supplying the saved text
- **THEN** the clean document stays clean, prior undo and redo entries remain usable and the authored Rust source is retained

#### Scenario: A linked file changes
- **WHEN** a linked motor changes width and the original assembly program is rebuilt
- **THEN** the assembly shows the changed width and undo restores the original motor geometry

## ADDED Requirements

### Requirement: Native window command equivalence

The native window SHALL run named controls, user clicks, keyboard commands and authenticated window requests against its active Session and existing registry.

#### Scenario: A client edits the visible document

- **WHEN** a client sends an allowed edit with the current revision to an idle listening window
- **THEN** the edit updates that window once and enters the same undo history and journal as the equivalent local command

#### Scenario: A stale request follows a local edit

- **WHEN** a client sends a mutation naming an obsolete revision
- **THEN** the existing refusal is returned without changing the document

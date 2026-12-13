## ADDED Requirements

### Requirement: Only recorded commands can appear in the program

A document SHALL refuse an action outside the registry's recorded history before any statement runs.

#### Scenario: A file operation is included in a proposal
- **WHEN** a proposal contains a document save action
- **THEN** review and standalone replay refuse by record and command without writing a file or changing the open document

#### Scenario: Reopen an assembly after committing a drag and refreshing a link
- **WHEN** a designer commits a degree of freedom drag or reloads a changed link and saves the document
- **THEN** the recorded operation replays on open
- **AND** an interactive drag preview cannot be replayed as a committed edit and refreshing an unchanged link preserves the program digest

## ADDED Requirements

### Requirement: Only recorded commands can appear in the program

A document SHALL refuse an action outside the registry's recorded history before any statement runs.

#### Scenario: A file operation is included in a proposal
- **WHEN** a proposal contains a document save action
- **THEN** review and standalone replay refuse by record and command without writing a file or changing the open document

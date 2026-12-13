## ADDED Requirements

### Requirement: A session retains the document ID

The original document ID SHALL travel through editing, evaluation, asynchronous rebuild and save.

#### Scenario: Review a named document
- **WHEN** a plan is produced against a saved mounting plate and the same file is opened
- **THEN** the open session has the same digest and the proposal applies without rewriting its identity

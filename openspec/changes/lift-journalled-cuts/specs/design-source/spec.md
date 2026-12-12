## ADDED Requirements

### Requirement: Placed cuts in Rust source

Lifting and evaluating a recorded `doc.cut` SHALL preserve the result identity, both placed operands and downstream supported face edits. Applying the source SHALL bind these edits to their cut supports for subsequent replay.

#### Scenario: Editing the bore of a placed cut

- **WHEN** a user changes the tool diameter in lifted Rust, applies the program, saves and reopens it
- **THEN** the hole retains its placement and wall offset through further parameter changes
- **AND** a cut using the same body for both operands refuses without changing the current model or undo depth

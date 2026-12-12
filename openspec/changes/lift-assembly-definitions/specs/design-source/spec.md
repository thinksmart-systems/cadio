## ADDED Requirements

### Requirement: Assembly definitions survive a source round trip

A lifted placement SHALL identify the same body in the emitted part. A placement of a part ending in an in-place edit SHALL use the edited body. An ambiguous local definition SHALL be reported as unlifted.

#### Scenario: Placed cut with a later edit

- **WHEN** a user lifts and reapplies a cut, an occurrence of the cut, a subsequent face edit and another body
- **THEN** the placed instance references the qualified cut and reflects the face edit after repeated applications

#### Scenario: Mirrored part with a reference plane

- **WHEN** a part creates a mirrored body and then defines a datum
- **THEN** placing the part SHALL use the mirrored result and leave its input body unchanged

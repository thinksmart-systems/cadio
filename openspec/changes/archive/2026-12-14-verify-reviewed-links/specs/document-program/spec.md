## ADDED Requirements

### Requirement: Patch replay verifies each referenced definition

A reviewed replacement SHALL verify the recorded source and digest at each level of its assembly. A mismatch SHALL refuse the replacement and identify the component.

#### Scenario: A part changed under an unchanged subassembly
- **WHEN** a plate changes on disk between review and acceptance
- **THEN** the original model and history remain intact and the refusal names the changed plate

#### Scenario: The reviewed version is restored
- **WHEN** the original plate is restored before reapplying
- **THEN** the reviewed assembly can be accepted with its original geometry

## ADDED Requirements

### Requirement: Unnamed STEP export covers evaluated standalone solids

With no explicit part ID, the public STEP command SHALL use all evaluated document members, independently of selection. A sole standalone part SHALL use a part root. Multiple standalone parts SHALL share an assembly root and retain their placements. An empty scope SHALL be refused.

#### Scenario: Export several independent solids

- **WHEN** a document contains multiple independent solids without occurrence records
- **THEN** STEP readback yields each member at its document placement exactly once

#### Scenario: Export one named part

- **WHEN** the caller names a standalone part in that document
- **THEN** the result is just that definition in local coordinates

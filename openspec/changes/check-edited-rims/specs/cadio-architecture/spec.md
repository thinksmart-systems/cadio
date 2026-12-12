## ADDED Requirements

### Requirement: Edited circular openings retain clearance

After a direct surface edit the kernel SHALL reject a surviving circular opening on an affected planar face if its disk leaves the face or reaches any other trim within tolerance.

#### Scenario: Losing material between boundaries
- **WHEN** a hole grows to a side, moves outside the plate, meets another hole or loses clearance because a side moves inward
- **THEN** the command explains the lost clearance and preserves the previous document

#### Scenario: Keeping a thin web
- **WHEN** the edited rim stays inside the face and clear of every other trim by more than tolerance
- **THEN** a supported edit still produces the expected solid

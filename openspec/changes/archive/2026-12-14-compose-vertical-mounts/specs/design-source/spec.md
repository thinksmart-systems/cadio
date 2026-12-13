## ADDED Requirements

### Requirement: Nested placement through vertical poses

Nested placements SHALL preserve the orientation and position of off-axis points when the composed tilt reaches either vertical limit.

#### Scenario: Compound quarter turn
- **WHEN** two tilted mounts compose to a positive or negative quarter turn, or close to it
- **THEN** the world placement matches applying both local transforms in order and converting back recovers the inner frame

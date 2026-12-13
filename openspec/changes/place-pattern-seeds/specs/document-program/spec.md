## ADDED Requirements

### Requirement: Circular patterns rotate the evaluated seed once

A circular pattern SHALL preserve its seed at the first position and rotate each subsequent copy about the requested axis. An instance used as the seed SHALL contribute its placement once through replay and STEP export.

#### Scenario: Rotate a placed part around an offset axis
- **WHEN** a 30-degree seed at X = 40 mm is patterned four times around a Z axis through X = 10 mm
- **THEN** the four centres remain on the 30 mm circle and rotate in quarter turns, for either a placed body or an occurrence, including after saving and reopening

### Requirement: Linear patterns keep the evaluated seed pose

A linear pattern SHALL add the starting offset and spacing in world coordinates to the seed position and preserve its orientation.

#### Scenario: Translate a rotated part
- **WHEN** a seed at X = 40 mm rotated 30 degrees is repeated along Y with an initial offset of (5, -2, 0) mm
- **THEN** the first copy is at (45, -2, 0) mm and each copy retains the 30 degree rotation, whether the seed is a placed body or an instance

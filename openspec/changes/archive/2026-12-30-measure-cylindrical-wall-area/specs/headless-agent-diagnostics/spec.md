## ADDED Requirements

### Requirement: Cylindrical wall area

For each bore and boss, `observe.facts` SHALL report the area of the
edge-connected trimmed faces in square millimetres. If a contributing face
cannot be measured, the area SHALL be unavailable.

#### Scenario: A bore split into several faces

- **WHEN** adjoining cylindrical faces form one full straight bore
- **THEN** the wall area equals the circumference times its height

#### Scenario: A notch interrupts a bore

- **WHEN** a notch removes part of a wall while its axial and angular bounds remain unchanged
- **THEN** the measured area excludes the notch
- **AND** a full-wall task with reduced or unknown area cannot pass on any readback

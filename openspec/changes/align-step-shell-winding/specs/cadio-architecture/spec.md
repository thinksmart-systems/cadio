## ADDED Requirements

### Requirement: STEP shell definitions have coherent winding

The STEP writer SHALL emit each closed shell with boundary walks consistent with its outward faces before an oriented cavity use reverses the shell. This SHALL hold for parts and occurrences.

#### Scenario: An enclosed box after placement

- **WHEN** a block with a centred box cavity is saved, reopened and placed
- **THEN** the underlying box loops bound positive signed volumes of 1000 and 8 cubic millimetres
- **AND** the placed solid contains 992 cubic millimetres of material

#### Scenario: A curved cavity in a rectangular block

- **WHEN** a block encloses a quarter torus
- **THEN** the outer shell has positive signed volume and the cavity retains the quarter turn

#### Scenario: An edge runs against its geometric curve

- **WHEN** a box uses reversed line geometry or a slot uses reversed semicircle geometry without changing the order of its edge vertices
- **THEN** the underlying shell retains its outward orientation
- **AND** the slot volume agrees with the design dimensions and the exported solid

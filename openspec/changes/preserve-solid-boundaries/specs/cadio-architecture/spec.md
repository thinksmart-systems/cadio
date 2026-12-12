## ADDED Requirements

### Requirement: A solid retains its material boundaries

A STEP solid with voids SHALL preserve the ownership and inward orientation of its cavity boundaries through rigid placement, replay and export. The part and assembly writers SHALL transfer each outer boundary with its own voids. An unowned inward shell SHALL fail before replacing an output file.

#### Scenario: A hollow block is placed in an assembly

- **WHEN** a block enclosing 1000 cubic millimetres with an 8 cubic millimetre internal void is saved, reopened and placed
- **THEN** the output transfers one valid solid with two shells and 992 cubic millimetres of material

#### Scenario: A complete spherical boundary uses vertex loops

- **WHEN** a complete spherical face is imported and exported
- **THEN** the writer retains a complete sphere without introducing a circular trim

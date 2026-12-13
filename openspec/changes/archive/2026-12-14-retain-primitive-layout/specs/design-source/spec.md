## ADDED Requirements

### Requirement: Primitive positions survive source conversion

A primitive authored at the part origin SHALL keep that origin on document replay. When the workbench lays out a new primitive beside another body, the record and generated Rust SHALL retain that reference.

#### Scenario: A centred tool cuts a plate

- **WHEN** a source declares stock and a cylindrical tool at the same origin and subtracts the tool
- **THEN** applying, saving and reopening retain the centred bore

#### Scenario: A spaced row of bodies

- **WHEN** the workbench arranges two boxes, a cylinder and a slot in a row
- **THEN** the generated Rust and its application reproduce all four positions
- **AND** resizing the first box in Rust preserves the spacing
- **AND** a missing neighbour is refused without committing the edit

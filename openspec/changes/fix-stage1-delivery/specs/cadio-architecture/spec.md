## ADDED Requirements

### Requirement: Transferable STEP single-part product

A successful single-part STEP export SHALL associate the product definition with a shape representation containing the exported solid geometry and its representation context. This association SHALL exist even when the part has no PMI.

#### Scenario: An independent reader transfers a plain or bored plate

- **WHEN** `doc.export_step` exports a 40 × 24 × 10 mm plate, or that plate after a through hole of radius 4 mm
- **THEN** an independent STEP reader using its ordinary root transfer finds one product root and transfers one valid solid with six or seven faces respectively
- **AND** the volume in cubic millimetres agrees with 9600 or 9600 − 160π respectively within the test tolerance

#### Scenario: An independent reader transfers a three-level assembly

- **WHEN** a STEP assembly places two modules, each containing a plate and a rotated pair of pins
- **THEN** an independent STEP reader transfers one root with six validly placed solids and all six centers of mass match their composed world positions

#### Scenario: Separate part definitions share a display name

- **WHEN** different sub-assemblies each define a part with the same display name
- **THEN** their exported product definitions have distinct stable identifiers and read back with the same display name
- **AND** repeated placements of one part share its definition identifier

#### Scenario: An independent reader transfers multi-taper revolved parts

- **WHEN** STEP exports a double taper or a grooved pulley formed by revolving a closed profile that includes widening and narrowing sections
- **THEN** an independent STEP reader transfers one root containing one valid solid with the expected face count and analytical volume

### Requirement: Quantity and rigid placement across linked assemblies

An occurrence in a linked assembly SHALL contribute its quantity once per level to the bill of materials. The reported placement SHALL transform local coordinates through each enclosing placement in order. Reopening or reloading a link SHALL preserve this relationship.

#### Scenario: A root places a sub-assembly containing three copies

- **WHEN** a child document places a part at x = 5 mm with quantity three and its parent places that sub-assembly at x = 100 mm with quantity two
- **THEN** the parent's bill reports six parts and the occurrence is at x = 105 mm

#### Scenario: A rotated parent carries its child's local frame

- **WHEN** a placed sub-assembly has a rotated parent and a child with a translation and rotation of its own
- **THEN** the child's origin and axes follow the parent rotation and translation, including after the parent is saved and reopened or a changed child is reloaded

#### Scenario: Only a nested source file changes

- **WHEN** a leaf's quantity or placement changes on disk and the intermediate assembly file stays byte-for-byte unchanged
- **THEN** reloading the root link and reopening the root document produce the same updated bill and world placement

#### Scenario: A local placement override survives source geometry refresh

- **WHEN** `doc.place` moves a linked occurrence and reloading its source changes the definition geometry
- **THEN** the existing occurrence takes the refreshed geometry without losing the authored local placement
- **AND** saving and reopening the assembly preserves that placement

#### Scenario: A linked STEP product has instances at different angles

- **WHEN** two occurrences reference the same STEP product and only one occurrence's tilt changes
- **THEN** reloading or reopening preserves one definition, its total quantity and both world placements
- **AND** a declared occurrence without its placement relationship is refused before the session changes

#### Scenario: Link identity preserves a distinct member namespace

- **WHEN** a caller supplies a link definition containing the slash reserved for member identities
- **THEN** the command refuses it before modifying the document
- **AND** independently named links continue to save, reopen, and reload with separate membership and quantities

### Requirement: Circular geometry for associative diameter dimensions

A model-associated diameter SHALL report the diameter of a circular model edge in model units, independently of view foreshortening. Creation and remeasurement SHALL refuse an edge whose geometry cannot establish a circle. A failed command SHALL leave the sheet unchanged.

#### Scenario: A straight edge cannot supply a diameter

- **WHEN** a diameter annotation targets a straight edge on a box, or asks for an edge implicitly on a body with no circular edge
- **THEN** the command refuses the annotation and the sheet contains no such dimension

#### Scenario: A projected bore retains its model diameter

- **WHEN** a diameter annotation targets a circular bore edge of radius 4 mm
- **THEN** the sheet reports a diameter of 8 mm, including in an oblique view

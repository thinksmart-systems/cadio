## ADDED Requirements

### Requirement: Selection context for named body inputs

The inspector SHALL identify the selected feature and current configuration when highlighting named inputs referenced by its source recipes. It SHALL keep unrelated parameters editable without indicating that they drive the selection.

#### Scenario: A face belongs to an instance of a cut shell

- **WHEN** the user selects a face of the instance
- **THEN** the inspector highlights the parameter bound to the original blank height
- **AND** it shows the active configuration and distinguishes the base expression from the evaluated value

#### Scenario: Selection moves to a different body

- **WHEN** the user selects an unrelated part or clears the selection
- **THEN** the highlight for the previous body disappears
- **AND** the selection change leaves the design and undo history intact

#### Scenario: A lid is positioned by a parameterized mate

- **WHEN** the user selects the child of the mate
- **THEN** the inspector includes the named parameters bound to its placement constraint
- **AND** selecting the parent or an unrelated body does not attribute that constraint to it

#### Scenario: A nested instance has a different placement from its stock

- **WHEN** the user selects the outer instance
- **THEN** its inputs include the stock dimensions and the placements used by the instance path
- **AND** the stock's independent placement stays unmarked

#### Scenario: A configuration replaces a derived dimension

- **WHEN** a configuration supplies a value for a dimension normally driven by an expression
- **THEN** that dimension remains highlighted and inputs used only by its replaced expression lose their highlights

#### Scenario: An offset moves several parts through a chain of mates

- **WHEN** the user selects the last child
- **THEN** its inputs include the placement of the root and the active offsets along the chain
- **AND** dimensions used only for the parent shape and offsets superseded by later edits stay unmarked

#### Scenario: A command creates new parts

- **WHEN** the user selects a generated member
- **THEN** its inputs reflect the generating operation and any later placement override
- **AND** selecting the original part does not highlight parameters used only for the generated members

#### Scenario: A solid reuses another feature's profile

- **WHEN** the user selects a loft, a sweep or an extrusion using a referenced section
- **THEN** the inspector includes the outline inputs and excludes the original solid's thickness and independent placement

#### Scenario: An array starts from a constrained part

- **WHEN** the user selects a generated member whose seed inherits a pose from a mate
- **THEN** the inspector traces that pose through the same mate chain as the seed

#### Scenario: A construction plane locates a geometric stop

- **WHEN** the selected extrusion ends against another part
- **THEN** its inputs include the local shape of the stop and any referenced construction datum by name or ID
- **AND** moving the stop in the assembly leaves that independent placement unmarked

#### Scenario: A downstream part uses an edited section

- **WHEN** the section is constrained or its dimensions and sketch plane are edited
- **THEN** the inspector traces the effective outline and datum inputs, excluding values replaced by subsequent writes

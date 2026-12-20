## ADDED Requirements

### Requirement: Selection context for named body inputs

The inspector SHALL identify the selected feature and active configuration, highlight named inputs consumed by its source recipes, and keep other parameters editable. Selection SHALL leave the design and undo history unchanged.

#### Scenario: Select a configured instance of a cut shell
- **WHEN** a user selects a face of a nested instance
- **THEN** the inspector highlights the stock height and placements used by that instance path, excluding independent stock placement
- **AND** it distinguishes the base expression from the active value and stops tracing expressions replaced by a configuration
- **AND** selecting another body or clearing selection removes the previous highlights

#### Scenario: Mates constrain some components of a pose
- **WHEN** a selected child inherits motion through one or more mates
- **THEN** its inputs include the root placement, active offsets and child placement components consumed by the solution
- **AND** orientation-only paths exclude translation inputs, and selecting a parent excludes mates used only by its children

#### Scenario: A command generates several parts
- **WHEN** a user selects a generated member
- **THEN** its inputs follow the generating operation, any constrained seed and subsequent placement overrides
- **AND** selecting the original part excludes parameters used only by generated members

#### Scenario: A loft, sweep or extrusion reuses an edited section
- **WHEN** the selected body consumes another feature's outline
- **THEN** it includes effective dimensions, segment arcs, constraints and inherited datum inputs
- **AND** it excludes replaced fields, explicitly overridden frames, independent placement and depth of the source solid

#### Scenario: A construction plane locates a geometric stop
- **WHEN** the selected extrusion ends against another part
- **THEN** its inputs include the local stop geometry and construction datums referenced by name or ID
- **AND** moving the stop independently in the assembly leaves its placement unmarked

#### Scenario: A section reads projected vertices before the profile changes
- **WHEN** a loft consumes a projected profile and a later edit clears those projections
- **THEN** the selected loft retains the projected source inputs as of the loft command
- **AND** a later section retains the inputs of coordinates kept by a link-only edit but excludes those replaced by new points

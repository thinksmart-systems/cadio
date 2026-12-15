## ADDED Requirements

### Requirement: Machining and inspector edits share recipe identities

Execution and merge SHALL identify effective writes to the same recipe dimension across machining and inspector commands. A merge SHALL refuse an unproven target or an edit hidden by a later write.

#### Scenario: A later assignment hides an implicit edit
- **WHEN** one branch edits a hole or rod radius on the last plate and another overrides that radius through the inspector
- **THEN** both merge orders report a conflict on the plate radius even if the machining step omitted its target

#### Scenario: The edits affect distinct dimensions
- **WHEN** one branch changes the radius and the other changes plate width
- **THEN** both dimensions survive replay on the intended plate

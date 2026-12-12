## ADDED Requirements

### Requirement: Direct edits on rectangular plates survive dimension changes

The document SHALL retain the displacement of each edited side or cap in its sketch frame and regenerate vertical rounds from the displaced rectangle.

#### Scenario: A plate is resized after pushing a side
- **WHEN** a rounded plate is pushed, resized, saved and reopened and its radius changes
- **THEN** the changed dimensions, displacements and tangent corners all determine the exported solid

#### Scenario: Adjacent rounds no longer fit
- **WHEN** an upstream width change would make rounded corners overlap after a push
- **THEN** the document and undo history remain unchanged

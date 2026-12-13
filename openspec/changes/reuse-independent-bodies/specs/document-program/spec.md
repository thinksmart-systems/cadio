## ADDED Requirements

### Requirement: Reuse independent local geometry

A parameter rebuild SHALL reuse live, cached primitive geometry when its complete construction inputs match. A recipe referencing external geometry SHALL be evaluated against the current document.

#### Scenario: Resize the motor bore
- **WHEN** the bore diameter changes twice after reopening the assembly
- **THEN** the plate and unrelated slot retain their local bodies
- **AND** the tool and cut reflect each diameter
- **AND** a refused diameter leaves the previous edit undoable

#### Scenario: Move a construction plane
- **WHEN** a named datum changes offset while the plate recipe is unchanged
- **THEN** the exported plate follows the updated plane

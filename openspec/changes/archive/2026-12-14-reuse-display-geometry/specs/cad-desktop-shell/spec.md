## ADDED Requirements

### Requirement: Incremental display during editing
The desktop SHALL reuse unchanged placed geometry from an available unexploded scene during task previews and SHALL rebuild geometry when a body or its placement changes.

#### Scenario: Resize a plate in multiple positions
- **WHEN** a plate is edited in an assembly containing another occurrence and unrelated fasteners
- **THEN** both plate positions reflect the edit while the fasteners retain their geometry
- **AND** one undo after commit restores the initial scene

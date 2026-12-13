## ADDED Requirements

### Requirement: Editing the base of a configured document

A Rust source edit SHALL retain the document's configuration table, descriptions and selection. The preview and committed geometry SHALL evaluate the selected variant against the edited base.

#### Scenario: A selected variant overrides an edited dimension
- **WHEN** the base width changes from 60 to 62 mm with a 70 mm variant active
- **THEN** the preview and applied width remain 70 mm, the base becomes 62 mm and only Apply creates an undo entry

#### Scenario: An edit removes a referenced input
- **WHEN** a source change removes the input used by a variant
- **THEN** the command identifies the affected row and leaves the document and undo stack unchanged

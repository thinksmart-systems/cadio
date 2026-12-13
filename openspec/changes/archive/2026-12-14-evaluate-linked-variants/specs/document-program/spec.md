## ADDED Requirements

### Requirement: Linked variant selection

A component link SHALL evaluate the requested row without modifying the source document. An unqualified link SHALL follow the saved selection. The bill SHALL identify an explicitly selected source configuration and measure that row.

#### Scenario: Two widths from the same file
- **WHEN** the same plate is placed using its saved configuration and a named wide configuration
- **THEN** reopening, reloading, the bill and STEP output agree on both sizes and positions

#### Scenario: Removal of the second configuration
- **WHEN** the first plate changes and the second row no longer exists
- **THEN** a refused reload leaves the whole assembly, revision and undo history unchanged

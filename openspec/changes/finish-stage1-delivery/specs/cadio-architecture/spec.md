## ADDED Requirements

### Requirement: STEP shape dependencies govern decoding

STEP import SHALL refuse an unsupported entity needed by a transferred shape or placement. Unsupported ancillary records SHALL be reported without blocking transfer of a supported shape.

#### Scenario: An optional annotation accompanies a solid

- **WHEN** a supported STEP solid carries a presentation record outside its geometry and placement dependencies
- **THEN** the solid imports with its units and topology intact, and the report identifies the omitted record

#### Scenario: An edge depends on an unsupported curve

- **WHEN** an edge of a transferred solid references an unsupported curve
- **THEN** import refuses the curve by type before changing the document

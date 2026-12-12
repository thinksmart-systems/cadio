## ADDED Requirements

### Requirement: Parallel plane replacements remain anchored

A rectangular plate or a cut with a unique stock plane SHALL retain the replacement plane in the edited body frame through dimension changes and document replay.

#### Scenario: An offset follows the replacement
- **WHEN** a cap is replaced by a parallel plane and offset again before resizing
- **THEN** the resulting height is measured from the replacement plane
- **AND** a rebuild that moves the opposite cap past it is refused without changing the document

#### Scenario: A prior edit changed the stock shape
- **WHEN** a tilted cap is followed by a parallel side replacement
- **THEN** the new side intersects the tilted cap on the current body
- **AND** a stock resize that cannot reproduce the tilt leaves the document unchanged

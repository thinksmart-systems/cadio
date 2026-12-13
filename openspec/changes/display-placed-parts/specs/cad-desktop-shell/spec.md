## ADDED Requirements

### Requirement: Display assembled geometry at its composed placement

The viewport SHALL hide the definition on first placement and render each occurrence at the composed transform of its part. The tree SHALL retain access to hidden definitions. Explicitly showing a definition SHALL remain effective on additional placements.

#### Scenario: Place a part
- **WHEN** a user places a definition directly or through a pattern
- **THEN** the source leaves the view in the same undo step and the bill counts its placements

#### Scenario: Nest a placed part
- **WHEN** a rotated placement references a translated instance
- **THEN** the window draws the underlying part in the outer frame after replay and the bill multiplies quantities

#### Scenario: Change the source
- **WHEN** an occurrence is redirected to another part
- **THEN** a refused cycle leaves visibility intact and undo restores the previous geometry and visibility

#### Scenario: Measure or project a nested part
- **WHEN** a sheet or sketch refers to the visible outer occurrence of a placed part
- **THEN** the drawing and projection use the leaf geometry in the composed frame, retaining the outer occurrence as their target
- **AND** a leaf dimension change and undo update the measured and projected geometry

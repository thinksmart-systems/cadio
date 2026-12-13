## ADDED Requirements

### Requirement: Local depth occlusion in studio views

Native and captured studio views SHALL shade nearby recesses using screen-space depth in both projections, while retaining background coverage and the separate picking pass.

#### Scenario: Inspect a step on a plate

- **WHEN** an opaque shaded plate has a raised step with studio shadows enabled
- **THEN** the lower surface near the step darkens relative to a coplanar surface
- **AND** a distant part in front of the plate does not cast a contact halo

#### Scenario: Inspect a section or a ghost

- **WHEN** the operator switches to a section, ghost or lines-only view
- **THEN** the studio occlusion effect is disabled

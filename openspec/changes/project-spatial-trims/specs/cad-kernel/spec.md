## ADDED Requirements

### Requirement: A fitted spatial rim bounds a regular spline patch

A bounded spline face without a complete parameter curve SHALL be measured over the projected spatial trim when the fit is within tolerance. A failed projection SHALL NOT establish coverage of the entire supporting patch.

#### Scenario: A short knot interval carries the top of a box

- **WHEN** an 8 by 4 by 2 mm box uses only part of a larger regular surface for the top and its trim lies within the declared fit
- **THEN** the measured area is 112 mm² and the volume agrees with 64 mm³ within the stated fit

#### Scenario: An unrelated support misses the trim

- **WHEN** the boundary of a regular spline face cannot be projected within its declared tolerance
- **THEN** the solid has no reported area or volume

#### Scenario: Two edges share a longer spline

- **WHEN** two adjacent STEP edges use different intervals of one spline and their common vertex lies at an interior knot
- **THEN** each edge follows its own oriented interval after import and re-export, and the measured solid retains its volume

#### Scenario: Adjacent fitted curves leave a small gap

- **WHEN** adjacent spatial curves end within the declared fit of a shared vertex
- **THEN** the projected boundary closes at that vertex independently of the stored curve direction
- **AND** an endpoint outside the declared fit prevents measurement

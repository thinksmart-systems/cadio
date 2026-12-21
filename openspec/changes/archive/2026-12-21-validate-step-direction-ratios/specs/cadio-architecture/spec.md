## ADDED Requirements

### Requirement: STEP directions encode orientation only

The STEP reader SHALL interpret finite nonzero DIRECTION ratios as a unit orientation, independent of positive ratio scale and document length unit. It SHALL preserve the sign and the separate VECTOR magnitude. It SHALL reject zero and non-finite directions before reporting geometry.

#### Scenario: Positive rescaling in an assembly

- **WHEN** a plane axis on a 20 by 10 by 10 mm plate and a rotated occurrence reference direction are positively rescaled
- **THEN** each occurrence keeps its placement, volume of 2000 mm³ and area of 1000 mm² through export in inches and import in millimetres

#### Scenario: A line has a signed oblique direction

- **WHEN** a generator uses a VECTOR of magnitude 3 with direction ratios (-3, 0, 4)
- **THEN** the line runs 3 length units along (-0.6, 0, 0.8)

#### Scenario: Invalid axis

- **WHEN** a DIRECTION has only zero components or contains a non-finite component
- **THEN** import reports a malformed direction

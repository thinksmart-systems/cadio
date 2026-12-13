## ADDED Requirements

### Requirement: STEP measurements respect material boundaries

A toroidal face bounded by two circular rims SHALL retain the band selected by the oriented bounds. Cylinder measurements SHALL integrate the stated edges independently. A spherical patch bounded by circular arcs SHALL account for the sweep of each arc. Physical volume SHALL be unavailable if an explicitly identified solid has an invalid signed volume, even if the sum over all solids is positive.

#### Scenario: A curved part has two circular boundaries

- **WHEN** a fillet or a quarter bend is exported and read again
- **THEN** the volume includes only the band swept by the fillet or the tube

#### Scenario: A wall has more than one boundary

- **WHEN** two disjoint rims delimit a cylinder
- **THEN** the wall integral has no added edge between rims

#### Scenario: A product contains an inward boundary

- **WHEN** an inward shell belongs to a solid as a void
- **THEN** its volume is subtracted from that solid
- **AND** if the same shell instead represents a separate solid its negative volume invalidates the product measurement

#### Scenario: A spherical face meets a small circle

- **WHEN** two meridians and an arc of latitude bound a quarter of a spherical cap
- **THEN** area and volume use the latitude arc and stay consistent under rigid placement

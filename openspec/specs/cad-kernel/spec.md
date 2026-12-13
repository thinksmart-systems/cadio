# cad-kernel Specification

## Purpose

Define how bounded surfaces and their oriented trims determine the material in a solid and the mass properties reported for it.

## Requirements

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

### Requirement: A face states the parameter domain it was built over

A face SHALL be able to state the bounded parameter box of the piece of its
surface it was built from, in that surface's own parameters, and a face that
cannot state one SHALL be refused by any operation that needs a boundary.

#### Scenario: A plane face states its extent

- **WHEN** a plane face is built by an extrusion over a square outline
- **THEN** the face carries a domain whose corners are that square's parameters
- **AND** an operation that needs a bounded patch reads the box from the face, not
  from the surface

#### Scenario: A surface with no boundary is not a face

- **WHEN** a face's surface is unbounded and the face states no domain
- **THEN** an operation that needs a bounded patch refuses, naming the face

### Requirement: A face on a closed patch states the seam it closes along

A face whose patch closes in one parameter direction SHALL state the seam loop the
shell walks, so that a sphere written as two patches is one closed shell.

#### Scenario: A sphere of two hemisphere patches closes

- **WHEN** two rational hemisphere patches share a seam loop and are walked one
  way by each
- **THEN** the body is closed, its mesh closes, and it weighs `4/3 π R³` within one
  per cent

### Requirement: A patch face is trimmed by a sampled loop

A face may be bounded by a sampled curve, which is a loop of line edges, and SHALL
mesh the part of its parameter domain that loop encloses.

#### Scenario: Two spheres meet in one lens

- **WHEN** two unit spheres of two hemisphere patches each have centres one apart
  and are intersected
- **THEN** the result is one closed body whose volume is `π (4R + d)(2R − d)² / 12`
  within one per cent, from its faces and from its mesh
- **AND** every point of the marched curve is within `1e-9` of both patches

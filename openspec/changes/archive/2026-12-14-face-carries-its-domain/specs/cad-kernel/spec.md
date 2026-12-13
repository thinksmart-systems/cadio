# Cad kernel

## Purpose

Define what a face may say about the piece of surface it is, so that two surfaces
can be intersected and a free-form boolean can be assembled.

## ADDED Requirements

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

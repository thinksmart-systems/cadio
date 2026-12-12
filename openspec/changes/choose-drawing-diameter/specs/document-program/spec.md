## ADDED Requirements

### Requirement: Inferred drawing diameters identify one round feature

An implicit diameter SHALL use one unambiguous full circular edge or the rims of one cylindrical wall. Partial arcs and competing walls SHALL NOT win by storage order.

#### Scenario: An installation hole on a rounded plate
- **WHEN** a single hole is dimensioned without an explicit edge, reopened and resized
- **THEN** the exported diameter follows the hole independently of the corner radius

#### Scenario: Two equal holes
- **WHEN** two cylinders offer candidate diameters
- **THEN** the command asks for an explicit edge without mutating the drawing or consuming undo

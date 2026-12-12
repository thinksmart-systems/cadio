## ADDED Requirements

### Requirement: Both sides of a complete perpendicular bore section share its analytic circle

The kernel SHALL use the cutter radius for a complete circular intersection of a cylinder with a perpendicular plane, retaining restricted arc extents when the branch is partial.

#### Scenario: An asymmetric rounded plate is cut and raised
- **WHEN** a perpendicular cylindrical cutter pierces the rounded stock and the top cap is subsequently offset
- **THEN** the solid before and after the edit has the volume of the perforated section times the respective height
- **AND** an independent STEP reader observes the same volume and centroid for each solid

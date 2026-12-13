## ADDED Requirements

### Requirement: Rigid placement preserves the volume of a trimmed solid

The kernel SHALL keep a numerical trim's integration error independent of world translation. Signed contributions SHALL retain shell order and cavity orientation.

#### Scenario: Position a clipped free-form part
- **WHEN** a rational ball cut by a box leaves a spherical cap and that cap is placed by a rigid transform
- **THEN** the placed and original volumes agree within numerical precision and the cap still satisfies its analytic volume test

#### Scenario: Fillet or chamfer a tilted cylinder rim
- **WHEN** a blend joins two complete rims on a closed spline surface
- **THEN** its mesh closes against both neighbours, material is removed and rigid placement preserves volume

## ADDED Requirements

### Requirement: Design sources can declare and deterministically evaluate 3D-printing DFM rules

`cadio-design` SHALL provide `Rule::max_overhang(limit, build_axis)` and `Rule::print_clearance(process)` (`Fdm`, `Sla`, `Sls`) evaluated deterministically by `cadio-kernel`. Overhang evaluation SHALL ignore faces resting on the build plate (where projection onto the unit `build_axis` equals the body's minimum projection `min_proj` within tolerance), measure maximum overhang angles against the build axis, and report both the measured worst-case angle and the offending persistent `FaceId`s.

#### Scenario: Steep unsupported overhang fails the max_overhang rule with offending face IDs

- **WHEN** a part containing a horizontal roof ledge above the build plate is checked against `Rule::max_overhang(45.0.deg(), Axis::Z)`
- **THEN** evaluation fails deterministically, reports a measured overhang of `90.0°`, and lists the persistent `FaceId` of the unsupported underside face

#### Scenario: Chamfered 45-degree underside passes max_overhang

- **WHEN** a part whose steepest downward-facing non-base face is inclined at `45.0°` from vertical is checked against `Rule::max_overhang(45.0.deg(), Axis::Z)`
- **THEN** evaluation passes deterministically with measured worst-case overhang `<= 45.0°`

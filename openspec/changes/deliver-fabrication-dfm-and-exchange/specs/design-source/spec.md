## ADDED Requirements

### Requirement: Design sources can declare and deterministically evaluate 3D-printing DFM rules

`cadio-design` SHALL provide `Rule::max_overhang(limit, build_axis)` and `Rule::print_clearance(process)` (`Fdm`, `Sla`, `Sls`) evaluated deterministically by `cadio-kernel`. Overhang evaluation SHALL ignore faces resting on the build plate (where projection onto the unit `build_axis` equals the body's minimum projection `min_proj` within tolerance), measure maximum overhang angles against the build axis, and report both the measured worst-case angle and the offending persistent `FaceId`s.

#### Scenario: Steep unsupported overhang fails the max_overhang rule with offending face IDs

- **WHEN** a part containing a horizontal roof ledge above the build plate is checked against `Rule::max_overhang(45.0.deg(), Axis::Z)`
- **THEN** evaluation fails deterministically, reports a measured overhang of `90.0°`, and lists the persistent `FaceId` of the unsupported underside face

#### Scenario: Chamfered 45-degree underside passes max_overhang

- **WHEN** a part whose steepest downward-facing non-base face is inclined at `45.0°` from vertical is checked against `Rule::max_overhang(45.0.deg(), Axis::Z)`
- **THEN** evaluation passes deterministically with measured worst-case overhang `<= 45.0°`

### Requirement: Design sources can declare and deterministically evaluate CNC machinability DFM rules

`cadio-design` SHALL provide `Rule::min_internal_fillet(min_radius, tool_axis)`, `Rule::no_undercuts(tool_axes)`, and `Rule::max_pocket_aspect_ratio(max_ratio, tool_axis)` evaluated deterministically by `cadio-kernel` and gateable via `cadio eval --strict-dfm`. Violations SHALL report the exact measured value and offending persistent `FaceId` or `EdgeId`s.

#### Scenario: Sharp internal pocket corner fails min_internal_fillet while filleted corner passes

- **WHEN** a rectangular pocket cut along `Axis::Z` with unfilleted 90° vertical internal corners is checked against `Rule::min_internal_fillet(2.0.mm(), Axis::Z)`
- **THEN** evaluation fails deterministically reporting `measured_radius == 0.0` and listing the four offending internal vertical `EdgeId`s
- **AND** adding `2.5.mm()` vertical fillets to those corners causes the same rule to pass

#### Scenario: Internal T-slot ledge fails single-axis no_undercuts check

- **WHEN** a block containing an internal T-slot undercut is checked against `Rule::no_undercuts([Axis::Z])`
- **THEN** evaluation fails deterministically and lists the occluded underside `FaceId`s of the T-slot

#### Scenario: Deep narrow slot fails max_pocket_aspect_ratio

- **WHEN** a pocket of depth `30.0.mm()` and internal corner radius `1.5.mm()` (tool diameter `3.0.mm()`, aspect ratio `10:1`) is checked against `Rule::max_pocket_aspect_ratio(4.0, Axis::Z)`
- **THEN** evaluation fails deterministically reporting the measured aspect ratio and offending pocket `FaceId`s

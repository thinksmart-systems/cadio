## MODIFIED Requirements

### Requirement: STEP reader closes TRIMMED_CURVE, COMPOSITE_CURVE, SURFACE_CURVE, and CONVERSION_BASED_UNIT scaling

`cadio-exchange::step` (`basis_curves.rs`, `hyperbola.rs`, `units.rs`) SHALL decode `TRIMMED_CURVE` (parameter and point trims across edges, pcurves, and surface generators), `COMPOSITE_CURVE`, `SURFACE_CURVE` (with paired `PCURVE`s), `HYPERBOLA` conics (as exact rational degree-2 NURBS arcs with bounded sub-arc conditioning across 3D edges, trims, surface generators, and 2D pcurves), and `CONVERSION_BASED_UNIT` length/angle scaling across parts and assemblies. Disconnected composite curves, malformed conic parameters, off-curve or unbounded trims, and invalid conversion factors SHALL refuse with `StepError::Unsupported`, while out-of-closure STEP entities such as `CLOTHOID` SHALL refuse by name with `StepError::Unknown`.

#### Scenario: Trimmed, composite, and surface basis curves import accurately with exact bounds

- **WHEN** `read_step_with_report` imports AP214/AP242 STEP payloads using `TRIMMED_CURVE` (including as a `SURFACE_OF_REVOLUTION` or `SURFACE_OF_LINEAR_EXTRUSION` generator), `COMPOSITE_CURVE` multi-segment chains with mixed `.T.`/`.F.` `same_sense`, and `SURFACE_CURVE` entities carrying paired `PCURVE`s
- **THEN** each body imports cleanly without `StepError::Unsupported`, passes `validate()`, matches exact analytical volume/extents within `1e-4` relative error, and retains synchronized `PCurve`s

#### Scenario: Imperial and mixed CONVERSION_BASED_UNIT files scale consistently across geometry and assembly transforms

- **WHEN** `read_step_with_report` or `read_assembly_with_report` imports STEP files declared in `INCH`, `FOOT`, `CENTIMETRE`, or `METRE` via `CONVERSION_BASED_UNIT` / `SI_UNIT` including NURBS control points, circle/torus radii, vector lengths, and `ITEM_DEFINED_TRANSFORMATION` translations
- **THEN** all resulting millimetre coordinates, extents, volumes, and assembly placements agree with exact unit-converted ground truth within `1e-6` relative error

#### Scenario: Bounded HYPERBOLA conic curves import exactly and round-trip through STEP

- **WHEN** `read_step_with_report_as` or `read_assembly_with_report_as` imports STEP parts or assemblies containing 3D `HYPERBOLA` edges (direct `EDGE_CURVE`, `SURFACE_CURVE`, or `TRIMMED_CURVE`) or 2D `PCURVE` `HYPERBOLA`s (including `W05`, `H15`, and `H21`)
- **THEN** each hyperbolic arc converts into an exact rational degree-2 NURBS curve with zero approximation error, passes `validate()` and watertight tessellation, matches OCCT 7.9.3 ground-truth volume within tolerance, projects cleanly through 4-view HLR, and re-exports cleanly for independent OCCT 7.9.3 STEP readback

#### Scenario: Disconnected composite curves or unknown conversion factors refuse explicitly

- **WHEN** a STEP file contains a `COMPOSITE_CURVE` with a gap exceeding tolerance between consecutive segments, a zero/non-finite `CONVERSION_BASED_UNIT` factor, a `HYPERBOLA` with non-positive/non-finite semi-axes or off-curve/unbounded trims, or an out-of-closure entity such as `CLOTHOID`
- **THEN** the STEP reader returns `StepError::Unsupported` (for malformed/degenerate parameters, invalid hyperbolas, or disconnected curves) or `StepError::Unknown` (naming the out-of-closure entity such as `CLOTHOID`) with zero panics

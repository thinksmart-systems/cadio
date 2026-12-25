## ADDED Requirements

### Requirement: Chained cellular Booleans preserve periodic curved domains and closure

A cellular Boolean acting on a periodic curved face SHALL preserve its bounded parameter domain, synchronized 2D parameter curves, and closed manifold topology across sequential operations, even when earlier Booleans introduced non-circular spline rims or internal hole loops. Operations that cannot establish valid closure or cavity containment SHALL refuse with a typed `KernelError` rather than returning an open or detached shell.

#### Scenario: Double-ended curved-tube saddle coping preserves closure and volume

- **WHEN** a solid round bar or hollow round tube (`OD = 20 mm`, wall `2 mm`) is sequentially coped at both ends against two parallel or orthogonal `OD = 30 mm` mating cylinders
- **THEN** the surviving cylindrical faces retain analytic cylindrical surface fidelity, bounded parameter domains, and synchronized 2D parameter curves after the first and second cuts
- **AND** the resulting solid passes `validate()`, produces a watertight closed mesh, matches closed-form analytic volume, and has zero volumetric interference with both mating posts

#### Scenario: Hollow tube receives sequential perpendicular cross-holes

- **WHEN** a hollow cylindrical tube (`outer R = 20 mm`, `bore R = 16 mm`, `H = 120 mm`) is cut sequentially by one and then two perpendicular `R = 6 mm` cylinders at `z = +20 mm` and `z = -20 mm`
- **THEN** both outer and inner periodic cylindrical walls remain closed manifold surfaces with synchronized parameter curves and zero open edges
- **AND** the solid passes `validate()`, meshes watertightly, and matches exact closed-form analytic volume

#### Scenario: Solid cylinder receives sequential perpendicular cross-holes

- **WHEN** a solid cylinder (`R = 20 mm`, `H = 120 mm`) is cut sequentially by two perpendicular `R = 6 mm` cylinders at `z = +20 mm` and `z = -20 mm`
- **THEN** the second cut preserves the internal hole loops created by the first cut without emitting detached negative shells or cavity-containment ambiguity
- **AND** the resulting solid passes `validate()`, meshes watertightly, and matches exact closed-form analytic volume

#### Scenario: Degenerate or non-manifold periodic input refuses explicitly

- **WHEN** a chained Boolean on a periodic curved body receives a non-positive tolerance, an unclosed input shell, or a cut whose boundary fails topological closure
- **THEN** the kernel refuses the operation with a typed `KernelError` naming the defect rather than emitting an open edge or partial solid

### Requirement: Cellular Booleans preserve blend seam pcurves and revolved solid topology

A cellular Boolean intersecting a `CurveDef::CylinderSeam` blend boundary or an eccentric conical or revolved solid SHALL retain synchronized 3D and 2D parameter curves, closed manifold edge incidence, and a valid per-shell Euler characteristic. Inputs that cross unrepresentable singularities or unsupported intersections SHALL refuse with a typed `KernelError` without emitting an open shell.

#### Scenario: Removal and union across four-edge fillet blend boundaries stay closed

- **WHEN** a `40 × 40 × 20 mm` box with `fillet_four(radius = 5 mm)` is combined with a vertical cylinder (`R = 8 mm`, `H = 40 mm`) centered at `(18, 0, 0)` crossing the filleted blend boundary in either removal or union
- **THEN** every `CylinderSeam` edge retains a synchronized 2D parameter curve and splits cleanly at imprinted intersection vertices with every edge shared by two opposite coedges
- **AND** the resulting solid passes `validate()`, meshes watertightly, matches exact volume, and remains eligible for STEP round-trip export

#### Scenario: Eccentric cylinder cut on a hollow revolved frustum preserves Euler characteristic

- **WHEN** a hollow revolved frustum (`inner = 5 mm`, `outer = 20 mm`, `top = 15 mm`, `height = 40 mm`) is cut by an off-axis vertical cylinder (`R = 8 mm`, `H = 60 mm`) in clear breakthrough or mid-cone breakout placement (such as `x = 13 mm` or `x = 11 mm`)
- **THEN** the conical outer wall, cylindrical inner bore, and annular end caps assemble into a closed manifold solid whose per-shell Euler characteristic satisfies its genus
- **AND** the solid passes `validate()`, meshes watertightly, matches analytic volume, and remains eligible for STEP round-trip export

#### Scenario: Boundary point-tangency pinch on a revolved frustum is handled cleanly

- **WHEN** an off-axis vertical cylinder (`R = 8 mm`, `H = 60 mm` at `x = 12 mm`, `y = 0 mm`, `z = -10 mm`) kisses the bottom outer rim of a hollow revolved frustum (`inner = 5 mm`, `outer = 20 mm`, `top = 15 mm`, `height = 40 mm`) at the single boundary point `(20, 0, 0)` while breaking out above it
- **THEN** the kernel either assembles a validated closed manifold solid with valid per-shell Euler characteristic and exact volume (if topologically manifold) or refuses cleanly with a typed `KernelError::Unsupported` naming the non-manifold point-tangency pinch
- **AND** it never emits an unexplained raw Euler characteristic validation error from a seam-splitting defect

#### Scenario: Solid frustum and revolved bore handle eccentric cuts cleanly

- **WHEN** a solid revolved conical frustum or a revolved bore is cut by an eccentric vertical cylinder
- **THEN** the resulting solid passes `validate()` with closed manifold edge incidence, valid per-shell Euler characteristic, watertight mesh closure, and accurate analytic volume

#### Scenario: Unrepresentable singularity or unsupported curve intersection refuses explicitly

- **WHEN** a Boolean against a revolved or blended solid encounters a surface-surface intersection outside the kernel closure or a singular pole without a bounded domain
- **THEN** the kernel refuses with a typed `KernelError` naming the unsupported condition rather than emitting an invalid Euler or open-edge solid

### Requirement: Cellular Booleans handle periodic seam tangency consistently

A cellular Boolean SHALL NOT weld coedges from one operand onto an already-closed edge owned exclusively by the opposite operand, including a single face's periodic seam. Externally tangent unions SHALL succeed consistently as closed validated shells with summed volume regardless of periodic seam placement, while cuts that leave a zero-thickness tangent web SHALL refuse with `KernelError::Unsupported`.

#### Scenario: Seam-aligned externally tangent cylinders unite cleanly with summed volume

- **WHEN** two externally tangent cylinders (`R = 10 mm`, `H = 40 mm`) centered at `x = 0 mm` and `x = 20 mm` whose periodic seams coincide with the tangency line are united
- **THEN** assembly keeps the opposite operand's closed periodic seam independent rather than welding four coedges onto it
- **AND** the union succeeds as validated closed shells whose volume equals `2 × π × 10² × 40 mm³`, matching off-seam externally tangent unions

#### Scenario: Tangent cut leaving a zero-thickness interior web refuses explicitly

- **WHEN** a cut leaves retained material walls from stock and tool touching along an interior tangency line as a zero-thickness web
- **THEN** the kernel refuses the operation with `KernelError::Unsupported` naming the tangent contact

#### Scenario: Transverse and coincident-face unions remain supported

- **WHEN** two overlapping cylinders meet transversely or two boxes share a coincident planar face in union
- **THEN** the kernel produces a closed validated manifold solid with exact analytic volume

### Requirement: Plate cutting supports blind cylindrical pockets uniformly

`boolean::cut` and `boolean::cut_journalled` SHALL support blind cylindrical pockets on unmodified rectangular plates consistently with previously drilled plates and `fuse::general_fuse` removal, producing closed validated solids with exact analytic volumes. Documented plate-drilling admission refusals (non-cylinder tool, outside tool, side-wall tangency or exit, cap-coincident end, and unsupported surface pairs) SHALL remain unchanged.

#### Scenario: Blind cylindrical pockets succeed on pristine and modified plates

- **WHEN** a partially penetrating cylindrical tool (perpendicular or valid oblique placement, including overlapping blind pockets) cuts an unmodified six-face rectangular plate via `cut` or `cut_journalled`
- **THEN** the operation produces a closed validated manifold solid with exact analytic volume matching cellular removal
- **AND** it behaves consistently with blind pockets cut into plates that already carry a bore

#### Scenario: Documented plate-drilling admission refusals remain intact

- **WHEN** `cut` is invoked on a pristine rectangular plate with a non-cylinder box tool, an outside tool that removes nothing, a tool tangent to a side wall, or a conical tool outside the intersection closure
- **THEN** the kernel refuses with the documented typed `KernelError::Unsupported` reason without altering existing admission contracts

## MODIFIED Requirements

### Requirement: Kernel trims and copes structural weldment members cleanly

`cadio-kernel` SHALL provide deterministic miter, butt, and saddle-coping (`cope_member_to_body`) operations against planar or curved mating members, including double-ended coping. Trimmed members SHALL pass `validate()` as closed manifold solids with zero interference and `TOUCHING` contact via direct cellular subtraction without arbitrary radial inflation; any bounded equal-OD tangency relief SHALL stay explicitly scoped and strictly below contact tolerance.

#### Scenario: Mitered 90-degree square tube corner sits flush with zero interference

- **WHEN** two `25x25x2 mm` square tubes meeting at a 90° corner are trimmed with `trim_member_miter`
- **THEN** both resulting solids pass `validate()`, exhibit `0.0 mm³` pairwise interference, have `45.0°` end cut angles, and form a single connected component

#### Scenario: Round branch tube copes cleanly against a curved main tube

- **WHEN** a `Ø16x2 mm` branch tube meeting a `Ø24x2 mm` main tube at 90° is trimmed with `cope_member_to_body`
- **THEN** the branch end conforms to the curved outer wall of the main tube as a closed manifold solid with `0.0 mm³` interference and `TOUCHING` contact along the saddle seam

#### Scenario: Continuous round tube copes cleanly at both ends without splitting the member

- **WHEN** a single continuous `Ø20x2 mm` round tube spanning between two `Ø30x2.5 mm` posts is coped sequentially at both ends with `cope_member_to_body`
- **THEN** the resulting single solid passes `validate()` without radial inflation, exhibits `0.0 mm³` interference against both posts, and achieves `TOUCHING` contact at both saddle seams

#### Scenario: Equal-OD saddle coping preserves contact without arbitrary geometry distortion

- **WHEN** an equal-OD branch tube is coped against a mating tube of identical outer diameter with a valid exterior keep anchor
- **THEN** the operation succeeds either directly or via an explicitly bounded tangency relief strictly below default contact tolerance while preserving `0.0 mm³` interference and `TOUCHING` contact
- **AND** non-solid inputs, non-positive tolerances, or a keep anchor inside the primary body refuse with `KernelError::Degenerate`

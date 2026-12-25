## ADDED Requirements

### Requirement: All solid Booleans route exclusively through the unified cellular fuse pipeline with zero fallback assemblers

`cadio-kernel` SHALL complete M3 Boolean consolidation (`#143`) so every solid Boolean routes solely through `cadio_kernel::fuse` with zero fallback assemblers. Obsolete `zone.rs` SHALL be removed, `solid_boolean.rs` and `boolean.rs` SHALL remain thin admission/merge facades over `fuse`, and all closed-form precision, `TopologyJournal` lineage, K0 determinism, and `KernelError::Unsupported` refusal contracts SHALL remain intact.

#### Scenario: Unified Boolean facades deliver identical closed-form precision and lineage through `fuse`

- **WHEN** `boolean::cut_journalled`, `boolean::combine_cylinder`, `solid_boolean::combine_bodies`, and `fuse::general_fuse` are exercised across planar boxes, orthogonal/oblique cylindrical drills, blind pockets, and spherical/conical solids
- **THEN** every operation routes exclusively through `fuse`, produces validated closed manifold solids matching exact closed-form volumes within `1e-6` relative error, emits complete `TopologyJournal` evolution records, and yields byte-identical `EntityId` sequences on repeated builds

#### Scenario: Obsolete legacy patch assembler modules are removed from `cadio-kernel`

- **WHEN** inspecting `crates/cadio-kernel/src/` after `#143` retirement
- **THEN** `zone.rs` and `assemble.rs` are absent, and no solid Boolean path outside `fuse/` constructs or welds Boolean solid shells

#### Scenario: Failed cellular operations refuse directly without invoking a second assembler

- **WHEN** a Boolean receives a non-solid operand (`Sheet`/`Wire`), a zero-thickness tangent cut web, an unsupported surface intersection, or a `boolean::cut` plate-drilling violation (such as a non-cylinder box tool on a pristine rectangular plate)
- **THEN** the kernel immediately returns the documented typed `KernelError::Unsupported` without executing any fallback assembler and leaves all input bodies unmodified

### Requirement: Multi-body cellular Booleans perform simultaneous N-body decomposition without pairwise chaining drift

`fuse::general_fuse_many` (for `N >= 3` mutually intersecting solids) SHALL execute simultaneous N-body cellular decomposition: global BVH face-pair discovery, unified multi-operand SSI and shared triple-vertex imprinting before cell extraction, single-pass N-way cell classification (`Union`, `Intersection`, `Removal`, partition), and composed `TopologyJournal` lineage. Symmetric operations SHALL be geometrically invariant to operand permutation.

#### Scenario: Three mutually intersecting cylinders and three corner-sharing boxes decompose simultaneously

- **WHEN** `general_fuse_many` unites or intersects three mutually intersecting equal cylinders (`R = 10.0 mm`, axes along X, Y, Z forming a tri-axial Steinmetz intersection of exact volume `8 * (2 - sqrt(2)) * 10^3 ≈ 4686.2915 mm³`) or three overlapping boxes sharing a common coincident plane and triple vertex
- **THEN** simultaneous cellular decomposition builds one shared imprinted complex without pairwise intermediate sliver drift, passes `validate()` as a closed manifold solid, matches the exact closed-form volume within `1e-4` relative error, and produces identical volume across all 6 operand permutations

#### Scenario: Simultaneous multi-tool removal subtracts overlapping cutters in one cellular pass

- **WHEN** `general_fuse_many` applies `BooleanOperation::Removal` with one stock solid and three mutually overlapping cylindrical or prismatic tool solids
- **THEN** the kernel imprints all three cutters simultaneously, removes their union cleanly in a single cellular selection pass, passes `validate()` with exact analytic volume, and records unified `TopologyJournal` split/delete lineage from stock faces to output faces

#### Scenario: Empty N-body intersection, non-solid operand, or 3-way non-manifold pinch refuses cleanly

- **WHEN** `general_fuse_many` executes `Intersection` on three pairwise-overlapping solids whose 3-way common volume is empty, receives a non-solid (`Sheet`/`Wire`) operand or non-positive tolerance, or encounters a 3-way zero-thickness tangent pinch
- **THEN** the kernel refuses with typed `KernelError::Unsupported` or `KernelError::Degenerate` naming the empty intersection or degenerate contact rather than emitting an open or multi-use non-manifold shell

### Requirement: NURBS-NURBS surface intersections fit synchronized curves and trim free-form faces into watertight solids

`cadio-kernel::ssi`, `face_split`, and `fuse` SHALL solve regular NURBS–NURBS surface intersections via BVH patch-subdivision seeding, curvature-adaptive bidirectional marching with boundary-constrained termination, synchronized 3D `CurveDef::Nurbs` + paired `PCurve::Nurbs2` fitting (`max_error <= tol(E)`), and UV-space face trimming for both boundary-to-boundary cuts and closed internal hole loops.

#### Scenario: Intersecting free-form NURBS solids trim watertightly across Union, Intersection, and Removal

- **WHEN** two intersecting solids bounded by rational or bicubic `SurfaceDef::Nurbs` faces (including two offset NURBS hemisphere solids forming a two-sphere lens of exact volume `5*pi/12 * R^3` and two intersecting sculpted NURBS wave blocks) are combined via `general_fuse` under `Union`, `Intersection`, and `Removal`
- **THEN** every NURBS–NURBS intersection branch fits a 3D `CurveDef::Nurbs` synchronized with paired `PCurve::Nurbs2` curves within `tol(E)`, trims both NURBS faces cleanly in UV space with `0` open edges, passes full geometric and topological `validate()`, meshes watertightly, and matches exact or converged quadrature volume within `1e-4` relative error

#### Scenario: Closed NURBS-NURBS intersection forms a validated internal hole loop on a free-form face

- **WHEN** a curved NURBS tool solid passes cleanly through the interior of a sculpted bicubic NURBS slab without touching its outer boundary
- **THEN** UV trimming inserts a closed `Loop::internal = true` spline boundary with synchronized `PCurve::Nurbs2` onto the NURBS face, producing a closed validated manifold solid with watertight triangulation and accurate volume

#### Scenario: Degenerate NURBS overlap, invalid control net, or unresolvable tangent cusp refuses explicitly

- **WHEN** a NURBS–NURBS intersection receives an invalid or self-intersecting NURBS patch, encounters a singular surface-patch tangent overlap, or exceeds the curve-fitting/tracing precision budget
- **THEN** the kernel refuses cleanly with `SsiError` / `KernelError::Unsupported` or `KernelError::Degenerate` naming the failure rather than emitting unshared open edges or silently relaxing tolerance

### Requirement: Rolling-ball face-to-face blends span arbitrary analytic and NURBS support pairs with explicit intent separation

`blend::fillet_face_to_face` SHALL roll a ball of radius `R` across arbitrary analytic and `SurfaceDef::Nurbs` support face pairs—with or without a shared sharp edge—solving offset-surface spines, contact rails, and intervening-face overflow trimming into validated closed solids. Consistent with `evaluate-blend-intent`, strict radius compliance and signed contact separation SHALL stay explicit without silently clamping `R`.

#### Scenario: Non-adjacent faces separated by an intervening bridge or chamfer blend cleanly

- **WHEN** `fillet_face_to_face` is invoked with radius `R` on two primary planar or cylindrical faces separated by an intervening chamfer or bridge face whose offset surfaces intersect cleanly over the support domains
- **THEN** the kernel constructs a rolling-ball blend surface tangent to both support faces along its contact rails (normal deviation within angular tolerance), consumes or trims the intervening bridge face cleanly, passes `validate()`, and matches analytical added/removed volume within `1e-4` relative error

#### Scenario: Analytic-to-NURBS face-to-face blend and rib contact separation preserve G1 tangency

- **WHEN** `fillet_face_to_face` blends a planar or cylindrical support face against an adjacent or bridged `SurfaceDef::Nurbs` face (or rolls along a two-rib section with positive remaining land between adjacent contacts)
- **THEN** the resulting solid passes `validate()` with G1 normal alignment along both contact rails (`<= 1.0°`), synchronized `PCurve`s, watertight mesh closure, and deterministic signed contact separation measurement

#### Scenario: Infeasible radius, crossed rib contacts, or disjoint offset surfaces refuse explicitly

- **WHEN** `fillet_face_to_face` is requested with a radius `R` larger than a concave support radius, whose offset surfaces fail to intersect over the support face domains, or that causes adjacent rib contacts to cross in strict mode
- **THEN** the kernel refuses with `KernelError::Unsupported` or `KernelError::Degenerate` naming the geometric obstruction without silently shrinking `R` or returning an open shell

### Requirement: Complex vertex setback blends close N-edge mixed-convexity corners with G1 continuity

`blend::fillet_vertex_setback` SHALL build G1-continuous N-sided corner patches at solid vertices of valence `N >= 3` across uniform or per-edge radii/setbacks and all-convex, all-concave, or mixed convex/concave edge combinations. Incident blend ribbons SHALL terminate at their declared setback distances and stitch watertightly with valid Euler characteristic, synchronized `PCurve`s, and K0 determinism.

#### Scenario: Mixed convex/concave 3-edge saddle vertex and 4-edge apex vertex close with G1 continuity

- **WHEN** `fillet_vertex_setback` is applied at a 3-edge mixed-convexity vertex (2 convex + 1 concave incident edges) and at a 4-edge vertex (`N = 4`) with valid radii and setback distances
- **THEN** both outputs pass geometric and topological `validate()` as closed manifold solids, every boundary between the N-sided corner patch and adjacent blend ribbons/support faces achieves G1 normal continuity (`<= 1.0°`), setback transitions land at the declared distances within `1e-3 mm`, and repeated runs produce byte-identical topology

#### Scenario: Asymmetric per-edge setback distances produce a deterministic smooth corner patch

- **WHEN** `fillet_vertex_setback` is invoked on a 3-edge box corner with distinct valid per-edge setbacks `(s_1, s_2, s_3)` (`s_i > R`)
- **THEN** each incident edge ribbon stops at its exact declared `s_i` within `1e-3 mm`, the asymmetric corner patch meets all three ribbons smoothly (`<= 1.0°`), and the solid passes `validate()`

#### Scenario: Excess setback, low-valence vertex, or non-manifold vertex refuses explicitly

- **WHEN** `fillet_vertex_setback` receives a setback distance greater than or equal to any incident edge's length, a non-positive radius or setback, a vertex with fewer than 3 incident edges, or a non-manifold pinched vertex
- **THEN** the kernel refuses with `KernelError::Unsupported` or `KernelError::Degenerate` naming the vertex and offending edge without emitting a broken shell

### Requirement: 3D RMF sweeps evaluate continuous twist and scale laws along open and closed spines

`loft::sweep_along_curve` (via `SweepLaw` on `SweepOptions`) SHALL modulate 3D rotation-minimizing frames with continuous twist laws `theta(s)` and strictly positive scale laws `sigma(s)` (`Constant`, `Linear`, `SmoothStep`, `PiecewiseLinear`, `CubicSpline`) over normalized arc length `s in [0, 1]`. Swept solids SHALL pass `validate()`, mesh watertightly, and refuse non-positive scales or fold-backs explicitly.

#### Scenario: Open 3D spine with SmoothStep twist and linear taper matches exact station and frustum invariants

- **WHEN** a rounded profile is swept along a straight spine of length `L = 60.0 mm` with `SweepLaw::Linear { start: 1.0, end: 0.5 }` scale and `SweepLaw::SmoothStep { start: 0.0, end: pi/2 }` twist, and along a 3D curved spline spine with the same laws
- **THEN** both sweeps pass `validate()` as closed manifold solids with watertight meshes, start and end cap orientations match `0.0 rad` and `pi/2 rad` within `1e-4 rad`, end cross-section scales by `0.500 ± 1e-4`, and the straight-spine tapered volume matches the exact frustum closed form `(L / 3) * A_0 * (1 + 0.5 + 0.25)` within `1e-4` relative error

#### Scenario: Closed 3D spine with periodic scale law and integer-turn twist closes seamlessly

- **WHEN** a smooth closed profile is swept along a closed circular or periodic spline spine with a periodic `CubicSpline` scale law (`sigma(0) == sigma(1) > 0`) and an integer-turn twist (`theta(1) - theta(0) = 2 * pi`)
- **THEN** the sweep closes into a cap-free validated closed manifold solid with zero seam gap and watertight triangulation

#### Scenario: Non-positive scale, closed-spine law mismatch, or curvature fold-back refuses explicitly

- **WHEN** a sweep specifies a scale law reaching `<= 0.0` anywhere on `[0, 1]`, non-finite or non-monotone piecewise knots, a closed spine with `sigma(0) != sigma(1)` or non-integer-turn twist, or a scaled profile radius exceeding local spine radius of curvature
- **THEN** `sweep_along_curve` refuses with `KernelError::Degenerate` or `KernelError::Unsupported` naming the violated law or self-intersection constraint rather than emitting a folded shell

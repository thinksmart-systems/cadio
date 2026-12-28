## ADDED Requirements

### Requirement: Pure-Rust variational NURBS fairing minimizes bending and thin-plate energy under boundary and deviation constraints

`cadio-kernel::fairing` SHALL minimize bending energy on `NurbsCurve`s and thin-plate energy on `NurbsSurface`s in pure safe Rust subject to declared `C0`/`G1`/`G2` boundary constraints and a positive finite maximum point-wise deviation bound `delta_max`. Faired outputs MUST strictly reduce energy on perturbed inputs, satisfy `max_deviation <= delta_max`, improve `CurvatureComb` smoothness, and remain K0 bit-identical across repeat runs.

#### Scenario: Noisy NURBS curve and surface reduce fairing energy within delta_max while preserving boundary continuity and Curvature Comb smoothness

- **WHEN** `cadio_kernel::fairing` fairs a perturbed cubic/quartic `NurbsCurve` and a perturbed bicubic/biquartic `NurbsSurface` with `FairingBoundaryConstraint::G1` or `G2` and `delta_max = 0.5 mm`
- **THEN** the faired curve and surface satisfy `E_faired < E_initial`, maximum evaluated point-wise deviation from the input is `<= 0.5 mm`, boundary positions/tangents/curvatures remain invariant within `1e-9`, `curvature_comb` curvature total variation strictly decreases, and two consecutive runs produce bit-identical control nets

#### Scenario: Invalid fairing bounds or insufficient control points refuse upfront with typed diagnostics

- **WHEN** a caller passes `delta_max <= 0.0` or non-finite, a malformed rational spline, or a `G2` boundary lock on a curve/surface lacking free interior control points
- **THEN** `cadio-kernel::fairing` refuses upfront with a typed `KernelError::Degenerate` naming the invalid parameter or insufficient control-point count rather than mutating locked boundaries

### Requirement: Pure-Rust surface continuity matcher achieves quantitative G1, G2, and G3 continuity across analytic and NURBS boundaries

`cadio-kernel::fairing::match_surface_continuity` SHALL adjust a target `NurbsSurface` boundary to match an analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) or `NurbsSurface` reference boundary up to `G1`, `G2`, or `G3` continuity and return a `SurfaceMatchReport` measuring gap, tangent angle, curvature error, and curvature-derivative error.

#### Scenario: Surface match satisfies quantitative G1, G2, and G3 thresholds across analytic and NURBS joins

- **WHEN** `match_surface_continuity` matches a NURBS transition patch to (a) a cylindrical/planar analytic boundary and (b) a curved bicubic/biquartic `NurbsSurface` boundary at orders `G1`, `G2`, and `G3`
- **THEN** the matched surface achieves `C0` gap `<= 1e-6 mm`, `G1` normal angle deviation `<= 0.5 deg`, `G2` relative normal-curvature error `<= 1%` (or `<= 1e-4` absolute on flat references), and `G3` relative curvature-derivative error `<= 2%` (or `<= 1e-4` absolute on constant-curvature references) across all boundary sample stations

#### Scenario: Disconnected or degenerate boundaries refuse surface matching explicitly

- **WHEN** `match_surface_continuity` receives a target and reference boundary separated beyond `c0_tolerance` or a collapsed zero-length boundary edge
- **THEN** the matcher refuses with a typed `KernelError` naming the boundary gap or degeneracy without silently warping interior control points

### Requirement: Pure-Rust Catmull-Clark Sub-D converts bidirectionally with watertight validated NURBS solids

`cadio-kernel::subd` SHALL convert valid quad `SubdCage` control meshes into exact bicubic B-spline patches on regular quads (all corners valence 4) and G1-verified (`<= 0.5 deg`) patches around extraordinary vertices (`valence != 4`), stitching all patches into a watertight `Body` passing `validate()`. `nurbs_to_subd_cage` SHALL extract a valid quad `SubdCage` from conforming NURBS patch solids and refuse unsupported topologies explicitly.

#### Scenario: Regular torus cage and extraordinary-vertex cube/star cages convert to watertight validated B-Rep solids and round-trip through nurbs_to_subd_cage

- **WHEN** `cadio_kernel::subd::subd_to_nurbs_body` converts (a) a regular all-valence-4 quad torus cage and (b) a closed cube/star cage containing extraordinary vertices (`valence = 3, 5, 6`), followed by `nurbs_to_subd_cage`
- **THEN** regular quad patches match the exact bicubic Catmull-Clark limit surface within `1e-12`, extraordinary-vertex patch seams satisfy `G1 <= 0.5 deg`, every resulting closed `Body` passes `cadio_kernel::validate` with positive finite volume and zero open edges, and `nurbs_to_subd_cage` extracts a valid conforming quad `SubdCage` deterministically

#### Scenario: Non-manifold, inconsistently wound, or degenerate Sub-D cages refuse upfront

- **WHEN** a caller submits a `SubdCage` containing an edge shared by 3 faces, inconsistent adjacent quad winding, an out-of-range vertex index, or a zero-area collapsed quad
- **THEN** `cadio-kernel::subd` refuses upfront with a typed error naming the offending edge, face, or vertex index rather than emitting a cracked shell

### Requirement: Mold and Castings workbench analyzes draft and undercuts, constructs parting surfaces, applies shrinkage, and splits core/cavity blocks with volume conservation

`cadio-kernel::mold` SHALL perform exact pull-direction draft-angle and undercut analysis (`analyze_draft_undercuts`), closed parting-line extraction, ruled/radiate parting surface construction, isotropic and anisotropic thermal shrinkage scaling, and watertight core/cavity mold-block splitting via `cadio_kernel::fuse::general_fuse` with closed-form volume conservation.

#### Scenario: Drafted part with shrinkage splits cleanly into watertight core and cavity halves conserving exact mold-block volume

- **WHEN** `cadio_kernel::mold` analyzes a closed drafted housing solid along pull direction `+Z` (`min_draft_angle_deg = 2.0`), applies isotropic (`1.5%`) or anisotropic (`(1.2%, 1.8%, 1.0%)`) shrinkage scaling, extracts its parting loop, builds the ruled/radiate parting surface, and splits an enclosing mold block via `general_fuse`
- **THEN** `analyze_draft_undercuts` reports zero undercuts and accurate per-face min/max draft angles, shrinkage scaling satisfies `|V_scaled / V_part - s_x * s_y * s_z| <= 1e-6`, both `core_body` and `cavity_body` pass `cadio_kernel::validate` as closed manifold solids, and closed-form volume conservation holds within `|V_core + V_cavity + V_part_scaled - V_mold_block| <= 1e-5 * V_mold_block`

#### Scenario: Undercut geometries, zero pull directions, non-enclosing mold blocks, or invalid shrinkage factors are diagnosed or refused explicitly

- **WHEN** `analyze_draft_undercuts` evaluates a body with an overhanging internal lip blocking straight `+Z` pull, or `mold_split` receives a zero pull vector, a part protruding outside the mold block, or a shrinkage factor yielding non-positive scale
- **THEN** `analyze_draft_undercuts` explicitly flags the exact undercut `FaceId`s with negative draft / ray-reentry status, and invalid split/shrinkage parameters refuse upfront with a typed `KernelError` naming the violated constraint

### Requirement: Piping and Wire Routing builds on Sketch3D with minimum bend-radius enforcement, standard fittings, bundle sizing, and clash/bend verification

`cadio-kernel::routing` SHALL consume solved `Sketch3D` centerlines (`sketch3d_wire`) to build 3D orthogonal/filleted pipe spools and multi-conductor wire harnesses, generate standard `Elbow`, `Tee`, and `Flange` fittings, compute deterministic harness bundle diameters, verify clash and bend-radius compliance, and produce exact pipe-spool and wire cut-list BOM metrics.

#### Scenario: Multi-branch 3D Sketch pipe spool and wire harness build validated solids with exact cut-list lengths and bundle diameter

- **WHEN** `cadio_kernel::routing` routes a `Sketch3D` orthogonal/filleted centerline with `Elbow`, `Tee`, and `Flange` fittings and a multi-conductor wire harness (`>= 4` wires of mixed outer diameters plus jacket thickness) whose bend radii all satisfy `R >= min_bend_radius_mm`
- **THEN** all swept pipe segments, fitting bodies, and harness bundle envelopes pass `cadio_kernel::validate`, the computed bundle diameter satisfies exact packing bounds (`>= sqrt(sum(d_i^2)) + 2 * jacket`), the routing BOM matches closed-form straight plus arc developed lengths within `1e-6 mm` with exact fitting counts, and clash/bend verification passes deterministically

#### Scenario: Bend radii below min_bend_radius, invalid pipe walls, or clashing runs are refused or reported explicitly

- **WHEN** a pipe or harness route contains an `Arc3D` or `Spline3D` segment whose minimum radius of curvature is strictly smaller than `min_bend_radius_mm`, specifies `2 * wall_thickness >= outer_diameter`, or intersects a declared obstacle or sibling run
- **THEN** bend-radius and wall-thickness violations refuse upfront with a typed `RoutingError` naming the route, offending segment, measured radius, and `min_bend_radius_mm`, and clash verification reports the exact interfering run/obstacle IDs with zero false passes

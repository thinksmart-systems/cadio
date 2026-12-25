## ADDED Requirements

### Requirement: Kernel constructs exact helical thread and involute gear B-Rep solids

`cadio-kernel` SHALL construct deterministic B-Rep solids for exact helical threads (`cadio_kernel::thread`, plus schematic cosmetic cylinder mode) and exact involute spur and helical gears (`cadio_kernel::gear`). Generated solids SHALL pass geometric and topological `validate()`, mesh watertightly, obey K0 byte-identical determinism, and refuse degenerate or self-intersecting parameters with typed `KernelError`.

#### Scenario: External helical metric thread matches ISO 68-1 pitch and flank geometry

- **WHEN** `cadio_kernel::thread` builds a right-handed external `M10 × 1.5` helical thread (`nominal_diameter = 10.0 mm`, `pitch = 1.5 mm`, `length = 15.0 mm`, `lead_in_turns = 0.5`, `lead_out_turns = 0.5`)
- **THEN** the returned `Body` passes `validate()` as a closed manifold solid, meshes watertightly, exhibits axial crest spacing equal to `1.500 ± 1e-4 mm`, major diameter `10.000 ± 1e-3 mm`, and minor diameter matching `d - 2 * (5/8) * (sqrt(3)/2 * P) ≈ 8.3763 mm` within `1e-2 mm`
- **AND** building the same thread specification twice yields byte-identical vertex, edge, face, and `EntityId` order

#### Scenario: Involute spur and helical gears satisfy exact involute flank and twist mathematics

- **WHEN** `cadio_kernel::gear` builds a spur gear (`m = 2.0 mm`, `z = 20`, `alpha = 20°`, `profile_shift = 0.0`, `backlash = 0.1 mm`, `root_fillet = 0.4 mm`, `face_width = 10.0 mm`, `bore_diameter = 10.0 mm`, `keyway = Some(3.0, 1.4)`) and a helical gear (`helix_angle = 15°`)
- **THEN** both bodies pass `validate()` as closed manifold solids with watertight meshes, every active tooth flank lies on the exact involute curve `r(phi) = r_b * [cos(phi) + phi*sin(phi), sin(phi) - phi*cos(phi)]` within `1e-3 mm`, pitch-circle circular tooth thickness equals `pi * m / 2 - backlash` within `1e-3 mm`, and the helical gear end-to-end phase twist equals `2 * face_width * tan(15°) / (m * z)` within `1e-4 rad`

#### Scenario: Degenerate thread or gear inputs refuse cleanly without self-intersecting shells

- **WHEN** a caller requests a thread with non-positive pitch or length, thread depth leaving a non-positive core diameter, or a gear with `z < 5`, non-positive module or face width, pressure angle outside `(0°, 45°)`, `|helix_angle| >= 60°`, or a bore/keyway intersecting the root fillet circle
- **THEN** the kernel refuses with `KernelError::Degenerate` or `KernelError::Unsupported` naming the violated geometric bound rather than emitting an open or self-intersecting shell

### Requirement: Kernel models constant-thickness sheet metal flanges and unfolds exact 2D flat patterns

`cadio-kernel::sheet_metal` SHALL construct constant-thickness planar base flanges, cylindrical edge bend flanges, and corner bend reliefs (`Rectangular`, `Obround`, `Tear`), extract ordered bend tables, and unfold exact 2D flat patterns satisfying `BA = (pi / 180) * |theta| * (R_i + K * t)` and `BD = 2 * (R_i + t) * tan(|theta| / 2) - BA`. Non-developable faces, invalid K-factors, and self-intersecting bends SHALL refuse explicitly.

#### Scenario: 90-degree L-bracket unfolds to exact closed-form K-factor bend allowance

- **WHEN** a `100.0 × 50.0 mm` base flange of thickness `t = 2.0 mm` receives a `90.0°` upward edge flange of outer leg length `40.0 mm` with inside bend radius `R_i = 3.0 mm` and `K = 0.40`
- **THEN** the folded 3D solid passes `validate()` with closed manifold topology and exact cylindrical inner (`R = 3.0 mm`) and outer (`R = 5.0 mm`) bend walls
- **AND** unfolding produces a closed 2D outer contour with zero self-intersection whose total unfolded length equals `(100.0 - 5.0) + (pi / 2) * (3.0 + 0.40 * 2.0) + (40.0 - 5.0) = 135.969026... mm` within `1e-4 mm`
- **AND** the bend table reports `BA = 5.969026... mm`, `BD = 4.030974... mm`, `direction = Up`, and the exact `BEND_UP` centerline coordinates

#### Scenario: Corner relief cuts and multi-direction Z-bend separate bend-up and bend-down layers cleanly

- **WHEN** a sheet metal part combines two adjacent perpendicular `90°` flanges with `Rectangular` (or `Obround`) corner relief cuts and a third opposite-direction `-90°` flange (Z-bend)
- **THEN** both the folded 3D solid and unfolded 2D flat pattern pass geometric validation with zero flange-to-flange overlap, explicit relief cutouts on the relief contour set, and distinct `BEND_UP` and `BEND_DOWN` centerline entries in deterministic bend-ID order

#### Scenario: Non-developable faces, invalid K-factors, or self-intersecting bends refuse explicitly

- **WHEN** sheet metal construction or unfolding receives a doubly curved non-developable surface (such as a sphere or free-form saddle), a variable-thickness solid, a K-factor outside `(0.0, 1.0]`, a negative inside radius, a bend angle equal to `0°` or `|theta_deg| >= 180°`, or a flange whose folded solid or unfolded flat pattern self-intersects
- **THEN** `cadio-kernel::sheet_metal` refuses with `KernelError::Unsupported` or `KernelError::Degenerate` naming the exact geometric failure rather than emitting a distorted or overlapping flat pattern

### Requirement: Kernel projects orthographic break views and lays out collision-free associative BOM balloons

`cadio-kernel::hlr` SHALL shorten orthographic projections across declared break intervals (`hlr::break_view`) with `Zigzag` or `SCurve` break lines while keeping associative B-Rep dimensions at their true unshortened values, and SHALL anchor and lay out collision-free associative BOM balloons (`hlr::balloon`) on visible occurrence geometry matching canonical BOM item numbers.

#### Scenario: Orthographic break view shortens a long shaft while preserving true B-Rep length dimension

- **WHEN** an orthographic front HLR projection of a `600.0 mm × Ø20.0 mm` shaft applies a horizontal break interval `[120.0, 480.0]` with `gap_mm = 8.0` and `BreakStyle::Zigzag` (or `BreakStyle::SCurve`)
- **THEN** the projected view width shrinks from `600.0 mm` to `248.0 mm` within `1e-4 mm`, every clipped shaft silhouette edge terminates cleanly on the pair of generated break-line curves with zero stray segments inside the collapsed gap, and an associative overall linear dimension across the shaft ends retains the exact unshortened B-Rep value `600.00 mm`

#### Scenario: Multi-occurrence assembly places collision-free BOM balloons on visible geometry

- **WHEN** `hlr::balloon` lays out associative BOM balloons for a 6-occurrence mechanical assembly on an orthographic or isometric HLR view
- **THEN** every balloon displays the exact 1-based item number matching the canonical BOM row for its occurrence's definition, every leader anchor point lies on a visible projected segment/region owned by that occurrence (never an occluded back face), every pair of balloon circles maintains non-overlapping clearance (`center_distance >= r_a + r_b + min_clearance`), and repeated runs produce byte-identical coordinates

#### Scenario: Invalid break intervals or occluded/unknown balloon targets refuse explicitly

- **WHEN** a break specification supplies `start_mm >= end_mm`, overlapping break intervals, a break that removes an entire view span, `gap_mm <= 0.0`, or targets a non-orthographic (`Isometric`, `Detail`, `Auxiliary`) view, OR when a BOM balloon targets an unknown or 100%-occluded occurrence
- **THEN** the kernel refuses with a typed `KernelError::Degenerate` or `DrawingError` naming the invalid break or unanchorable occurrence rather than guessing an anchor or truncating a dimension

### Requirement: Kernel evaluates exact B-Rep edge and surface curvature combs from analytic and NURBS derivatives

`cadio-kernel::curvature_comb` SHALL sample exact differential curvature along B-Rep edges (via analytic formulas or `evaluate_curve_d2`) and face isoparametric curves strictly via `SurfaceEval::curvature` (Gaussian, mean, and principal curvatures). Comb sampling SHALL NOT finite-difference display meshes and SHALL emit deterministic, finite quill geometry.

#### Scenario: Analytic cylinder, sphere, and plane faces match closed-form Gaussian, mean, and principal curvatures

- **WHEN** `curvature_comb` evaluates a cylindrical face of radius `R = 10.0 mm`, a spherical face of radius `R = 10.0 mm`, and a planar face
- **THEN** the cylinder reports `K == 0.0`, `|H| == 0.05` (`1 / (2R)`), and principal magnitudes `{0.0, 0.1}` within `1e-9`; the sphere reports `K == 0.01` (`1 / R^2`) and `|H| == 0.1` (`1 / R`) within `1e-9`; and the planar face reports identically zero curvature and zero-length quills

#### Scenario: Free-form NURBS edge and surface combs produce smooth deterministic quills

- **WHEN** `curvature_comb` evaluates a cubic NURBS curve edge and a smooth NURBS loft/fillet face with `samples = 32` and positive `scale`
- **THEN** every returned sample point and quill endpoint is finite, quills orient along the exact surface/curve normal scaled proportionally to the requested curvature metric, and two consecutive evaluations produce bit-identical output

#### Scenario: Invalid comb parameters or missing entities refuse explicitly without NaN propagation

- **WHEN** a caller requests curvature comb sampling with `samples < 2`, non-positive or non-finite `scale`, or an entity ID absent from the body
- **THEN** the kernel refuses with `KernelError::Degenerate` naming the invalid parameter or entity, and any isolated parametric singularity (such as a sphere pole) is skipped cleanly without emitting `NaN` or `Inf` quill coordinates

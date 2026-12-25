## ADDED Requirements

### Requirement: Kernel validates semantic ISO/ASME/GB MBD/PMI against live B-Rep geometry and projects annotations to 2D drawing views

`cadio-kernel::pmi` SHALL validate `DatumFeature`s and `SemanticFeatureControlFrame`s across all 8 geometric characteristics (`Flatness`, `Parallelism`, `Perpendicularity`, `Concentricity`, `Position`, `Cylindricity`, `Runout`, `ProfileOfSurface`), `MMC`/`LMC` modifiers, and ordered datum frames against live B-Rep faces and axes, measuring actual geometric conformance, flagging stale anchors, and projecting semantic PMI symbols deterministically into 2D orthographic views.

#### Scenario: Valid semantic PMI across all 8 GD&T characteristics passes live B-Rep validation and projects cleanly

- **WHEN** `cadio_kernel::pmi::validate_pmi` evaluates a solid body carrying persistent-anchor `DatumFeature`s (`A`, `B`, `C`) and `SemanticFeatureControlFrame`s covering `Flatness`, `Parallelism`, `Perpendicularity`, `Concentricity`, `Position` (with `diameter_zone` and `MMC`), `Cylindricity`, `Runout`, and `ProfileOfSurface`
- **THEN** every conforming frame reports `Valid` with deterministic measured live deviation within tolerance, `project_pmi_to_view` places finite non-overlapping 2D datum flags and feature control frames in view coordinates, and repeat evaluations are K0 bit-identical

#### Scenario: Semantically illegal GD&T definitions or stale anchors fail live validation with named violations

- **WHEN** `validate_pmi` receives (a) a `Flatness` or `Cylindricity` frame with a datum reference, (b) an `MMC`/`LMC` modifier attached to a single non-feature-of-size plane, (c) a `Cylindricity` or `Runout` frame targeting a planar face, (d) an undeclared datum letter, or (e) a dangling `PmiAnchor` after an upstream face deletion
- **THEN** validation returns explicit typed `PmiViolation` diagnostics naming the offending frame ID and violation kind rather than silently passing

### Requirement: Kernel generates exact B-Rep gouge-checked multi-axis CAM toolpaths with closed-form scallop height bounds

`cadio-kernel::cam` SHALL generate deterministic cutter-location toolpaths directly from B-Rep geometry for `Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, and `Indexed5Axis` (`3+2` tilted work-plane) operations. Every cutting move MUST pass exact B-Rep gouge verification (`max_gouge_mm <= gouge_tolerance_mm`), and `BallEnd3Axis` finishing MUST satisfy its closed-form scallop height bound.

#### Scenario: All six CAM operation families generate zero-gouge toolpaths satisfying closed-form scallop bounds

- **WHEN** `cadio_kernel::cam` generates toolpaths over exact B-Rep solid features for `Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis` (`target_scallop_mm = 0.02 mm`), and `Indexed5Axis` (`30 deg` tilted face)
- **THEN** exact B-Rep gouge verification reports `gouge_count == 0` (`max_gouge_mm <= 0.005 mm`) for every operation, `BallEnd3Axis` satisfies `max_measured_scallop_mm <= 0.02 mm` from its closed-form stepover bound, `Indexed5Axis` emits exact rotary work-plane angles aligned to the tilted face normal, and repeat runs are K0 bit-identical

#### Scenario: Oversized tools or gouging toolpaths refuse explicitly with typed diagnostics

- **WHEN** a caller requests a `Pocket25D` or `DrillCycle` with a cutter diameter larger than the feature width/bore, non-positive feed/spindle parameters, or a path that penetrates a protected solid wall beyond `gouge_tolerance_mm`
- **THEN** `cadio-kernel::cam` refuses upfront with `CamError::GougeDetected` or `CamError::InaccessibleFeature` naming the offending operation, face ID, and penetration depth

### Requirement: Pure-Rust conceptual modal CAE solves generalized symmetric eigenproblems within 3% of Euler-Bernoulli cantilever theory with mandatory early-warning disclaimer

`cadio-kernel::fea::modal` SHALL solve the generalized symmetric eigenproblem `K * phi = omega^2 * M * phi` in pure safe Rust (zero external BLAS, `wasm32`-clean) over a closed manifold solid `Body`, returning sorted natural frequencies (Hz), mass-normalized mode shapes (`|phi_i^T M phi_j - delta_ij| <= 1e-6`), and unconditional `early_warning_only: true` plus `EARLY_WARNING_DISCLAIMER`.

#### Scenario: Fixed-free rectangular cantilever beam 1st bending frequency matches Euler-Bernoulli closed form within 3%

- **WHEN** `cadio_kernel::fea::modal::solve_modal_analysis` solves the first `>= 3` natural modes of a fixed-free rectangular 6061-T6 aluminum cantilever beam (`240 x 20 x 6 mm`, `E = 68,900 MPa`, `nu = 0.33`, `density = 2,700 kg/m^3`)
- **THEN** the computed 1st bending natural frequency agrees with the closed-form Euler-Bernoulli value `f_1 = (1.87510407^2 / (2 * pi * L^2)) * sqrt(E * I / (rho * A))` within `<= 3%` relative error, mode shapes satisfy `|phi_i^T M phi_j - delta_ij| <= 1e-6`, `result.early_warning_only == true` with `EARLY_WARNING_DISCLAIMER`, and two consecutive solves are K0 bit-identical

#### Scenario: Invalid material density, under-constrained faces, zero requested modes, or non-solid bodies refuse upfront

- **WHEN** `solve_modal_analysis` receives `density_kg_m3 <= 0.0` or non-finite, `num_modes == 0`, an open sheet body, an unknown fixed `FaceId`, or zero fixed boundary faces
- **THEN** the solver refuses upfront with a typed `FeaError` naming the violated constraint without returning unverified eigenvalues

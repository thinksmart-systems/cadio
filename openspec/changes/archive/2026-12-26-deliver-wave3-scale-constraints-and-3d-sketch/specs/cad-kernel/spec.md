## ADDED Requirements

### Requirement: Quantified TNP survival benchmark gates topological identity rebinding with zero silent jumps

`cadio-kernel::tnp_bench` SHALL evaluate deterministic topological naming persistence across `TopologyJournal`, `CellTracker`, and semantic selectors over at least 25 B-Rep mutation scenarios spanning face splits, coplanar merges, hole insertions, parameter resizes, and boolean cuts. It SHALL report per-family survival rates, MUST enforce `silent_wrong_jumps == 0`, and MUST refuse ambiguous or deleted targets explicitly.

#### Scenario: Positive upstream mutation scenarios achieve quantified TNP survival without silent jumps

- **WHEN** `cadio_kernel::tnp_bench` runs the full suite of `>= 25` deterministic scenarios spanning upstream face splits, coplanar face merges, through/blind hole insertions, parameter resizes, and boolean cuts
- **THEN** the returned `TnpSurvivalReport` records `silent_wrong_jumps == 0`, overall positive-case survival `>= 90%`, `100%` survival on parameter resizes and non-destructive hole insertions, and bit-identical report counts across two consecutive runs

#### Scenario: Symmetric face splits and full-target deletions refuse explicitly instead of jumping references

- **WHEN** an upstream operation splits a referenced planar face into two geometrically identical equidistant twin faces or completely removes a referenced face via a full-width cut
- **THEN** `CellTracker` / `BRepScope` returns an explicit ambiguous or unresolved refusal (`RebindMethod::Unresolved`) naming the origin entity rather than silently rebinding to an unintended sibling or neighboring face

### Requirement: Kernel solves coupled multi-loop gear, rack-and-pinion, cam-follower, and limit-contact assemblies with SVD over-constraint diagnostics

`cadio-kernel::kinematics` SHALL solve coupled multi-loop rigid-body assemblies (including `flexible: true` sub-assemblies) combining `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle` mates via a pure-Rust damped nonlinear active-set solver. `kinematics::over_constraint` SHALL run pure-Rust Jacobian SVD rank/nullspace analysis returning an `OverConstraintReport` naming conflicting vs. redundant mate IDs and remaining DOF.

#### Scenario: Coupled gear train, rack-and-pinion, and cam-follower converge to closed-form kinematics

- **WHEN** an assembly couples an input revolute shaft (`theta_a = 30.0°`) via a `Gear` mate (`ratio = 2.0`, `reverse = true`), a `RackAndPinion` mate (`pitch_radius = 15.0 mm`), and an eccentric circular `CamFollower` (`eccentricity = 5.0 mm`, `base_radius = 20.0 mm`, `follower_radius = 4.0 mm`) in a multi-loop mechanism
- **THEN** the coupled solver converges with residual `<= 1e-9`, the driven gear rotates by `-60.0° ± 1e-6°`, the rack translates by `15.0 * (60° in rad) ± 1e-6 mm`, the follower maintains tangent contact distance `4.0 ± 1e-6 mm` to the cam profile, and repeat solves produce bit-identical body poses

#### Scenario: Bounded LimitDistance and LimitAngle mates clamp at stops and release inside the feasible interval

- **WHEN** a sliding actuator constrained by `LimitDistance { min: 10.0, max: 40.0 }` or a hinge constrained by `LimitAngle { min_deg: -45.0, max_deg: 45.0 }` is driven inside `(min, max)` and then driven beyond `max`
- **THEN** interior poses keep the limit inactive without consuming mechanism DOF, poses driven past `max` clamp deterministically to `40.0 ± 1e-6 mm` or `45.0° ± 1e-6°` with the active limit recorded in `OverConstraintReport`, and reversing drive direction releases the limit smoothly

#### Scenario: Jacobian SVD OverConstraintReport separates redundant mates from conflicting mates and propagates flexible sub-assemblies

- **WHEN** an assembly contains either (a) a consistent redundant parallel mate alongside an already-constrained closed loop, (b) an inconsistent pair of conflicting distance mates (`distance = 20.0 mm` vs. `distance = 25.0 mm`) on the same grounded pair, or (c) a sub-assembly marked `flexible: true` whose internal slider connects to a parent lever
- **THEN** case (a) reports `ConstraintStatus::OverConstrained` naming the exact redundant mate ID with zero residual, case (b) reports `ConstraintStatus::Inconsistent` naming the minimal conflicting mate IDs and non-zero residual magnitudes, and case (c) solves the parent lever and sub-assembly internal slider simultaneously in one coupled Jacobian

#### Scenario: Invalid gear, rack, cam, or limit parameters refuse upfront with typed diagnostics

- **WHEN** a caller constructs a `Gear` mate with `ratio == 0.0` or non-finite ratio, a `RackAndPinion` mate with `pitch_radius <= 0.0`, a `CamFollower` with `follower_radius < 0.0` or an open/degenerate profile, or a `LimitDistance`/`LimitAngle` with `min > max`
- **THEN** the kernel refuses upfront with a typed `ConstraintError` or `MateError` naming the mate and invalid parameter rather than solving a singular system

### Requirement: Pure-Rust SketchSystem3 solves constrained 3D sketches and drives sweeps, hollow tubes, and spatial weldments

`cadio-kernel::constraint::sketch3` SHALL solve constrained 3D sketches (`Line3D`, `Arc3D`, `Spline3D` / `CurveDef::Nurbs`) under `Fixed`, `Coincident`, `AlongAxis`, `Distance`, `Parallel`, `Perpendicular`, `Tangent`, `EqualLength`, `OnPlane`, and `Angle` constraints with exact DOF and conflict diagnostics. `sketch3d_wire` SHALL feed solved connected chains directly into 3D sweeps, hollow tubes, and spatial weldments.

#### Scenario: Constrained 3D space-frame and tangent bend-tube centerline solve to exact closed-form coordinates and DOF

- **WHEN** `SketchSystem3` solves a 3D tube centerline combining three orthogonal `Line3D` runs (`AlongAxis` X/Y/Z, `Distance` lengths, `EqualLength`, `Perpendicular`, `OnPlane`), two connecting `Arc3D` bends constrained `Tangent` at shared `Coincident` join points, and a `Spline3D` transition segment constrained `Angle` and `Tangent` to the outlet
- **THEN** the solver converges with residual `<= 1e-9`, all lengths, angles, tangencies, and plane memberships hold within `1e-6`, collinearity constraints (`AlongAxis`, `Parallel`, `Tangent`) consume exactly 2 Jacobian rows without false over-constraint, and repeat solves are K0 bit-identical

#### Scenario: Solved Sketch3D feeds sweep_along_curve, sweep_hollow_tube, and spatial weldments directly

- **WHEN** a solved connected `Sketch3D` containing `Line3D`, `Arc3D`, and `Spline3D` segments is passed as the spine to `sweep_along_curve`, `sweep_hollow_tube`, and a multi-member spatial weldment frame
- **THEN** each downstream operation produces a closed manifold solid passing `validate()` with watertight tessellation and exact swept/member length matching the solved 3D sketch curves

#### Scenario: Conflicting 3D constraints, collinear 3-point arcs, or disconnected sweep chains refuse explicitly

- **WHEN** `SketchSystem3` receives mutually inconsistent 3D constraints (such as conflicting `Distance` bounds on a fixed segment), an `Arc3D` defined by three collinear points, or `sketch3d_wire` receives a disconnected or zero-length 3D sketch chain for sweeping
- **THEN** `SketchSystem3` reports `ConstraintStatus::Inconsistent` naming the exact conflicting constraint indices, and degenerate arcs or disconnected chains refuse with `KernelError::Degenerate` naming the offending entity

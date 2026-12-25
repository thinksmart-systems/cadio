## ADDED Requirements

### Requirement: Design sources declare gear, rack-and-pinion, cam-follower, limit-contact mates, and flexible sub-assemblies with lossless lifting

`cadio-design::assembly` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle` mates plus `flexible(true)` sub-assembly mounts. Lowered assembly programs containing these mates and flexible sub-assemblies SHALL round-trip losslessly through `lift_document` with zero unlifted records.

#### Scenario: Coupled gear-and-limit mechanism authored in Rust DSL lowers, evaluates, and lifts losslessly

- **WHEN** a Rust design source declares a parent assembly mounting a `flexible(true)` sub-assembly and binds occurrences with `gear_mate`, `rack_and_pinion_mate`, `cam_follower_mate`, `limit_distance_mate`, and `limit_angle_mate`
- **THEN** `eval_rust_dsl` lowers the source deterministically to `.cadio` commands, evaluates converged placements matching the kernel solver within `1e-9`, and `lift_document` produces valid Rust DSL with `unlifted.is_empty()` whose re-evaluation reproduces identical placements

#### Scenario: Invalid advanced mate DSL parameters refuse before lowering

- **WHEN** a design source declares a `gear_mate` with `ratio = 0.0`, a `rack_and_pinion_mate` with `pitch_radius <= 0.0`, or a `limit_distance_mate` with `min > max`
- **THEN** `cadio-design` refuses before emitting document commands with a typed error naming the mate ID and offending parameter

### Requirement: Design sources author constrained 3D sketches for sweeps, hollow tubes, and spatial weldments with lossless lifting

`cadio-design::sketch3d` SHALL provide typed fluent Rust builders (`Sketch3D`, `line_3d`, `arc_3d`, `spline_3d`, and all 10 3D constraint methods) usable in compiled Rust sources and `eval_rust_dsl`. Solved `Sketch3D` handles SHALL feed directly into `Part::sweep`, `sweep_hollow_tube`, and `Weldment::build` spatial frames, and lowered `.cadio` programs containing `Sketch3D` commands SHALL round-trip losslessly through `lift_document`.

#### Scenario: Spatial 3D sketch weldment frame and swept hollow tube round-trip through eval_rust_dsl and lift_document

- **WHEN** a Rust design source constructs a constrained `Sketch3D` (combining `line_3d`, `arc_3d`, `spline_3d` with `fixed`, `coincident`, `along_axis`, `distance`, `parallel`, `perpendicular`, `tangent`, `equal_length`, `on_plane`, and `angle` constraints) and uses it to drive both a `sweep_hollow_tube` part and a `Weldment::build` frame
- **THEN** `eval_rust_dsl` evaluates closed validated B-Rep solids with exact swept/cut-list lengths, `lift_document` lifts all `Sketch3D` and downstream commands with `unlifted.is_empty()`, and re-evaluating the lifted source yields identical geometry

#### Scenario: Invalid 3D sketch constraints or unresolved entity names in DSL refuse upfront

- **WHEN** a Rust design source adds a `Sketch3D` constraint referencing an undeclared point/entity ID or a non-positive `distance` / out-of-range `angle`
- **THEN** `cadio-design::sketch3d` refuses before lowering with a typed error naming the sketch feature and offending constraint argument

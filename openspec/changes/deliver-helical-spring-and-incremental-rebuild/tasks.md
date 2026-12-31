## 1. OpenSpec & Core Kernel (`cadio-kernel/src/spring/`)
- [x] 1.1 Author OpenSpec proposal, design, delta specs, and tasks and pass `just spec-check`
- [x] 1.2 Implement analytic `Helix` curve/frame evaluator, 5-zone closed-and-ground elevation profile, and `CoilSpringSpec` validation with structured `SpringError::CoilBind` refusal
- [x] 1.3 Implement fast watertight NURBS helical pipe + planar end-cap B-Rep builder (`Open` and `ClosedAndGround`, right/left-handed) in `cadio-kernel/src/spring/`
- [x] 1.4 Add comprehensive unit & integration tests + performance verification in `crates/cadio-kernel/tests/coil_spring.rs`

## 2. Model Command, Rust DSL & 8th Built-In Package
- [x] 2.1 Add `CREATE_COIL_SPRING`, `CoilSpringEndStyle`, `CoilSpringParams`, and validation in `cadio-model`
- [x] 2.2 Implement `crates/cadio-design/src/standard/springs.rs` and wire `Part::coil_spring*` across `part/`, `eval/`, `lift/`, and `source.rs`
- [x] 2.3 Register `doc.create_coil_spring` in `cadio-app/src/session/` and `command_contract_matrix`
- [x] 2.4 Author `crates/cadio-app/assets/plugins/coil_spring.rs` (`cadio.dsl/coil_spring`), register as 8th bundled package in `plugins/mod.rs` and allowlist in `plugins/abi.rs`, and cover in `seed_library.rs`

## 3. Dirty-Body Incremental Rebuild & Motion Playback
- [x] 3.1 Implement transactional `crates/cadio-app/src/session/incremental_rebuild.rs` and integrate into `parameters.rs` and `focus_params.rs`
- [x] 3.2 Wire live slider drag (`try_set_focus_parameter_preview` / `commit_focus_parameter`), `joint_gizmo::apply_motion_value`, and `controls/kinematics.rs` Play/Loop playback preserving single atomic undo and Studio RT stability

## 4. 38 mm Travel Coil-Over Shock Absorber Showcase & Qualification
- [x] 4.1 Author `examples/showcase/coilover_shock_absorber.rs` with zero-clash 38 mm travel coupling piston rod slider mate and 8-turn B-Rep coil spring
- [x] 4.2 Add `crates/cadio-app/tests/modeling/coil_spring_showcase.rs` verifying incremental dirty-body counts, full-replay parity, live OCCT 7.9.3 STEP transfer at `0.0`, `19.0`, and `38.0 mm`, coil-bind refusal, and undo/redo
- [x] 4.3 Wire showcase STEP test into `scripts/check-step-transfer.sh` and run all offline gates, live OCCT transfer, and required test suites

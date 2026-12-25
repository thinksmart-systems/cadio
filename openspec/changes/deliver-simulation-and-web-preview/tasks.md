# Tasks: Early-Warning Structural FEA, Direct Viewport Mechanism Drag, and Core `wasm32` Preview Target

## 1. Early-Warning Single-Part Linear-Elastic FEA
- [ ] Implement deterministic pure-Rust tetrahedral volume meshing and linear-elastic static FEA (`solve_static_stress`) in `cadio-kernel` with explicit `FeaError` refusals for open bodies, assemblies, under-constrained boundary conditions, and invalid materials.
- [ ] Validate against closed-form axial bar and cantilever beam analytical solutions (deflection and peak von Mises stress convergence + K0 determinism).
- [ ] Add `observe.stress_estimate` command and viewport heatmap overlay in `cadio-app` with mandatory `early_warning_only: true` metadata and UI disclaimer.

## 2. Direct 3D Viewport Mechanism Handle Dragging
- [x] Render interactive drag gizmos for driven `Revolute` and `Slider` joints in `shell_nsh/viewport/` (`#356`, `#382`).
- [x] Project pointer drags onto joint rotation/translation DOFs, driving `try_set_motion_parameter` / `try_set_motion_mate_value` at interactive frame rates and committing one undo step on `on_mouse_up` (`#356`).
- [x] Add headless `ui_ux` / `viewport` regression tests verifying direct drag updates closed-loop piston/rod poses cleanly (`crates/cadio-app/src/shell_nsh/viewport/joint_gizmo_tests.rs`).

## 3. Core `wasm32-unknown-unknown` Compilation Gate
- [ ] Audit and gate any native-only filesystem/clock helpers in `cadio-model`, `cadio-kernel`, and `cadio-design` so all three crates compile cleanly for `--target wasm32-unknown-unknown`.
- [ ] Add a `just wasm-check` recipe and minimal browser showcase harness proving `radial_5_aircraft_engine.rs` evaluates and sweeps `crank_deg` in WASM.

## 4. Verification Gates
- [ ] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just clippy`, `just test-fast`, `just test-ui`, `just wasm-check`, and `just spec-check`.

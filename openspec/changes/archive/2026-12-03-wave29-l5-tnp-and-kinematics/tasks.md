## 1. L5 Kernel Capabilities
- [x] 1.1 Implement `CellTracker` and geometric `CellSignature` disambiguation (`crates/cadio-kernel/src/cell_tracker.rs`).
- [x] 1.2 Implement multi-ribbon variable-radius and chordal-width blending across chains, corners, and split rims (`crates/cadio-kernel/src/blend.rs`).
- [x] 1.3 Implement hybrid solid/sheet/wire cellular partition and selective keep rules (`crates/cadio-kernel/src/cellular_partition.rs`).
- [x] 1.4 Implement Jacobian nullspace per-part DOF decomposition, redundant/conflicting identification, and kinematic sweep (`crates/cadio-kernel/src/kinematics.rs`).

## 2. Session, Command & App Wiring
- [x] 2.1 Wire persistent `BRepScope` into `Session` and expose `observe.brep_scope`.
- [x] 2.2 Enrich `observe.assembly_dof` with `part_dofs`, `redundant_constraints`, and `conflicting_constraints`.
- [x] 2.3 Extend `FilletVariableParams` and `doc.fillet_variable` to support multi-edge selectors and `chordal_width`.

## 3. Contracts, Docs & Verification
- [x] 3.1 Add `wave29_tnp_and_kinematics` modeling integration suite and update `command_contract_matrix`.
- [x] 3.2 Sync documented command count (`252 -> 253`) in `docs/agent-workflow.md`, `docs/roadmap.md`, and `skills/cadio/SKILL.md`.
- [x] 3.3 Run `openspec validate --all --strict --no-interactive`, `just naming`, `just test-layout`, `clippy`, and modeling/agent tests.

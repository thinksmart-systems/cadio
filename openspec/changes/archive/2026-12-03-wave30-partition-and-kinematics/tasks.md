## 1. Core Contracts & Kinematics Solver
- [x] 1.1 Define `ObserveKinematicSweepParams`, `KinematicSweepOutcome`, `KinematicWaypointOutcome`, `KinematicClashPair`, and `sweep_assembly_kinematics` in `crates/cadio-app/src/session/mate_solver.rs`.
- [x] 1.2 Add unit tests in `mate_solver.rs` covering open/closed sweeps, clearance measurement, colliding waypoint detection, and invalid/grounded target refusals.

## 2. Partition Command & Design DSL
- [x] 2.1 Add `PARTITION` (`doc.partition`), `PartitionParams`, and `PartitionKeepMode` in `crates/cadio-model/src/commands.rs`.
- [x] 2.2 Add `partition`, `fillet_variable_edges`, `fillet_chordal`, and lossless lifting/lowering in `crates/cadio-design/src/{part.rs, eval.rs, lift.rs, source.rs, dsl_tokens.rs}`.

## 3. App Wiring, Registry & Verification
- [x] 3.1 Wire `doc.partition` (with `BRepScope` journal integration) and read-only `observe.kinematic_sweep` into `cadio-app/src/session/{mod.rs, builtin.rs}` and `partition` completions in `lsp.rs`.
- [x] 3.2 Add modeling/DSL integration tests (`wave30_partition_and_kinematics.rs`) and update `command_contract_matrix` and command count (`253 -> 255`) in `docs/agent-workflow.md`, `docs/roadmap.md`, and `skills/cadio/SKILL.md`.
- [x] 3.3 Run `openspec validate --all --strict --no-interactive`, `just naming`, `just test-layout`, `clippy`, and `cadio-app` / `cadio-design` test suites.

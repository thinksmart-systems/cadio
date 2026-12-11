# Wave 30 Design: Cellular Partition, Kinematic Sweep Interference, and DSL Round-Trip

## Context

`cadio-kernel` already provides `cellular_partition`, `kinematics::sweep_kinematic_motion`, `interference::exact_interference`, `gap::bodies_gap`, and multi-ribbon `blend` operators. Wave 30 wires these capabilities through `cadio-model`, `cadio-design`, and `cadio-app` while preserving strict layer boundaries and read-only observation guarantees.

## Architecture

1. **`doc.partition` and `BRepScope` Journal Integration (`cadio-model`, `cadio-app`)**:
   - `PartitionParams` validates non-empty unique `bodies`, finite positive `fuzzy_tolerance` (when present), and in-bounds origin indices for `KeepOrigins`/`ExcludeOrigins`.
   - `Session` resolves placed source bodies, runs `partition_mixed_bodies` (and `select_cells` when `!split_cells`), suppresses source features, and emits result feature(s) in one undoable checkpointed step.
   - Each emitted feature seeds `BRepScope::seed_body` and records `BRepScope::record_transition` with the partition `TopologyJournal` so downstream references survive cellular splits.
2. **Read-Only `observe.kinematic_sweep` (`cadio-app/src/session/mate_solver.rs`, `builtin.rs`)**:
   - `sweep_assembly_kinematics(&Session, &ObserveKinematicSweepParams)` validates non-empty/non-grounded targets, non-empty finite waypoints, and positive finite tolerance.
   - Constructs `AssemblySystem3` via `build_assembly_system`, invokes `sweep_kinematic_motion`, converts `body_positions` via `rigid_body_to_placement`, and when `check_interference` is enabled evaluates `exact_interference` + `bodies_gap` across sorted unsuppressed body pairs per waypoint.
   - Registered as a `.off_tile()` read-only `Group::Observe` command so `Document`, `Session` revision, and undo depth remain untouched.
3. **Design DSL Builders, Lowering & Lifting (`cadio-design`)**:
   - `part.rs` and `eval.rs` expose `partition`, `fillet_variable_edges`, `fillet_variable_law`, and `fillet_chordal`, and `Part::build` resolves multi-edge `FILLET_VARIABLE` and `chordal_width` inputs.
   - `lift.rs` emits `.partition(...)`, `.fillet_chordal(...)`, and `.fillet_variable_edges(...)` when applicable and preserves all optional fields in fallback `Command` emission.

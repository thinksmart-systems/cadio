# Change: Wave 30 Hybrid Cellular Partition, Dynamic Kinematic Sweep, and Design DSL Multi-Ribbon Lifting

## Why

Wave 29 landed the L5 kernel foundations (`cellular_partition`, `kinematics::sweep_kinematic_motion`, multi-ribbon `blend::fillet_edges_variable` / `fillet_edges_chordal`, and persistent `BRepScope`), but three user- and agent-facing gaps remained:

1. **Hybrid cellular partition had no command or DSL surface.** Callers could not invoke `partition_mixed_bodies` + `select_cells` from `cadio-model`, `cadio-design`, or the agent command channel with persistent `BRepScope` lineage tracking.
2. **Kinematic sweeps lacked dynamic per-waypoint interference and clearance checking.** `cadio_kernel::kinematics::sweep_kinematic_motion` solved constrained trajectories in `SO(3)`, but `cadio-app` did not yet expose a read-only sweep command evaluating `exact_interference` and `bodies_gap` across transformed active bodies at each waypoint.
3. **Design DSL lowering and lifting dropped multi-ribbon fillet and partition forms.** `Part::build` and `lift.rs` omitted `partition`, `fillet_variable_edges`, and `fillet_chordal` fields (`edges`, `edge_ids`, `law`, `chordal_width`, `overflow_mode`, `keep_edges`), preventing lossless source round-trips.

## What Changes

- **Hybrid cellular partition command (`cadio-model`, `cadio-app`)**:
  - Add `doc.partition` (`cadio_model::commands::PARTITION`), `PartitionParams`, and `PartitionKeepMode` mapping cleanly to `cadio_kernel::cellular_partition::{partition_mixed_bodies, select_cells}`.
  - Support `fuzzy_tolerance` and `split_cells` (`false` merges surviving cells into one feature; `true` emits each surviving cell deterministically), suppressing source features in one undoable step and recording `BRepScope::seed_body` + `BRepScope::record_transition` with the partition `TopologyJournal`.
- **Read-only kinematic sweep & dynamic interference (`cadio-app`)**:
  - Add `observe.kinematic_sweep` (`ObserveKinematicSweepParams`, `KinematicSweepOutcome`, `KinematicWaypointOutcome`, `KinematicClashPair`, reusing `MatePlacementInfo`) backed by `mate_solver::sweep_assembly_kinematics(&Session, &ObserveKinematicSweepParams)`.
  - Evaluates `cadio_kernel::kinematics::sweep_kinematic_motion` on a cloned `AssemblySystem3` and, when `check_interference` is true, runs `exact_interference` and `bodies_gap` across transformed active bodies at every waypoint without mutating `Document` or `Session`.
- **Design DSL builders, evaluation, and lossless lifting (`cadio-design`)**:
  - Add `Part::partition` / `Part::partition_with` and `Part::fillet_variable_edges` alongside `eval.rs` method arms.
  - Update `Part::build` for `FILLET_VARIABLE` and `lift.rs` for `PARTITION`, `FILLET`, and `FILLET_VARIABLE` so `partition`, `fillet_variable_edges`, and `fillet_chordal` round-trip losslessly.

## Impact

- Affected specs: `cadio-architecture`, `agent-operable-surface`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app`.
- Registry surface: 253 → 255 commands (adds `doc.partition` and read-only `observe.kinematic_sweep`, no path parameters).
- Preserves dependency direction (`docs/architecture.md`), `BTreeMap`/`BTreeSet` determinism, zero `unsafe`/`#[ignore]`, domain-native naming (`just naming`), and the 6-suite `cadio-app/tests/` layout (`just test-layout`).

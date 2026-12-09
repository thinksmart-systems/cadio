## ADDED Requirements

### Requirement: Hybrid cellular partition command (`doc.partition`) with `BRepScope` lineage

The host SHALL expose `doc.partition` accepting `PartitionParams` (`bodies`, `keep`, optional
`fuzzy_tolerance`, and `split_cells`), executing `partition_mixed_bodies` (and `select_cells` when
`!split_cells`), suppressing source features, and recording `BRepScope` lineage transitions from the
resulting `TopologyJournal` in one undoable step.

#### Scenario: Partition intersecting bodies with selective keep mode and replay identically

- **WHEN** an agent invokes `doc.partition` with valid non-duplicate `bodies`, a `PartitionKeepMode`,
  and optional `fuzzy_tolerance` or `split_cells`
- **THEN** `doc.partition` suppresses the source features, creates the surviving cell feature(s) in
  deterministic order, records `BRepScope` lineage transitions, and replays identically from the
  document program while refusing empty, duplicate, unknown, or zero-match inputs

### Requirement: Read-only kinematic sweep with dynamic interference (`observe.kinematic_sweep`)

The host SHALL expose a read-only `observe.kinematic_sweep` command (`.off_tile()`,
`Group::Observe`) backed by `sweep_assembly_kinematics(&Session, &ObserveKinematicSweepParams)`,
sweeping an assembly occurrence or mate target through ordered `waypoints` and reporting per-waypoint
solved poses, residuals, DOF, optional `min_clearance`, and `colliding_pairs` without mutating
`Session` or `Document`.

#### Scenario: Detect colliding vs collision-free waypoints along a constrained kinematic sweep

- **WHEN** an agent invokes `observe.kinematic_sweep` with a valid non-grounded `target`, finite
  `waypoints`, and `check_interference: true`
- **THEN** `observe.kinematic_sweep` returns deterministic per-waypoint placements, positive
  `min_clearance` on separated waypoints, `has_clash: true` with positive `overlap_volume` on
  colliding waypoints, and leaves `Session` revision and placements unchanged

### Requirement: Design DSL builders and lossless lifting for partition and multi-ribbon fillets

`cadio-design` SHALL provide fluent builders, evaluation, and lossless `lift.rs` round-tripping for
`partition`, `fillet_variable_edges`, and `fillet_chordal` without dropping optional parameters.

#### Scenario: Round-trip partition, variable-edge, and chordal fillets through `cadio-design`

- **WHEN** a `Part` or design source invokes `.partition(...)`, `.fillet_variable_edges(...)`, or
  `.fillet_chordal(...)` and is built and lifted back to source
- **THEN** `Part::build` evaluates the corresponding kernel operators and `lift.rs` emits matching
  fluent calls preserving all parameters

## ADDED Requirements

### Requirement: Kernel L5 modules maintain layer separation and deterministic execution

`cadio-kernel` SHALL provide independent `cell_tracker`, multi-ribbon `blend`, `cellular_partition`, and
`kinematics` modules independently of UI and document storage, using deterministic ordered collections
with zero forbidden vendor identifiers or `unsafe` blocks.

#### Scenario: Partition hybrid geometry and evaluate topological lineage deterministically

- **WHEN** callers run `partition_mixed_bodies` with `select_cells`, `fillet_edges_variable`,
  `fillet_edges_chordal`, or `analyze_dof` / `sweep_kinematic_motion` across identical inputs
- **THEN** every kernel routine returns identical results and valid topology/geometry across repeated
  runs while `cadio-app` consumes them strictly downward across the dependency boundary

# Wave 29 Design: L5 TNP Scope, Multi-Ribbon Blends, Hybrid Cellular Partition, and Kinematics

## Context

`cadio-kernel` gained `cell_tracker`, multi-ribbon variable/chordal blending in `blend`, `cellular_partition`, and `kinematics`. `cadio-app` now integrates persistent lineage tracking and additive command diagnostics without altering existing public command errors or breaking backward-compatible record schemas.

## Architecture

1. **`BRepScope` in `cadio-app/src/session/brep_scope.rs`**:
   - Stores per-feature `CellTracker` instances plus baseline `CellSignature` maps.
   - Recording runs synchronously whenever `apply_blend_result` adopts a new feature body and optional `TopologyJournal`.
   - Querying resolves prior IDs deterministically via `CellTracker::equivalent_cells` filtered against live body entities, falling back to `CellTracker::disambiguate_cell` when direct lineage terminates on rewrite.
2. **Additive Kinematic Diagnostics in `mate_solver.rs` and `builtin.rs`**:
   - Both acyclic and closed-loop solver branches invoke `cadio_kernel::kinematics::analyze_dof(&system, options)` on the solved `AssemblySystem3` and map body indices back to occurrence identifiers in deterministic sorted order.
   - `AssemblyDofInfo` keeps every existing JSON field intact and appends `part_dofs`, `redundant_constraints`, and `conflicting_constraints` with `#[serde(default)]`.
3. **Multi-Edge & Chordal `doc.fillet_variable` in `cadio-model` & `cadio-app`**:
   - `FilletVariableParams` extends additively with `edges`, `edge_ids`, and `chordal_width`.
   - `Session::fillet_variable_feature` preserves single-edge canal fallback for legacy `linear`/`smooth` laws while routing multi-edge laws through `fillet_edges_variable` and `chordal_width` through `fillet_edges_chordal`.

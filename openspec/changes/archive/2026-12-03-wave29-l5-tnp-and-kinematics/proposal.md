# Change: Wave 29 L5 Topological Naming (`CellTracker` / `BRepScope`), Multi-Ribbon Blends, Hybrid Cellular Partition, and Kinematic DOF Diagnostics

## Why

L5 kernel milestones require persistent identity survival across topology-mutating edits, variable-radius and chordal-width blending across multi-edge selections, mixed solid/sheet/wire cellular decomposition, and kinematic Jacobian mobility/over-constraint diagnosis surfaced to the desktop host and agent surface:

1. **Topological lineage dropped at the session boundary.** Kernel blends return `TopologyJournal`, yet `Session` discarded it after updating each feature body, leaving downstream references unable to trace split or merged cells back to prior entity identities.
2. **Multi-edge variable and chordal blends stopped short at single edges.** `FilletVariableParams` accepted only a single edge selector (`edge` / `edge_id`) and no `chordal_width` parameter, preventing callers from invoking multi-ribbon variable or chordal rolling-ball blends through `doc.fillet_variable`.
3. **Assembly DOF observations omitted per-part mobility and over-constraint diagnostics.** `observe.assembly_dof` surfaced only scalar totals (`dof`, `rank`, `residual`), hiding per-occurrence translational/rotational breakdowns and dependent/conflicting constraint indices computed by `cadio_kernel::kinematics::analyze_dof`.

## What Changes

- **Kernel L5 capabilities (`cadio-kernel`)**:
  - `CellTracker` (`cell_tracker.rs`) tracks `Split`, `Merged`, `Created`, and `Deleted` lineage plus geometric `CellSignature` fallback (`disambiguate_cell`).
  - `blend::{fillet_edges_variable, fillet_edges_chordal}` handles single edges, disjoint components, tangent/closed chains, sharp 2-edge miters, and converging corners.
  - `cellular_partition::{partition_mixed_bodies, select_cells}` decomposes solid, sheet, and wire inputs with provenance (`CellOrigin`) and selective cell extraction.
  - `kinematics::{analyze_dof, drag_part, sweep_kinematic_motion}` computes exact Jacobian nullspace translational/rotational DOF per rigid body, redundant vs conflicting constraints, and manifold-preserving sweeps.
- **Persistent `BRepScope` and `observe.brep_scope` (`cadio-app`)**:
  - `Session` owns a persistent `BRepScope` backed by `CellTracker`, updated automatically whenever blend/chamfer/fillet operators update a feature body.
  - Read-only `observe.brep_scope` inspects tracked feature lineage and resolves prior entity IDs onto current live entities (`lineage`, `signature_fallback`, or `direct_identity`).
- **Enriched `observe.assembly_dof` and multi-edge `doc.fillet_variable` (`cadio-model`, `cadio-app`)**:
  - `AssemblyDofInfo` gains additive `#[serde(default)]` fields `part_dofs`, `redundant_constraints`, and `conflicting_constraints`.
  - `FilletVariableParams` gains optional `edges`, `edge_ids`, and `chordal_width`, wired through `Session::fillet_variable_feature`.

## Impact

- Affected specs: `cadio-architecture`, `agent-operable-surface`.
- Affected crates: `cadio-model`, `cadio-kernel`, `cadio-design`, `cadio-app`.
- Registry surface: 252 → 253 commands (adds read-only `observe.brep_scope`, no path parameters).
- Preserves dependency direction (`docs/architecture.md`), `BTreeMap`/`BTreeSet` determinism, zero `unsafe`/`#[ignore]`, domain-native naming (`just naming`), and the 6-suite `cadio-app/tests/` layout (`just test-layout`).

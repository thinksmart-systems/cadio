## ADDED Requirements

### Requirement: Persistent `BRepScope` observation over feature topology lineage

The host SHALL expose a read-only `observe.brep_scope` command backed by `Session`'s persistent
`BRepScope` and `cadio_kernel::CellTracker`, reporting tracked feature lineage counts and resolving a
prior entity identifier onto currently live entities without mutating document state.

#### Scenario: Observe and resolve a split or rewritten entity after blend edits

- **WHEN** a modeling session creates a body, applies topological edits such as fillets or chamfers,
  and an agent calls `observe.brep_scope` with `{}` or `{ "feature": id, "entity_id": origin_id }`
- **THEN** `observe.brep_scope` answers deterministic `features` summaries and, when queried with an
  entity ID, answers `resolved_ids` alongside the resolution method (`lineage`, `signature_fallback`,
  or `direct_identity`) without changing session revision or undo depth

### Requirement: Kinematic per-part DOF and multi-edge variable fillet controls

`observe.assembly_dof` SHALL include additive per-occurrence `part_dofs` (`translational_dof`,
`rotational_dof`, `total_dof`), `redundant_constraints`, and `conflicting_constraints` alongside all
existing scalar fields, and `doc.fillet_variable` SHALL accept optional multi-edge selectors (`edges`,
`edge_ids`) and `chordal_width`.

#### Scenario: Query per-part assembly mobility and apply multi-edge variable fillet

- **WHEN** an agent queries `observe.assembly_dof` on a mated assembly or invokes `doc.fillet_variable`
  with multiple edges or `chordal_width`
- **THEN** `observe.assembly_dof` returns deterministic per-occurrence translational and rotational DOF
  counts alongside redundant constraint indices, and `doc.fillet_variable` builds a valid closed solid
  in one undoable step that replays identically from the document program

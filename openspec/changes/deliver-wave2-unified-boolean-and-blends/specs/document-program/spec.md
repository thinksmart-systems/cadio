## ADDED Requirements

### Requirement: Document commands expose simultaneous multi-body Booleans, face-to-face blends, vertex setbacks, and sweep laws with deterministic replay

The Document Program and `cadio-design` lowering SHALL expose simultaneous multi-body `doc.boolean`/`doc.partition` (`N >= 3`), `doc.fillet_face_to_face`, `doc.fillet_vertex_setback`, and structured `twist_law`/`scale_law` fields on `doc.sweep` (preserving backward compatibility for scalar options). Every command SHALL replay byte-identically with `BRepScope` lineage preserved and roll back atomically on refusal.

#### Scenario: Simultaneous N-body Boolean, face-to-face blend, and vertex setback replay identically with preserved lineage

- **WHEN** a `.cadio` document unites three mutually intersecting solids in one `doc.boolean` command, applies `doc.fillet_face_to_face` across two bridged faces, and applies `doc.fillet_vertex_setback` at a 3-edge corner, then saves and reloads
- **THEN** the replayed document matches the live solid's volume, face count, and `observe.brep_scope` lineage deterministically, and a single undo step reverts each feature cleanly

#### Scenario: `doc.sweep` with structured twist and scale laws round-trips through `.cadio` and DSL lifting

- **WHEN** a document records `doc.sweep` with a `smooth_step` twist law and `piecewise_linear` scale law along a 3D spline spine, saves to `.cadio`, reloads, and runs `lift_document`
- **THEN** replay produces bit-identical mass properties and `lift_document` emits valid Rust DSL with zero unlifted sweep records

#### Scenario: Kernel refusal on Wave 2B commands rolls back atomically and names the refusal cause

- **WHEN** a caller invokes `doc.boolean` on three pairwise-overlapping bodies with an empty 3-way intersection, `doc.fillet_face_to_face` with an infeasible radius, `doc.fillet_vertex_setback` with an excess setback, or `doc.sweep` with a non-positive scale law
- **THEN** the session returns `CommandError::Refused` quoting the typed kernel refusal, leaving document revision, geometry, and undo history completely unchanged

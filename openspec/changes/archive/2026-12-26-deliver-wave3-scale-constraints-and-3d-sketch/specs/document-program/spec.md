## ADDED Requirements

### Requirement: Incremental dirty-dependency rebuild cache evaluates only affected definitions while preserving full-replay parity

The evaluation runtime (`session/rebuild_cache.rs`) SHALL track deterministic `! param` -> definition -> occurrence dependencies so localized edits rebuild only affected definitions. Cached rebuilds MUST match clean full replay bit-for-bit on BOM, bounds, and clash results, and MUST fall back safely on invalid cache keys.

#### Scenario: Localized parameter edit rebuilds only affected definitions and preserves exact BOM, bounds, and clash parity

- **WHEN** a multi-definition assembly document containing `>= 15` unique definitions and `>= 500` occurrences updates a single `! param` driving one definition via `doc.set_params`
- **THEN** `RebuildStats` reports at least a `3.0x` reduction in evaluated definitions compared to a cold build (`evaluated_definitions <= 2` while `cached_definitions >= 13`)
- **AND** `observe.bom`, world AABB bounds, and interference check results match a cold full-document replay of the same `.cadio` text bit-for-bit

#### Scenario: Corrupted or mismatched cache entries trigger safe deterministic recomputation

- **WHEN** an `EvalKey` entry in the incremental rebuild cache is invalidated by a kernel version change, upstream parameter mutation, or missing upstream dependency key
- **THEN** the runtime treats the entry as a cache miss, recomputes the affected definition cleanly from the Document Program, and produces identical geometry and `EntityId` assignments without silently reusing stale geometry

### Requirement: Advanced mechanical mates, flexible sub-assemblies, and read-only over-constraint diagnostics persist and observe cleanly

The Document Program SHALL persist `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle` mates plus `flexible: bool` sub-assembly declarations (`#[serde(default)]`) in `.cadio` with deterministic replay and undo/redo. Read-only `observe.assembly_constraints` SHALL return `OverConstraintReport` without mutating document revision.

#### Scenario: Coupled gear and limit-contact assembly persists, replays, and answers `observe.assembly_constraints` read-only

- **WHEN** a document defines a coupled gear and bounded-slider mechanism with a `flexible: true` sub-assembly, saves to `.cadio`, reloads, and invokes `observe.assembly_constraints`
- **THEN** the replayed occurrence placements match the live document within `1e-9`, `observe.assembly_constraints` reports exact remaining DOF, zero conflicts, and active/inactive limit states, and `session.revision()` and undo history remain unchanged

#### Scenario: Legacy `.cadio` assemblies without `flexible` or advanced mate fields replay identically

- **WHEN** an existing Wave 1 or Wave 2 `.cadio` assembly document omitting the `flexible` field and using only prior `MateKind` variants is loaded and replayed
- **THEN** every sub-assembly defaults to rigid (`flexible == false`) and replays identically to baseline behavior with zero schema deserialization errors

### Requirement: Constrained 3D Sketch commands persist, replay, observe read-only, and bind directly to sweeps and weldments

The Document Program SHALL support `doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, and read-only `observe.sketch_3d` with deterministic `.cadio` replay and undo/redo. Solved `Sketch3D` IDs SHALL bind directly as spines for `doc.sweep`, hollow tubes, and spatial weldments.

#### Scenario: Constrained 3D sketch tube spine replays identically and answers `observe.sketch_3d` read-only

- **WHEN** a document creates a `Sketch3D` via `doc.create_sketch_3d`, adds `Line3D`, `Arc3D`, and `Spline3D` entities via `sketch3d.add_line`, `sketch3d.add_arc`, and `sketch3d.add_spline`, constrains them via `sketch3d.constrain`, sweeps a circular profile along the 3D sketch via `doc.sweep`, saves to `.cadio`, reloads, and calls `observe.sketch_3d`
- **THEN** the replayed swept solid matches the live solid's volume, area, and topology bit-for-bit, `observe.sketch_3d` reports solved 3D coordinates, entity list, DOF, rank, and constraint status without changing document revision, and undoing the sweep or last constraint restores prior state atomically

#### Scenario: Invalid 3D sketch references, unsolvable constraints, or disconnected sweep spines refuse atomically

- **WHEN** a caller invokes `sketch3d.constrain` with an unknown entity ID or conflicting constraint, or invokes `doc.sweep` against an empty or disconnected `Sketch3D`
- **THEN** the command returns `CommandError::Refused` naming the sketch or entity ID while leaving document revision and prior valid geometry intact

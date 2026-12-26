## ADDED Requirements

### Requirement: Class-A fairing, surface matching, and Sub-D commands persist, replay deterministically, and observe continuity read-only

The Document Program SHALL persist `doc.fair_curve`, `doc.fair_surface`, `doc.match_surface`, `doc.subd_to_nurbs`, and `doc.nurbs_to_subd` in `.cadio` with deterministic replay and atomic undo/redo. Read-only `observe.surface_continuity` SHALL report G0/G1/G2/G3 continuity metrics without mutating document revision or undo history.

#### Scenario: Sub-D solid conversion, variational fairing, and G2/G3 surface match replay bit-identically and answer observe.surface_continuity read-only

- **WHEN** a document constructs a solid via `doc.subd_to_nurbs`, fairs a NURBS face via `doc.fair_surface`, matches a boundary via `doc.match_surface`, saves to `.cadio`, reloads, and calls `observe.surface_continuity`
- **THEN** the replayed document matches live volume, surface area, and entity IDs bit-for-bit, `observe.surface_continuity` returns exact G0/G1/G2/G3 error metrics without changing `session.revision()` or undo stack, and single-step undo restores pre-operation geometry atomically

#### Scenario: Out-of-closure fairing, continuity match, or Sub-D commands refuse atomically without corrupting document state

- **WHEN** a caller invokes `doc.fair_surface` with `delta_max <= 0`, `doc.match_surface` across non-adjacent faces, or `doc.subd_to_nurbs` with a non-manifold cage
- **THEN** the command returns `CommandError::Refused` naming the offending parameter or topology defect while leaving document revision and prior valid bodies intact

### Requirement: Mold and Castings commands and read-only draft observation persist and replay deterministically

The Document Program SHALL persist `doc.mold_shrinkage` and `doc.mold_split` in `.cadio` with deterministic replay and atomic undo/redo, and SHALL expose read-only `observe.draft_analysis` returning per-face draft angles and undercut inventories without mutating document revision.

#### Scenario: Shrinkage compensation and core/cavity mold split persist, replay bit-identically, and conserve volume

- **WHEN** a document runs `observe.draft_analysis`, applies `doc.mold_shrinkage`, splits a mold block via `doc.mold_split`, saves to `.cadio`, and reloads
- **THEN** `observe.draft_analysis` leaves `session.revision()` unchanged and reports per-face draft classifications, the replayed core and cavity solids match live volumes and topology bit-for-bit, and volume conservation holds against the mold block

#### Scenario: Invalid mold pull direction or non-enclosing mold block refuses atomically

- **WHEN** a caller invokes `doc.mold_split` with a zero pull direction, non-solid target, or undersized mold block that does not enclose the part
- **THEN** the command returns `CommandError::Refused` explaining the geometric violation without modifying document revision

### Requirement: Piping and Wire Routing commands persist over Sketch3D and answer read-only routing BOM and clash checks

The Document Program SHALL persist `doc.create_pipe_route`, `doc.create_wire_harness`, and `doc.add_routing_fitting` referencing `Sketch3D` IDs in `.cadio` with deterministic replay and atomic undo/redo. Read-only `observe.routing_bom` SHALL return exact pipe-spool lengths, fitting counts, wire cut lists, bundle diameters, and clash/bend verification results without mutating document revision.

#### Scenario: Sketch3D-driven pipe spool and wire harness replay bit-identically and answer observe.routing_bom read-only

- **WHEN** a document defines a constrained `Sketch3D`, creates a pipe route via `doc.create_pipe_route`, places fittings via `doc.add_routing_fitting`, creates a multi-wire harness via `doc.create_wire_harness`, saves to `.cadio`, reloads, and calls `observe.routing_bom`
- **THEN** replayed pipe, fitting, and harness solids match live geometry bit-for-bit, `observe.routing_bom` reports exact spool/wire cut lengths, fitting totals, bundle diameters, and zero clashes/bend violations, and `session.revision()` and undo history remain unchanged

#### Scenario: Routing commands violating min_bend_radius or referencing an unknown Sketch3D refuse atomically

- **WHEN** a caller invokes `doc.create_pipe_route` or `doc.create_wire_harness` against an unknown or disconnected `Sketch3D` or with a corner radius below `min_bend_radius_mm`
- **THEN** the command returns `CommandError::Refused` naming the sketch or offending bend segment and leaves document state unchanged

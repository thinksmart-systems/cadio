# agent-operable-surface Specification

## Purpose
Define what makes Cadio operable by a non-human caller without a second,
degraded code path: introspection, identity, read-only observation, named
controls, transactions, presence and scoped access.

## Requirements

### Requirement: Every command describes itself

Each registered command SHALL declare typed parameters and a typed result, and
the registry SHALL derive its JSON schemas from those types. A command SHALL NOT
be registered without a closed-object parameter schema and a result schema.
Unknown parameter keys SHALL be reported with a suggestion in advisory mode and
refused in strict mode.

#### Scenario: Introspect the whole registry

- **WHEN** the registry is enumerated programmatically
- **THEN** every command reports id, label, placement, shortcut, enablement,
  parameter schema and result schema
- **AND** no command reports a missing, empty or non-closed parameter schema
- **AND** the enumeration is a regression test, not a manual audit

#### Scenario: Reject an unknown parameter

- **WHEN** a call supplies an unknown parameter key
- **THEN** advisory mode runs the call and reports the unknown key with the
  closest known key as a suggestion
- **AND** strict mode refuses the call and leaves the document unchanged

### Requirement: Stable entity identity

Every command that creates or modifies engineering entities SHALL report the
identities it created or affected, in creation order. Identities SHALL be
accepted as parameters by later commands and SHALL NOT be reused after deletion.

#### Scenario: Chain two calls without a query

- **WHEN** a command creates an entity and a second command references the
  identity the first command reported
- **THEN** the second command resolves that identity to the same entity
- **AND** no intervening observation call is required

#### Scenario: Identity survives deletion

- **WHEN** an entity is created, deleted, and another entity is created
- **THEN** the new entity does not reuse the deleted identity
- **AND** only undo may roll the numbering back, together with the document

### Requirement: Read-only observation verbs

The surface SHALL provide observation verbs for document state, interface state
and available controls, and these verbs SHALL NOT change the document, the
selection, the camera, the undo history or the dirty state.

#### Scenario: Observe without side effects

- **WHEN** every observation verb is called in sequence on a document
- **THEN** document revision, undo depth, selection, camera and dirty state are
  identical before and after
- **AND** an observation made while a rebuild is in flight reports the last
  evaluated state rather than blocking

#### Scenario: Handles describe what is clickable now

- **WHEN** the interface is observed
- **THEN** every interactive control that is currently drawn has a stable name
  and a rectangle
- **AND** a control that is hidden, disabled or scrolled out of view is not
  reported as actionable

### Requirement: Named controls instead of pixel driving

Interactive controls SHALL publish stable names that are part of the API, and a
caller SHALL be able to invoke a control by name. Uses of a name in tests and in
automation SHALL refer to the same control.

#### Scenario: Drive the interface by name

- **WHEN** a caller activates a control by its published name
- **THEN** the same action occurs as when a person activates it
- **AND** renaming or moving the control breaks a test rather than silently
  retargeting automation

### Requirement: Transactions with rollback

A single command SHALL be exactly one undo step. A batch of commands SHALL be
one transaction that either completes or leaves the document exactly as it was,
and SHALL report the index and error of the first failing step.

#### Scenario: Batch fails in the middle

- **WHEN** a batch fails at step n and rollback is requested
- **THEN** the document, selection and undo history equal the state before the
  batch
- **AND** the failure reports the step index, the command and its error
- **AND** per-step timings are available without applying the batch twice

### Requirement: Programmatic calls never block on interface

A caller that is not a person SHALL NOT be able to open a dialog, a modal or a
file picker. A command that requires a user decision SHALL report that it needs
input, with the schema of the missing input.

#### Scenario: Headless invocation of an interactive command

- **WHEN** an interactive command is invoked without parameters in a headless
  session
- **THEN** the call reports that user input is required and which parameters are
  missing
- **AND** the document is unchanged and no interface is created

### Requirement: Agent presence and human precedence

While a non-human caller is operating the application, the interface SHALL show
the command being run and its target, and SHALL offer a control that stops the
operation with the guarantee that nothing was applied. A person's concurrent
edit SHALL take precedence: the caller's operation SHALL be re-evaluated against
the edited document and applied after it, or refused with an explicit reason.

#### Scenario: Stop an in-flight operation

- **WHEN** the stop control is used while a command is running
- **THEN** the operation is cancelled and nothing is applied
- **AND** the interface returns to idle and later operations are unaffected

#### Scenario: Human edits during an agent operation

- **WHEN** a person edits the document while a caller's command is in flight
- **THEN** the person's edit is applied first
- **AND** the caller's operation is evaluated against the edited document and
  either lands after it or is refused with a stated reason, never interleaved
- **AND** if the document was replaced, the caller's operation is refused and
  nothing is applied

### Requirement: Scoped access for remote callers

A channel that accepts commands from outside the process SHALL listen on
loopback only, SHALL require a per-launch credential, SHALL bound request size,
and SHALL be disabled by default. Each request SHALL be scoped to an explicit
set of allowed folders, and a request that touches a file outside that set SHALL
be refused before it changes anything.

#### Scenario: Refuse an out-of-scope path

- **WHEN** a request names a file outside its allowed folders
- **THEN** the request is refused with a stated reason and no file is read,
  written or deleted
- **AND** the failure is reported to the caller, not only logged

#### Scenario: Disabled by default

- **WHEN** the application starts with the default configuration
- **THEN** no external channel is listening
- **AND** enabling it is an explicit action whose scope is stated in the
  interface

### Requirement: Replayable session log

Every accepted command SHALL be recorded with its parameters and the identities
it created, in a form that reproduces the document when replayed. The log SHALL
be the same artifact used for regression tests and for reporting a defect.

#### Scenario: Reproduce a defect from the log

- **WHEN** a session log is replayed headlessly from an empty document
- **THEN** the resulting document matches the recorded one
- **AND** the replay does not require a window, a GPU or network access

### Requirement: Command results carry structured diagnostics

Every command whose work the kernel can diagnose SHALL report that diagnosis as structured data in its
result, not only as prose in a refusal: which constraints conflict, which rules ran, which entities a
blend would not touch. Adding these fields SHALL NOT change an existing command's error format or drop a
field an existing caller reads.

#### Scenario: Read a sketch solve's conflicting subset and a heal pass's rules

- **WHEN** an agent calls `sketch.solve` on an inconsistent constraint system, or `doc.heal` on a body
- **THEN** `sketch.solve` answers `conflicting_constraints` as an array of constraint indices with the
  same `status`, `dof`, `rank`, `residual` and `iterations` keys it always answered, and `doc.heal`
  answers `rule_stats` keyed by rule name with `checked`, `fixed` and `remaining`, alongside the counts
  and `closed_after` it always answered
- **AND** `system.commands` declares both keys in the commands' result schemas, so a client reads them
  from the schema rather than from a probe

### Requirement: The command registry covers every command a design source writes

Every command in `cadio_model::commands::NAMES` — the vocabulary a design source states as a statement —
SHALL be registered by the host, so a document a source emits replays through the same registry an agent
calls.

#### Scenario: Replay a design that joins surfaces or fills an N-sided hole

- **WHEN** a design source emits `doc.concatenate_surfaces` or `doc.fill_n_sided` and the host replays
  the document
- **THEN** `system.commands` lists both ids with closed parameter and result schemas, `program::replay`
  builds the sheet body each record describes, and the design-replay coverage table has a case for each,
  so the gate fails if a name in the vocabulary has no case

### Requirement: Refusals name the entity they refused

A refusal that the kernel can attribute to an entity SHALL name that entity's identifier, so a caller can
retry with a different one rather than re-derive which part of the request failed.

#### Scenario: A blend refusal names the edge it would not blend

- **WHEN** `doc.fillet`, `doc.chamfer`, `doc.fillet_tritangent` or `doc.fillet_variable` is refused
- **THEN** the refusal's `message` carries the kernel's own sentence followed by the identifiers of the
  entities the command was asked to blend, while the error's `kind` stays `refused` and the document does
  not move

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

### Requirement: Additive `rebinds` audit output in `observe.brep_scope`

The host SHALL extend `observe.brep_scope` additively with `rebinds` (`RebindRecord` entries:
`consumer_feature`, `target_feature`, `origin_id`, `resolved_ids`, `method`, `category`) backed by
`Session`'s persistent `BRepScope`, preserving all existing `features` and `resolution` fields and
read-only guarantees.

#### Scenario: Observe typed lineage and additive rebind records across edits and rebuilds

- **WHEN** a modeling session applies topology-mutating operators (`shell`, `cut`, `boolean`/`combine`,
  `draft`, `direct`, `heal`, `mirror`, `partition`, or `blend`), edits parameters via `doc.set_params`,
  and an agent calls `observe.brep_scope` with `{}` or `{ "feature": id, "entity_id": origin_id }`
- **THEN** `observe.brep_scope` answers deterministic `features` summaries, additive `rebinds`, and
  typed entity resolution (`lineage`, `signature_fallback`, `direct_identity`, or `unresolved`)
  without changing session revision or undo depth

### Requirement: Parametric re-attachment across `doc.set_params` and refusal on unresolved IDs

Downstream feature selectors (`edge_ids`, `face_ids`, and single-entity selectors) SHALL re-attach
prior entity references deterministically across `doc.set_params` and `program::replay` using typed
`EntityCategory` resolution, while refusing (`CommandError::Refused`) any unknown or explicitly
deleted entity identifier that resolves to `unresolved`.

#### Scenario: Re-attach downstream blend after parametric upstream resize and refuse bogus IDs

- **WHEN** an agent modifies an upstream feature parameter via `doc.set_params` causing fresh entity
  IDs during `program::replay`, or invokes a modeling operator with an unknown/deleted ID such as `999999`
- **THEN** valid downstream references re-attach onto matching-category live entities and record
  `RebindRecord` entries, whereas unknown or explicitly deleted unseeded IDs resolve to `unresolved`
  and fail with `CommandError::Refused`

### Requirement: Typed blend continuity parameter on fillet commands

`doc.fillet` (`FilletParams`) and `doc.fillet_variable` (`FilletVariableParams`) SHALL accept an optional `continuity` parameter typed as `BlendContinuityMode` (`"g1"` default, `"g2"` curvature-continuous), preserving full backwards compatibility with legacy `.cadio` records that omit `continuity` and preserving the `255`-command registry with `doc.partition` `.off_tile()`.

#### Scenario: Dispatch and replay G2 fillet commands with backwards-compatible schemas

- **WHEN** a caller invokes `doc.fillet` or `doc.fillet_variable` with `"continuity": "g2"`
- **THEN** the session dispatches to `cadio_kernel::blend::fillet_edges_g2` or `fillet_edges_variable_with_continuity(..., BlendContinuity::G2Curvature, ...)`, produces a validated body distinct from `G1`, and replays deterministically
- **AND** legacy `.cadio` records omitting `"continuity"` continue to validate and replay identically
- **AND** combining `"continuity": "g2"` with `chordal_width` or `overflow_mode` is refused explicitly at validation time

### Requirement: Native window command equivalence

The native window SHALL run named controls, user clicks, keyboard commands and authenticated window requests against its active Session and existing registry.

#### Scenario: A client edits the visible document

- **WHEN** a client sends an allowed edit with the current revision to an idle listening window
- **THEN** the edit updates that window once and enters the same undo history and journal as the equivalent local command

#### Scenario: A stale request follows a local edit

- **WHEN** a client sends a mutation naming an obsolete revision
- **THEN** the existing refusal is returned without changing the document

# document-program Specification

## Purpose
Define the persisted form of an engineering document: an ordered program of typed
commands with their resolved identities, a derived model report, an identity-level
diff, and a patch that can be reviewed before it is applied.

## Requirements

### Requirement: The document is canonical text

A document SHALL serialise to one canonical, versioned text form containing
document metadata, an ordered program of commands, and a derived model report.
Serialising the same document twice SHALL produce identical bytes.

#### Scenario: Save and reopen

- **WHEN** a document is saved and reopened
- **THEN** the reopened document equals the saved document
- **AND** re-serialising it produces identical bytes

#### Scenario: A reader needs no session

- **WHEN** a person or an agent reads a document file without running the
  application
- **THEN** the file states what the document contains, what it evaluates to, and
  what was refused

### Requirement: The program records intent and resolution

Every program record SHALL name its command, its typed parameters, and the entity
identities its selection resolved to. Session state SHALL NOT be recorded.

#### Scenario: A selection is resolved in the record

- **WHEN** a command selects entities by a filter and succeeds
- **THEN** its record lists the identities of the entities it selected
- **AND** a reader can determine what the command acted on without re-evaluating
  it

#### Scenario: Session actions are not program records

- **WHEN** a camera, selection or preview action is performed
- **THEN** the document is unchanged
- **AND** no program record is created

### Requirement: The model report is derived and stamped

The report SHALL be regenerated from the program on load, SHALL NOT be accepted
from the file, and SHALL be stamped with the kernel version and capability closure
digest that produced it.

#### Scenario: A hand-edited report is discarded

- **WHEN** a file contains a report record that the program does not produce
- **THEN** loading discards it and writes the correct value back

#### Scenario: The producing kernel changed

- **WHEN** a file's stamp does not match the current kernel version or capability
  closure
- **THEN** the report is regenerated
- **AND** any difference from the previous report is reported as a change

### Requirement: Replay reproduces identities

Replaying a program SHALL produce the same entity identities as the load that
saved it, for the same kernel version and capability closure.

#### Scenario: Identity survives a reload

- **WHEN** a document is saved, closed and reopened
- **THEN** the entities referenced by review data keep the same identities
- **AND** a command that addresses them by identity still succeeds

### Requirement: Diff is by identity, not by position

Two documents SHALL be comparable by command and entity identity, reporting
changed parameters, added and removed commands, changed resolutions, recorded
refusals and changed computed values.

#### Scenario: One parameter changes

- **WHEN** one parameter of one command changes
- **THEN** the diff reports exactly one parameter change naming the command, the
  key, and both values

#### Scenario: A rebuild resolves differently

- **WHEN** a rebuild resolves a command's selection to a different entity set
- **THEN** the diff reports one resolution change naming both sets
- **AND** the change is not reported as an added and a removed command

### Requirement: A patch is reviewable and atomic

An agent-initiated change SHALL be delivered as a patch containing the whole new
document text and an identity-level change list, bound to the digest it was
computed from. Applying SHALL be atomic, version-checked and idempotent.

#### Scenario: The base does not match

- **WHEN** a patch computed from one digest is applied to a document with a
  different digest
- **THEN** the application is refused and both digests are reported
- **AND** the document is unchanged

#### Scenario: A patch is applied twice

- **WHEN** the same patch is applied twice in succession
- **THEN** the document reflects one change
- **AND** no duplicate command is created

#### Scenario: A patch contains a refused capability

- **WHEN** a patch's program includes a command that the kernel refuses
- **THEN** the whole patch is refused
- **AND** the document is unchanged

### Requirement: Loading refuses what it cannot understand

Loading SHALL refuse an unknown schema version, an unknown command, parameters
that violate a command's schema, and a resolved identity that does not exist,
reporting the location of each.

#### Scenario: A document from a newer schema

- **WHEN** a file declares a schema version the reader does not implement
- **THEN** loading is refused with the declared and supported versions
- **AND** no partial document is produced

### Requirement: The declarative text is a source, not a log

The shell SHALL present the document's declarative text beside the model, and
running it SHALL rebuild the document from that text rather than append to the
existing one. Re-running the same text twice SHALL leave the same document.

#### Scenario: Run text twice

- **WHEN** a person runs the same program text twice
- **THEN** the document contains one body per statement, not two
- **AND** the resulting document equals the one produced by the first run

#### Scenario: A bad statement names its line

- **WHEN** a statement in the text is unknown, malformed or refused
- **THEN** the answer names the line number and the reason
- **AND** the document keeps the state it had before the run

### Requirement: A run reports identity drift

A run SHALL record what entity each line produced or changed, and SHALL report a
statement whose target differs from the previous run as a retarget.

#### Scenario: An inserted line moves what a later line addresses

- **WHEN** a body is inserted above a statement that addresses a body by identity
- **THEN** the run reports the line, the identity it addressed before, and the
  identity it addresses now
- **AND** the interface shows that report as a visible change, not a silent edit

#### Scenario: The same identity now names another kind of feature

- **WHEN** a statement addresses an identity that a later run resolves to a
  feature built by a different command
- **THEN** the run reports the identity and both kinds
- **AND** every program record names the entity it acted on, resolved at call
  time, so a reader can tell what a command edited without re-evaluating it

### Requirement: First-class document parameters and bindings with byte-identical empty serialization

`Document` SHALL hold `parameters` (`! param <name> = <expr>`) and `bindings` (`! bind <target> = <expr>`) serialized in sorted canonical order ONLY when non-empty. Documents with empty `parameters` and `bindings` SHALL yield byte-identical `to_text()` and `digest()` output to baseline Schema 2 documents.

#### Scenario: Save and round-trip a document with parameters and bindings

- **WHEN** a document defines `! param` and `! bind` entries and is serialized via `to_text()` and parsed via `Document::parse`
- **THEN** `to_text()` emits sorted `! param <name> = <expr>` and `! bind <target> = <expr>` directives under `# cadio-document 2`
- **AND** re-serialising the parsed document produces identical bytes and an identical `digest()`

#### Scenario: Empty parameters and bindings preserve byte-identical Schema 2 output

- **WHEN** a document has empty `parameters` and `bindings`
- **THEN** `to_text()` emits zero `! param` or `! bind` lines
- **AND** `to_text()` and `digest()` are byte-identical to pre-parameter Schema 2 documents

#### Scenario: Malformed parameter or binding directives refuse on load

- **WHEN** `Document::parse` encounters an invalid parameter identifier, empty expression, or malformed `! param` / `! bind` syntax
- **THEN** loading fails with a structured `DocumentError` naming the line without producing a partial document

### Requirement: Topological cycle-checked mathematical expression evaluation

Document parameters SHALL evaluate via a pure-Rust deterministic parser supporting `+`, `-`, `*`, `/`, unary `-`, parentheses, `pi`, and `abs`, `min`, `max`, `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `floor`, `ceil`, `round`, `pow`, `to_rad`, and `to_deg` in topological order, refusing cycles and math errors by name.

#### Scenario: Evaluate chained parameters with operator precedence and functions

- **WHEN** parameters reference earlier or later parameters using arithmetic precedence, unary `-`, parentheses, `pi`, and supported math functions
- **THEN** `evaluate_parameters` sorts dependencies topologically and returns deterministic finite `f64` values for every parameter

#### Scenario: Cycles, unknown identifiers, and invalid math refuse cleanly

- **WHEN** a parameter expression contains a self-reference, dependency cycle, unknown identifier, unknown function, wrong arity, division by zero, or non-finite result
- **THEN** evaluation returns a named `ExpressionError` identifying the failure without panicking

### Requirement: Binding resolution applies finite scalars before kernel evaluation

Before kernel evaluation, `Document` SHALL evaluate each `! bind <target> = <expr>` against evaluated parameters and apply the finite `f64` scalar to the addressed `Record` field or nested element in `program`, refusing unknown records or invalid paths without partial mutation.

#### Scenario: Resolve bindings onto top-level and nested record fields

- **WHEN** `resolve_bindings` runs on bindings targeting top-level fields (`h1.width`) and nested constraint or point array fields (`h2.constraints[2].value`)
- **THEN** each target record's parameter JSON updates to the evaluated finite `f64` scalar before kernel evaluation

#### Scenario: Unknown binding targets or non-finite values refuse cleanly

- **WHEN** a binding references an unknown record id, missing field, out-of-bounds array index, or an expression evaluating to `NaN` or `inf`
- **THEN** `resolve_bindings` returns `ExpressionError` and leaves the document's program unchanged

### Requirement: Assembly mate commands with MateKind and TopologyAnchor frames

The program SHALL support `doc.mate`, `doc.remove_mate`, and `doc.set_mate_value` commands carrying `MateKind` (`coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, `slider`) and `TopologyAnchor` semantic frame references, persisting canonically across save and reload.

#### Scenario: Persist and replay assembly mate commands cleanly

- **WHEN** a document records `doc.mate` with parent and child `TopologyAnchor` references, updates its value via `doc.set_mate_value`, or removes it via `doc.remove_mate`
- **THEN** canonical serialization and reload replay the exact mate records and identities
- **AND** documents without mates preserve byte-identical Schema 2 output

#### Scenario: Refuse unknown occurrences, missing anchors, or invalid mate values

- **WHEN** `doc.mate` or `doc.set_mate_value` names an unknown occurrence, unresolvable `TopologyAnchor`, non-finite scalar, or scalar on a non-scalar `MateKind`
- **THEN** the command refuses by name without mutating the document or existing placements

### Requirement: Closed-form deterministic mate tree solver and cycle refusal

`solve_mate_tree` SHALL traverse the mate forest topologically from root occurrences, computing each child `OccurrencePlacement` transform in closed form from its parent frame, and SHALL refuse cycles with `MateError::Cycle` and multi-parent conflicts without partial mutation.

#### Scenario: Solve parent-child mate chains deterministically into OccurrencePlacement

- **WHEN** `solve_mate_tree` evaluates a valid parent-child mate tree across `coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, and `slider`
- **THEN** every child `OccurrencePlacement` is computed in closed form identically across repeated runs
- **AND** root placements compose down the entire subtree

#### Scenario: Refuse cyclic or multi-parent mate graphs before mutating placements

- **WHEN** adding or evaluating a mate introduces a self-loop, a cycle (`A -> B -> A`), or a second parent on an already-mated child
- **THEN** `solve_mate_tree` returns `MateError::Cycle` (or the multi-parent refusal) naming the offending edge
- **AND** all existing `OccurrencePlacement` transforms stay untouched

### Requirement: Automatic downstream re-alignment and single-joint DOF state

Changing an upstream dimension, parameter, or parent placement SHALL automatically re-evaluate `solve_mate_tree` to re-align mated children, while `Revolute` (angle) and `Slider` (offset) mates SHALL track single-joint DOF state updated by `doc.set_mate_value`.

#### Scenario: Upstream parameter or dimension edit re-aligns mated child occurrences

- **WHEN** an upstream part's dimension, bound parameter, or parent occurrence placement changes
- **THEN** `solve_mate_tree` re-evaluates automatically from updated `TopologyAnchor` frames
- **AND** downstream child `OccurrencePlacement` transforms update to preserve the mate constraint

#### Scenario: Revolute angle and Slider offset update single-joint DOF state

- **WHEN** `doc.set_mate_value` updates a `Revolute` mate's angle in degrees or a `Slider` mate's axial offset in document length units
- **THEN** the mate's stored DOF state updates and `solve_mate_tree` rotates or translates the child subtree along the joint axis in closed form

### Requirement: Canonical mirror and assembly pattern program records

The Document Program SHALL support `doc.mirror`, `doc.pattern_linear`, and `doc.pattern_circular` commands using closed `#[serde(deny_unknown_fields)]` schemas, replaying deterministically across save/reload, `doc.compare`, and `doc.patch` while expanding patterned occurrences into BOM counts without duplicating solid geometry.

#### Scenario: Replay mirror and assembly pattern records deterministically

- **WHEN** a Document Program contains `doc.mirror`, `doc.pattern_linear`, or `doc.pattern_circular` records and is saved, parsed, replayed, and compared
- **THEN** canonical text round-trips identically, replay produces deterministic body/occurrence identities and BOM quantities without duplicating solid bodies, and unknown fields or invalid targets refuse cleanly by line

### Requirement: Canonical .cadio configuration directives with byte-identical empty serialization

`Document` SHALL persist named SKU configurations (`! config <name> ...`) and the active configuration (`! active_config <name>`) in canonical sorted order under `# cadio-document 2` ONLY when non-empty; documents with no configurations SHALL yield byte-identical `to_text()` and `digest()` output to baseline Schema 2 documents.

#### Scenario: Save, parse, and replay a document with ! config and ! active_config directives

- **WHEN** a document defines one or more `! config <name> ...` entries and optional `! active_config <name>`, and is serialized via `to_text()`, parsed via `Document::parse`, and replayed
- **THEN** `to_text()` emits sorted canonical `! config` and `! active_config` directives, re-serializing produces identical bytes and `digest()`, and evaluation applies the active configuration's parameter overrides deterministically

#### Scenario: Empty configurations preserve byte-identical Schema 2 output and malformed directives refuse

- **WHEN** a document has no configurations, or `Document::parse` encounters a malformed `! config` / `! active_config` directive or unknown active configuration name
- **THEN** documents with no configurations emit zero configuration directives with byte-identical `to_text()` and `digest()`, while malformed directives refuse with a structured `DocumentError` naming the line without producing a partial document

### Requirement: Persistent geometric signature anchors in `.cadio` documents

A `Document` (`SCHEMA = 2`) SHALL support optional `SignatureAnchor` entries serialized as
`! anchor <feature_id> <entity_id> <canonical_json>` lines sorted by `(feature_id, entity_id)`
only when non-empty. Documents with empty `anchors` SHALL produce byte-identical `to_text()` output
and SHA-256 `digest()` values. `Document::parse()` SHALL strictly validate anchor feature IDs,
`u64` entity IDs, JSON structure, `AnchorKind` values, and uniqueness of `(feature_id, entity_id)`.

#### Scenario: Empty anchors preserve byte-identical canonical text and digest

- **WHEN** a `Document` with empty `anchors` is serialized with `to_text()` and hashed with `digest()`
- **THEN** no `! anchor` lines are emitted
- **AND** the output bytes and SHA-256 digest match legacy `SCHEMA = 2` documents identically

#### Scenario: Malformed or duplicate signature anchors are refused on parse

- **WHEN** `Document::parse()` reads a `! anchor` line with an invalid feature ID, non-`u64` entity ID,
  unknown JSON field, invalid `kind`, or duplicate `(feature_id, entity_id)` pair
- **THEN** parsing fails with `DocumentError` naming the offending line

#### Scenario: Hand-edited `.cadio` document re-attaches via persisted signature anchors

- **WHEN** `program::save` writes `! anchor` lines for record-referenced entity IDs, the `.cadio`
  text is externally edited so upstream entity IDs shift, and `program::replay` loads the edited text
- **THEN** `BRepScope` is seeded from the persisted anchors
- **AND** downstream modeling selectors re-attach via `signature_fallback` with auditable `RebindRecord`s
- **AND** unanchored bogus entity IDs still refuse cleanly as `unresolved`

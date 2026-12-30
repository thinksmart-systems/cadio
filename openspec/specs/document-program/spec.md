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

### Requirement: Profile vertices driven by projected B-Rep endpoints

A profile SHALL record the preceding source feature, persistent edge identity, and any outline vertices driven by its projected endpoints. Editing the source's dimensions, placement, or solid geometry SHALL rebuild dependent profiles atomically.

#### Scenario: Rebuild and reopen a linked outline

- **WHEN** a profile uses the endpoints of an upstream edge and a parameter edit changes that edge's length
- **THEN** the evaluated outline and extruded body follow the new endpoints
- **AND** saving and reopening preserves the result and the association

#### Scenario: Edit a projection through history and derived geometry

- **WHEN** a source is edited while a dependent sketch is past the rollback bar, or a sketch projects an occurrence or mirrored body derived from that source
- **THEN** the dependent outline follows the evaluated source geometry when shown
- **AND** a failed dependent rebuild leaves the edited source and the affected sketches unchanged

#### Scenario: Editing solid geometry that drives an outline

- **WHEN** a body edit changes an edge that drives a profile
- **THEN** the profile follows the current edge when it has a unique successor
- **AND** an edit that removes the reference or makes it ambiguous is refused before changing either body

### Requirement: Signed partial revolutions in the document program

The public revolve command and Rust DSL SHALL pass signed sweep angles to the kernel's capped revolution operation. Parameter edits and document replay SHALL use the recorded angle.

#### Scenario: Export an edited partial revolution after reopen

- **WHEN** a user creates a 90 degree revolution and edits it to a negative half-turn before saving
- **THEN** both the original and reopened edited bodies export as closed STEP solids with the corresponding analytic volumes

### Requirement: Authored engineering drawings persist in the document program

The document program SHALL preserve named drawing sheets, view specifications, annotations and title block fields. Reopened associative annotations SHALL resolve against the reconstructed model.

#### Scenario: Reopen and edit a drawing with an associative diameter

- **WHEN** a document with an authored drawing, two views, a title block and an associative bore diameter is saved and opened in a fresh session
- **THEN** the reopened sheet exports identical SVG geometry and annotation text
- **AND** changing the model bore updates the exported diameter while preserving the drawing

### Requirement: Rebuild edited cut results without retargeting the edit

When an operand changes, a subtraction SHALL replay ordered planar offsets and moves on uniquely identifiable trims of the stock. The stock face must retain its identity and unique local outward direction. The result must have one matching oriented plane at the expected position after preceding edits. Untracked changes and ambiguous or missing targets SHALL prevent destructive rebuilds.

#### Scenario: A through hole changes the face order

- **WHEN** a plate cap is offset and moved, then the cutter enters the plate
- **THEN** the rebuilt plate contains the hole and both cap changes
- **AND** resizing the stock after a save and reopen applies each edit once

#### Scenario: A cut separates the edited cap into two pieces

- **WHEN** changing the stock dimensions or tool placement splits the edited cap
- **THEN** rebuilding refuses with the source face in the diagnostic
- **AND** the operands, result, revision and undo history are unchanged

#### Scenario: A named parameter moves the tool before the direct edit replays

- **WHEN** a parameter binding changes the original placement of the tool
- **THEN** the document SHALL resolve the recorded stock face against the new cut before dispatching the edit
- **AND** opening the resulting document produces the same trimmed face and volume

### Requirement: An unavailable measurement propagates through totals

Import SHALL retain supported geometry and placements when the kernel refuses a mass measurement. Affected features and bill rows SHALL report the reason. An assembly or document total SHALL be null if a contributing measurement is unavailable and identify the affected features. Volume deltas SHALL require both operands.

#### Scenario: A measurable plate and a swept part share a document

- **WHEN** the integral for the swept part is unsupported
- **THEN** the plate retains its measurements, both quantities remain available and the document reports no partial volume

### Requirement: Bore wall edits follow their cutting cylinder

The document SHALL keep an offset or translation of a uniquely identified bore wall relative to the single cutter through upstream changes and replay.

#### Scenario: Moving and resizing the cutter
- **WHEN** a hole is narrowed and moved directly, the cutter moves, its bound radius changes and the saved document reopens
- **THEN** the resulting hole uses the updated cutter axis and radius with both edits applied once in order

#### Scenario: A radius change would close the bore
- **WHEN** an upstream radius no longer leaves a positive hole after the offset
- **THEN** the edit is refused without replacing the document or consuming an undo step

### Requirement: Inferred drawing diameters identify one round feature

An implicit diameter SHALL use one unambiguous full circular edge or the rims of one cylindrical wall. Partial arcs and competing walls SHALL NOT win by storage order.

#### Scenario: An installation hole on a rounded plate
- **WHEN** a single hole is dimensioned without an explicit edge, reopened and resized
- **THEN** the exported diameter follows the hole independently of the corner radius

#### Scenario: Two equal holes
- **WHEN** two cylinders offer candidate diameters
- **THEN** the command asks for an explicit edge without mutating the drawing or consuming undo

### Requirement: Edits made after drilling participate in the plate recipe

A drilled plate SHALL retain planar displacements, bore offsets, bore translations and vertical rounds after resizing and reopening.

#### Scenario: An upstream change collapses the edited hole
- **WHEN** an inward wall offset would reduce the requested radius to zero
- **THEN** the command is refused with no change to the model or undo depth
- **AND** a valid resize and subsequent export preserve the edited hole and plate

### Requirement: A selected entity must have one successor

A persisted face or edge selection SHALL NOT choose by identifier order or expand silently when it names multiple successors. A tie in the best geometry matches SHALL NOT choose an arbitrary winner.

#### Scenario: An operation splits a plate
- **WHEN** a slot severs the selected top face and a push references its original identifier
- **THEN** the push is refused without modifying geometry, records, selection history or undo depth
- **AND** selecting a specific surviving face can still edit that half

### Requirement: Direct edits on rectangular plates survive dimension changes

The document SHALL retain the displacement of each edited side or cap in its sketch frame and regenerate vertical rounds from the displaced rectangle.

#### Scenario: A plate is resized after pushing a side
- **WHEN** a rounded plate is pushed, resized, saved and reopened and its radius changes
- **THEN** the changed dimensions, displacements and tangent corners all determine the exported solid

#### Scenario: Adjacent rounds no longer fit
- **WHEN** an upstream width change would make rounded corners overlap after a push
- **THEN** the document and undo history remain unchanged

#### Scenario: Through features on an oriented plate
- **WHEN** drilling through an axis-aligned plate drawn on a different sketch plane
- **THEN** the hole runs along Z and retained corner rounds follow their original sketch indices and sweep axis
- **AND** drilling or adding a rod to a non-axis-aligned box is refused without replacing the stock by its bounding box

### Requirement: Regenerated rounds retain unique references

A support edit SHALL keep the identities of a regenerated round and its boundary cells when their incident faces uniquely determine them. Ambiguous regeneration SHALL be refused.

#### Scenario: An annotated mount is resized
- **WHEN** a side push regenerates two equal rounds on a plate with a projected tangent and an annotated occurrence
- **THEN** the annotation remains on the selected end arc and the projection follows the displaced tangent
- **AND** undo, redo, reopening and changing the plate width preserve these associations

#### Scenario: Multiple arcs have indistinguishable incidence
- **WHEN** a regenerated round has two rims with the same incident faces
- **THEN** the edit is refused before publishing a new body

### Requirement: A chamfer on rectangular stock participates in rebuild

A change to the stock dimensions SHALL reapply the stated bevel on the generating edges after earlier face displacements.

#### Scenario: An edge bevel outgrows its support
- **WHEN** a proposed stock size cannot keep the chamfer
- **THEN** the resize is refused without changing geometry or undo history
- **AND** a valid size change after reopening keeps the bevel on the original edge

### Requirement: Parallel plane replacements remain anchored

A rectangular plate or a cut with a unique stock plane SHALL retain the replacement plane in the edited body frame through dimension changes and document replay.

#### Scenario: An offset follows the replacement
- **WHEN** a cap is replaced by a parallel plane and offset again before resizing
- **THEN** the resulting height is measured from the replacement plane
- **AND** a rebuild that moves the opposite cap past it is refused without changing the document

#### Scenario: A prior edit changed the stock shape
- **WHEN** a tilted cap is followed by a parallel side replacement
- **THEN** the new side intersects the tilted cap on the current body
- **AND** a stock resize that cannot reproduce the tilt leaves the document unchanged

### Requirement: Persistent Boolean operands

A successful Boolean creation SHALL record the resolved operands in order. Journalled cuts SHALL retain the cut command and combination tiles SHALL record their canonical Boolean operation.

#### Scenario: Replaying a selection in a fresh session

- **WHEN** a user selects a plate and a placed cutter, runs Cut with no explicit operands, saves and reopens the document
- **THEN** the reopened part has the same cut at the same position without selecting either body again

### Requirement: Undo starts with a recorded edit

Opening or recovering a saved document SHALL create no undo or redo actions from the evaluation of its records.

#### Scenario: Undo on a reopened assembly component
- **WHEN** a user opens or recovers a plate with a placed cut and requests undo before editing
- **THEN** the command is refused and the model and program remain intact
- **AND** the first placement change can be undone in one step
- **AND** saving after that undo retains the original program

### Requirement: Linked files retain their resolution context
A rebuild SHALL resolve relative components from the owning document folder within its project boundary. Failed evaluation SHALL leave the active document and undo stack unchanged.

#### Scenario: Resize a plate in a linked assembly
- **WHEN** a saved plate with a linked motor is opened, resized and rebuilt on a worker
- **THEN** the motor stays at its recorded position and keeps the same geometry
- **AND** a missing component prevents committing a further resize

### Requirement: Evaluated product totals

The inspector and observe.report SHALL measure independent bodies and placed leaf parts with their evaluated quantities. A feature consumed by a Boolean and a definition represented by its instances SHALL contribute no additional copy.

#### Scenario: A nested occurrence is hidden and then suppressed
- **WHEN** an assembly of two pairs and an independent fifth part is measured and exported
- **THEN** the report and STEP contain five parts with equal aggregate volume
- **AND** hiding the pairs leaves the report unchanged
- **AND** suppressing their parent leaves only the fifth part in the report

### Requirement: Reuse independent local geometry

A parameter rebuild SHALL reuse live, cached primitive geometry when its complete construction inputs match. A recipe referencing external geometry SHALL be evaluated against the current document.

#### Scenario: Resize the motor bore
- **WHEN** the bore diameter changes twice after reopening the assembly
- **THEN** the plate and unrelated slot retain their local bodies
- **AND** the tool and cut reflect each diameter
- **AND** a refused diameter leaves the previous edit undoable

#### Scenario: Move a construction plane
- **WHEN** a named datum changes offset while the plate recipe is unchanged
- **THEN** the exported plate follows the updated plane

### Requirement: Ordered multi-feature creation

A command that creates multiple features SHALL record all their IDs in creation order. Replay SHALL validate this order even when command recording is disabled.

#### Scenario: A pattern with two-digit IDs
- **WHEN** a linear pattern of twelve occurrences is saved and replayed
- **THEN** all twelve IDs retain their original order
- **AND** a saved list with the first and last IDs exchanged fails identity validation

### Requirement: Replay outcomes and public responses

Internal replay SHALL run the same typed commands and enforce validation and identity without requiring a serialized response. Public calls SHALL return the complete response even when command recording is disabled.

#### Scenario: Call after replay
- **WHEN** a caller creates a second slot in a replayed session
- **THEN** the command reports the new identity and the same measurements as the original slot
- **AND** invalid dimensions still fail without adding a feature

### Requirement: Declared variant inputs

A configuration SHALL override only declared parameters. Evaluating any row SHALL require a valid base parameter graph. The description belongs to that row and SHALL survive document and background replay.

#### Scenario: Invalid override
- **WHEN** an inactive row overrides an unknown parameter or a user deletes an input still overridden by a row
- **THEN** the operation identifies the configuration and refuses without changing history

#### Scenario: Masked cycle
- **WHEN** a base expression references itself while the selected row supplies a constant
- **THEN** the edit fails and undo still returns to the base plate

#### Scenario: Labelled plate
- **WHEN** a row with a quoted multiline description is resized, saved, reopened and rebuilt
- **THEN** the description, selection and evaluated volume agree

### Requirement: Circular patterns rotate the evaluated seed once

A circular pattern SHALL preserve its seed at the first position and rotate each subsequent copy about the requested axis. An instance used as the seed SHALL contribute its placement once through replay and STEP export.

#### Scenario: Rotate a placed part around an offset axis
- **WHEN** a 30-degree seed at X = 40 mm is patterned four times around a Z axis through X = 10 mm
- **THEN** the four centres remain on the 30 mm circle and rotate in quarter turns, for either a placed body or an occurrence, including after saving and reopening

### Requirement: Linear patterns keep the evaluated seed pose

A linear pattern SHALL add the starting offset and spacing in world coordinates to the seed position and preserve its orientation.

#### Scenario: Translate a rotated part
- **WHEN** a seed at X = 40 mm rotated 30 degrees is repeated along Y with an initial offset of (5, -2, 0) mm
- **THEN** the first copy is at (45, -2, 0) mm and each copy retains the 30 degree rotation, whether the seed is a placed body or an instance

### Requirement: Linked variant selection

A component link SHALL evaluate the requested row without modifying the source document. An unqualified link SHALL follow the saved selection. The bill SHALL identify an explicitly selected source configuration and measure that row.

#### Scenario: Two widths from the same file
- **WHEN** the same plate is placed using its saved configuration and a named wide configuration
- **THEN** reopening, reloading, the bill and STEP output agree on both sizes and positions

#### Scenario: Removal of the second configuration
- **WHEN** the first plate changes and the second row no longer exists
- **THEN** a refused reload leaves the whole assembly, revision and undo history unchanged

### Requirement: Review changes to authored inputs

Document comparison and patch review SHALL name changes to parameter expressions, bindings, configurations and the active row even when the displayed geometry does not change.

#### Scenario: Inactive configuration
- **WHEN** an agent adds an alternative width to the saved product
- **THEN** the plan comparison and the reviewed patch name the new row and show its contents with zero material change

#### Scenario: Same value with a new formula
- **WHEN** a binding or formula changes without moving a face
- **THEN** the comparison preserves the old and new expressions

### Requirement: Measure the placed product during review

Review SHALL measure the same active product as the engineering report, including each placement multiplicity and excluding its extra definition.

#### Scenario: Resize a repeated plate
- **WHEN** the width of a plate placed six times changes
- **THEN** review reports the volume change of six plates and counts their faces and edges exactly once per instance

### Requirement: Use document replay for standalone programs and plans

The CLI SHALL replay both standalone documents and plan bases through the document evaluator. The report SHALL retain per-record results, the original base digest and resolved editable dimensions.

#### Scenario: Stale stored size
- **WHEN** a saved value differs from the active configuration
- **THEN** a standalone run and a plan use the selected size

#### Scenario: Misspelled binding
- **WHEN** a binding names an absent field
- **THEN** both paths refuse before reporting a valid patch

### Requirement: Resolve the reviewed product in its own directory

The runner SHALL use the input file location for standalone and plan base replay. Proposal replay, preview and application SHALL resolve links from the proposal location. A missing component SHALL prevent a successful review.

#### Scenario: Review a linked product
- **WHEN** a CLI plan runs outside the directory of a linked assembly and its proposal is written alongside the base
- **THEN** the standalone run, plan, review and application measure the same plate

#### Scenario: Remove a component
- **WHEN** the linked plate disappears
- **THEN** the review fails before changing the open document

### Requirement: Patch history restores document ownership

Undo and redo across an accepted patch SHALL restore the corresponding save path and link resolution scope.

#### Scenario: Two folders use the same local filename
- **WHEN** a patch is accepted, undone and redone between two assemblies linking different plates with the same filename
- **THEN** reload and default Save use the restored assembly folder at each step

#### Scenario: A regular edit precedes Save As
- **WHEN** a user undoes an ordinary edit after Save As
- **THEN** the chosen save destination stays active

### Requirement: Patch replay verifies each referenced definition

A reviewed replacement SHALL verify the recorded source and digest at each level of its assembly. A mismatch SHALL refuse the replacement and identify the component.

#### Scenario: A part changed under an unchanged subassembly
- **WHEN** a plate changes on disk between review and acceptance
- **THEN** the original model and history remain intact and the refusal names the changed plate

#### Scenario: The reviewed version is restored
- **WHEN** the original plate is restored before reapplying
- **THEN** the reviewed assembly can be accepted with its original geometry

### Requirement: A session retains the document ID

The original document ID SHALL travel through editing, evaluation, asynchronous rebuild and save.

#### Scenario: Review a named document
- **WHEN** a plan is produced against a saved mounting plate and the same file is opened
- **THEN** the open session has the same digest and the proposal applies without rewriting its identity

### Requirement: Reviews show changes to placement order and external inputs

A document diff SHALL report changed predecessors among surviving records and the before and after sources of changed links.

#### Scenario: Two placement operations exchange order
- **WHEN** a plate moves from X=80 to X=12 by exchanging two operations
- **THEN** review names the operations with the changed predecessors and undo restores X=80

#### Scenario: A link changes in place
- **WHEN** only the referenced plate version changes
- **THEN** the review identifies the definition, path and changed digest

### Requirement: Apply checks both sides of the review

The command and desktop SHALL apply only a reviewed base and a reviewed proposal. An already applied result SHALL keep the session and its history unchanged.

#### Scenario: The base is saved again
- **WHEN** a reviewed base has since been edited and saved
- **THEN** even explicit discard refuses with both base digests and preserves the local document

#### Scenario: Repeated acceptance
- **WHEN** an identical request follows a successful application
- **THEN** the document, revision and undo depth stay unchanged

#### Scenario: A proposal has a named part or a bound dimension
- **WHEN** the current state already matches the replayed proposal including its document identity
- **THEN** a retry keeps the current history, but substituting a proposal with different recorded inputs is refused even when the geometry is identical

### Requirement: Only recorded commands can appear in the program

A document SHALL refuse an action outside the registry's recorded history before any statement runs.

#### Scenario: A file operation is included in a proposal
- **WHEN** a proposal contains a document save action
- **THEN** review and standalone replay refuse by record and command without writing a file or changing the open document

#### Scenario: Reopen an assembly after committing a drag and refreshing a link
- **WHEN** a designer commits a degree of freedom drag or reloads a changed link and saves the document
- **THEN** the recorded operation replays on open
- **AND** an interactive drag preview cannot be replayed as a committed edit and refreshing an unchanged link preserves the program digest

### Requirement: Three-way engineering merge candidates
The model SHALL reconcile independent edits by stable identity and name conflicts. The caller SHALL replay before writing.

#### Scenario: Independent assignments
- **WHEN** two branches change separate dimensions, retained formula inputs, identifiable arcs or drawing fields
- **THEN** both edits survive in either branch order, relative edits compose and omitted optional constraints persist

#### Scenario: Displaced assignments
- **WHEN** deletion, replacement, a constraint solve or a formula change would hide an edit, including an inactive override
- **THEN** refuse the candidate and name the affected feature, input, joint, operation, drawing field or sketch segment
- **AND** include implicit writes such as reset placement axes and default scales of restated sheets and views

### Requirement: Patch review identifies imported content

A review SHALL bind the base and proposed document to the external content consumed by their imports, including imports reached through subassemblies and configured links. Acceptance SHALL check the reviewed inputs before replacing the session or treating the request as a retry.

#### Scenario: An input is replaced or removed
- **WHEN** a reviewed STEP input changes bytes at the same path or goes missing before acceptance
- **THEN** application refuses and preserves geometry, revision, dirty state and undo and redo history

#### Scenario: Input bytes are restored
- **WHEN** a file is rewritten with the reviewed content and both documents still match the review
- **THEN** the patch applies and repeating it leaves history unchanged

### Requirement: Custom feature instances persist canonically alongside lowered records

A document SHALL persist custom feature instances as canonical `! custom_feature <id> <json>` metadata lines recording the feature's `type_id`, `version`, `display_name`, authored `params`, `member_records`, and `suppressed` state, while keeping the lowered atomic operations as ordinary `+` program records. A document without custom features SHALL serialise identically to documents before this requirement.

#### Scenario: Round-trip without the authoring plugin
- **WHEN** a document containing a custom feature instance is saved and reopened in a session that does not have that custom feature registered
- **THEN** parsing succeeds, canonical re-serialisation produces identical bytes, and replaying the lowered `+` records reproduces the exact geometry

#### Scenario: Malformed or duplicate custom feature metadata is refused
- **WHEN** a document declares two custom feature instances with the same id or invalid JSON payload
- **THEN** `Document::parse` refuses the document with a structured `DocumentError`

### Requirement: Machining retains longitudinal rounds

Through-hole and through-rod commands SHALL retain each selected longitudinal round when its stock edge has one unambiguous descendant. They SHALL reject a lost or ambiguous selection without changing the document.

#### Scenario: Selected corners around a rod

- **WHEN** a user rounds two opposite corners, adds a through rod, resizes the plate and reopens it
- **THEN** the two selected edges remain rounded and the rod extends beyond both stock faces

#### Scenario: A selected edge is split

- **WHEN** the incident supports of a selected edge bound several resulting edges
- **THEN** the operation refuses to guess a fragment

### Requirement: Qualified identity of a signature anchor

The document reader SHALL preserve a signature anchor's full part and assembly identity, including numeric occurrence indices. Two occurrences with the same local name and entity number SHALL remain distinct.

#### Scenario: Saving a replayed assembly

- **WHEN** a user lifts a document, replays the typed source, edits a slider and reopens the saved document
- **THEN** the anchors retain the original qualified identifiers and signatures
- **AND** the fit and mate still address the same placed members

#### Scenario: Malformed qualified reference

- **WHEN** an anchor has an empty path segment, an empty suffix or embedded control characters
- **THEN** the document reader refuses the invalid anchor at its source line

#### Scenario: Source names round trip as document tokens

- **WHEN** a typed design declares names for a part, feature or assembly
- **THEN** each name must form one nonempty path component without whitespace, control characters, slash, empty hash-delimited pieces or the special names `.` and `..`
- **AND** the reader keeps Unicode and named suffixes such as `#constraints` intact

### Requirement: Git writes only replayable merges

The opt-in merge driver SHALL check the saved model and each named configuration through typed replay, replacing the current temporary file only after success.

#### Scenario: Independent edits on one line
- **WHEN** two branches edit different dimensions of a plate
- **THEN** the merged document opens as a single plate with both dimensions

#### Scenario: Conflicting edits
- **WHEN** two branches compete for the same dimension
- **THEN** the driver identifies the target and preserves the current side and all three index stages

#### Scenario: An inactive configuration breaks
- **WHEN** the merged inputs give one inactive configuration an invalid dimension
- **THEN** the driver returns a named conflict without overwriting the current side

#### Scenario: An active configuration changes the evaluated width
- **WHEN** one branch edits the default span and the other selects a configuration with a different span
- **THEN** the selected configuration and edited default both survive and all bound fields are recomputed
- **AND** two different edits to the same default still identify the conflicting parameter

#### Scenario: Every named row supplies its own width
- **WHEN** a selected family has a zero placeholder and every declared row overrides the width
- **THEN** the driver validates the base expressions and all declared rows without building an unselected placeholder model
- **AND** if the saved document has no selection the unconfigured geometry must also replay

#### Scenario: An assembly is outside Git's temporary directory
- **WHEN** a merged assembly refers to a part relative to the document path
- **THEN** the driver resolves the part beside that document
- **AND** a mismatch with the recorded part digest leaves Git's current file intact

### Requirement: A resolved document must build in all declared configurations

Patch review and application SHALL check the saved selection and every other
declared configuration using the same replay as the Git merge driver. Failure
SHALL identify the failing configuration and leave the open document unchanged.

#### Scenario: Manual resolution breaks a smaller plate
- **WHEN** a reviewer proposes a positive default width but a negative width in the inactive small configuration
- **THEN** review and application refuse the proposal and name the failing configuration

#### Scenario: A corrected document arrives after review
- **WHEN** a manual correction changes the candidate after an earlier review
- **THEN** applying with the earlier digest fails and applying after fresh review succeeds in a single undo step

### Requirement: Engineering comments identify the reviewed change

A patch review SHALL accept engineering comments bound to the base and proposal
digests and a changed record with its optional parameter. The review command
and native review panel SHALL present comments on the identified changes.
Comments SHALL leave the engineering document and undo history untouched.

#### Scenario: Two changes to a single record
- **WHEN** a review comment names a changed width on a plate whose height also changed
- **THEN** the comment accompanies the width alone

#### Scenario: Review context expires
- **WHEN** a comment names a different revision, an absent change or a blank message
- **THEN** the review refuses the comments without altering the open document

### Requirement: Machining and inspector edits share recipe identities

Execution and merge SHALL identify effective writes to the same recipe dimension across machining and inspector commands. A merge SHALL refuse an unproven target or an edit hidden by a later write.

#### Scenario: A later assignment hides an implicit edit
- **WHEN** one branch edits a hole or rod radius on the last plate and another overrides that radius through the inspector
- **THEN** both merge orders report a conflict on the plate radius even if the machining step omitted its target

#### Scenario: The edits affect distinct dimensions
- **WHEN** one branch changes the radius and the other changes plate width
- **THEN** both dimensions survive replay on the intended plate

### Requirement: Consistent Boolean boundaries

Interactive execution, design rebuild and replay SHALL evaluate a body Boolean with the same ordered operands and alignment policy through cellular fusion. They SHALL retain the same boundary when a tolerance below linear resolution is specified. An empty intersection SHALL fail without retrying under a different tolerance or modifying the document.

#### Scenario: A tool extends through both caps

- **WHEN** a Boolean combines a plate and a taller tool with and without a tolerance below linear resolution
- **THEN** each operation produces the same topology and volume in both runs
- **AND** the recorded operation reconstructs the same solid on reopen

#### Scenario: Alignment collapses the intersection

- **WHEN** the requested alignment moves two opposing faces into contact and removes all material from the intersection
- **THEN** the command refuses without creating a result or consuming either operand

### Requirement: 3MF export preserves watertight geometry, units, and per-body materials

`cadio-exchange` and the command surface (`doc.export_3mf`, `cadio eval --export-3mf`) SHALL export valid OPC/3MF archives containing document units, placed occurrence meshes, and `<basematerials>` entries derived from per-body material assignments. Export SHALL verify watertight manifold closure and positive enclosed volume, and SHALL refuse open or degenerate bodies by name rather than writing invalid meshes.

#### Scenario: Multi-material assembly exports valid 3MF with preserved volume and materials

- **WHEN** `doc.export_3mf` is invoked on a multi-body assembly with `BrushedAluminum` and `Copper` materials
- **THEN** a valid 3MF ZIP archive is written whose mesh enclosed volume matches the B-Rep mass report within tessellation tolerance and whose `<basematerials>` entries encode each assigned material

#### Scenario: Open sheet body is refused during 3MF export

- **WHEN** `doc.export_3mf` is invoked on a document containing an open non-manifold sheet body
- **THEN** export fails with a named refusal identifying the non-watertight body and writes no corrupt output file

### Requirement: SVG and DXF readers report exactness vs approximation when importing 2D profiles

`cadio-exchange` SHALL import closed 2D line and circular-arc loops from SVG and DXF files into exact `Profile` values without converting analytic arcs into polylines. Any approximated Bezier or spline segment SHALL be reported explicitly with its chord tolerance in the import report, and open or self-crossing loops SHALL be refused by name.

#### Scenario: Closed DXF outline with arcs imports as an exact Profile

- **WHEN** a DXF file containing a closed `LWPOLYLINE` with line and bulge-arc segments is imported
- **THEN** the resulting `Profile` preserves exact line and circular-arc segments, reports zero approximations, and extrudes to closed-form volume

#### Scenario: Open or self-crossing SVG path is refused explicitly

- **WHEN** an SVG file containing an unclosed or self-intersecting path is imported as a solid profile
- **THEN** import refuses the path with a diagnostic naming the defect rather than silently closing or healing it

### Requirement: Weldment cut lists and AWS/ISO weld callouts persist and query deterministically

`cadio-model` and `cadio-app` SHALL persist `WeldCallout` annotations (supporting `AwsA24` and `Iso2553` standards) in `.cadio` documents and expose a deterministic `observe.cut_list` query grouping structural members by profile, cut length, end angles, and material.

#### Scenario: Cut list aggregates identical mitered frame members deterministically

- **WHEN** `observe.cut_list` is invoked on a rectangular frame with two `400 mm` rails and two `300 mm` rails of `25x25x2 mm` square tube mitered at `45°`
- **THEN** `observe.cut_list` returns two deterministic rows with `quantity: 2` each, exact cut lengths (`400.0`, `300.0`), end angles (`45.0°`, `45.0°`), and total stock length `1400.0 mm`

#### Scenario: Weld callouts round-trip through save/open and render in 2D drawings

- **WHEN** a `WeldCallout` (`AwsA24`, `Fillet`, `size_mm: 3.0`, `all_around: true`) is attached to a weldment joint, saved to `.cadio`, reopened, and exported to a 2D `SVG` drawing
- **THEN** the reopened document preserves all callout fields identically and the exported `SVG` contains the corresponding fillet weld symbol annotation

### Requirement: Unified cellular subtraction and seam-safe tangent behavior across Boolean commands

Blind cylindrical pockets via `doc.cut` SHALL succeed uniformly on pristine and previously modified plates, matching `doc.boolean` (`difference`) in validated topology, exact volume, and replay. `doc.cut` SHALL preserve documented non-cylinder, outside, no-removal, side-wall-tangent, and zero-thickness-web refusals without mutating history; `doc.boolean` (`difference`) retains set-difference semantics, and seam-aligned externally tangent unions SHALL succeed consistently.

#### Scenario: Blind cylindrical pocket succeeds through both doc.cut and doc.boolean difference

- **WHEN** an unmodified rectangular plate is subtracted by a partially penetrating vertical cylinder through either `doc.cut` or `doc.boolean` (`operation = "difference"`)
- **THEN** both commands produce a validated closed manifold solid carrying the pocket wall and planar floor with identical exact analytic volume
- **AND** saving and reopening the document replays identical entity lineage, geometry, and STEP export eligibility

#### Scenario: Documented doc.cut refusals preserve history while doc.boolean difference preserves stock

- **WHEN** `doc.cut` is invoked with a non-cylinder tool on a pristine plate, a tool tangent to a side wall, or an outside/air-space tool that removes no material
- **THEN** `doc.cut` refuses with its documented diagnostic and leaves document state, revision, and undo history unchanged
- **AND** `doc.boolean` (`operation = "difference"`) on an outside tool retains set-difference semantics and preserves the stock volume

#### Scenario: Seam-aligned externally tangent union succeeds while zero-thickness tangent cut refuses atomically

- **WHEN** `doc.boolean` (`operation = "union"`) combines two externally tangent cylinders whose periodic seams lie on the tangency line, or `doc.cut` places a cutter tangent to an existing bore leaving a zero-thickness web
- **THEN** the externally tangent union succeeds with summed analytic volume and replays identically without leaking a four-face edge error
- **AND** the zero-thickness tangent cut refuses with a named tangent-contact reason while leaving geometry, program records, revision, and undo depth unchanged

#### Scenario: Continuous double-coped weldment crossbar evaluates and replays deterministically

- **WHEN** a weldment document declares a single continuous round crossbar coped at both ends against two round upright posts and is evaluated, saved, and reopened
- **THEN** evaluation succeeds with zero volumetric interference, a single connected structural component, and one continuous cut-list member entry
- **AND** reopening reproduces identical topology, mass properties, and weld callout associations

### Requirement: Sheet metal features, bend-table observation, and layered flat-pattern DXF export persist and replay deterministically

The Document Program SHALL support `doc.sheet_base_flange`, `doc.sheet_edge_flange`, and `doc.sheet_corner_relief` with deterministic `.cadio` replay and undo/redo, read-only `observe.sheet_metal` bend-table inspection without mutating document revision, and `doc.export_flat_pattern_dxf` emitting 7-bit ASCII DXF R12 (`AC1009`) separated into `OUTER_CUT`, `BEND_UP`, `BEND_DOWN`, `RELIEF_CUT`, and `DIMENSIONS` layers.

#### Scenario: Sheet metal bracket replays identically and answers `observe.sheet_metal` read-only

- **WHEN** a document constructs a `2.0 mm` sheet metal bracket using `doc.sheet_base_flange`, `doc.sheet_edge_flange` (`angle = 90°`, `inside_radius = 3.0 mm`, `k_factor = 0.40`), and `doc.sheet_corner_relief`, saves to `.cadio`, reloads, and calls `observe.sheet_metal`
- **THEN** the replayed 3D solid matches the live solid's volume, face count, and bend table bit-for-bit, `observe.sheet_metal` reports thickness, K-factor, flat bounding dimensions, unfolded area, and every bend row (`bend_id`, `angle_deg`, `inside_radius_mm`, `k_factor`, `bend_allowance_mm`, `bend_deduction_mm`, `direction`), and document revision remains unchanged after `observe.sheet_metal`

#### Scenario: Flat-pattern DXF R12 export writes distinct bend-up, bend-down, relief, and outer-cut layers

- **WHEN** `doc.export_flat_pattern_dxf` exports a validated Z-bracket containing one upward bend, one downward bend, and corner relief cuts
- **THEN** the written DXF R12 (`AC1009`) file contains closed outer perimeter entities on layer `OUTER_CUT`, the upward bend centerline on `BEND_UP`, the downward bend centerline on `BEND_DOWN`, and relief cutout contours on `RELIEF_CUT`, with overall flat span matching closed-form bend allowance math within `1e-3 mm`

#### Scenario: Sheet metal observation or DXF export on non-sheet or unflattenable bodies refuses atomically

- **WHEN** `observe.sheet_metal` or `doc.export_flat_pattern_dxf` targets a solid without valid developable sheet metal topology (such as a sphere, forged prism, or self-intersecting bend) or a path outside allowed output directories
- **THEN** the command returns `CommandError::Refused` naming the entity and reason, leaves document revision intact, and creates no partial DXF file on disk

### Requirement: Associative BOM callout balloons and orthographic break views persist on drawing sheets and export across SVG, PDF, and DXF

`cadio-model::drawing` and drawing commands SHALL persist associative `BomBalloon` annotations and orthographic `BreakViewSpec` intervals on named drawing sheets. Resolved balloons SHALL synchronize item numbers dynamically with `observe.bom`, associative dimensions across breaks SHALL retain true unshortened B-Rep values, and SVG 1.1, Vector PDF 1.4, and DXF R12 exports SHALL render identical balloons, break lines, and dimensions.

#### Scenario: Assembly BOM balloons stay synchronized with `observe.bom` across edits and exports

- **WHEN** an assembly drawing sheet adds associative BOM balloons for three distinct component definitions, exports to SVG, Vector PDF, and DXF, and then adds a fourth component occurrence that shifts canonical BOM ordering
- **THEN** re-resolving and re-exporting the sheet updates every balloon's item number automatically to match the new `observe.bom` table with zero manual balloon edits, and SVG, PDF, and DXF outputs contain the exact matching item numbers and leader lines

#### Scenario: Orthographic break view persists across `.cadio` save/reload and preserves true dimension text across formats

- **WHEN** a drawing sheet attaches a horizontal `Zigzag` break interval removing the middle `360.0 mm` of a `600.0 mm` beam alongside an associative overall length dimension, saves to `.cadio`, reloads, and exports to SVG, PDF, and DXF
- **THEN** all three exported formats draw the shortened beam with crisp break-line geometry and display the exact unshortened B-Rep dimension `"600.00"` (never the shortened paper span)

#### Scenario: Invalid break specifications or dangling balloon targets refuse without mutating the sheet

- **WHEN** a command attempts to attach overlapping or out-of-range break intervals, apply a break to an isometric view, or attach a BOM balloon to a nonexistent or deleted occurrence
- **THEN** the command refuses atomically with `CommandError::Refused` naming the view or occurrence while leaving the drawing sheet and document revision unchanged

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

### Requirement: STEP reader closes TRIMMED_CURVE, COMPOSITE_CURVE, SURFACE_CURVE, and CONVERSION_BASED_UNIT scaling

`cadio-exchange::step` SHALL decode `TRIMMED_CURVE`, `COMPOSITE_CURVE`, `SURFACE_CURVE` (with paired `PCURVE`s), `HYPERBOLA` conics (as exact rational degree-2 NURBS arcs), and `CONVERSION_BASED_UNIT` scaling across parts and assemblies. Disconnected curves, invalid hyperbolas, and bad units SHALL refuse with `StepError::Unsupported`, while out-of-closure entities such as `CLOTHOID` SHALL refuse with `StepError::Unknown`.

#### Scenario: Trimmed, composite, and surface basis curves import accurately with exact bounds

- **WHEN** `read_step_with_report` imports AP214/AP242 STEP payloads using `TRIMMED_CURVE` (including as a `SURFACE_OF_REVOLUTION` or `SURFACE_OF_LINEAR_EXTRUSION` generator), `COMPOSITE_CURVE` multi-segment chains with mixed `.T.`/`.F.` `same_sense`, and `SURFACE_CURVE` entities carrying paired `PCURVE`s
- **THEN** each body imports cleanly without `StepError::Unsupported`, passes `validate()`, matches exact analytical volume/extents within `1e-4` relative error, and retains synchronized `PCurve`s

#### Scenario: Imperial and mixed CONVERSION_BASED_UNIT files scale consistently across geometry and assembly transforms

- **WHEN** `read_step_with_report` or `read_assembly_with_report` imports STEP files declared in `INCH`, `FOOT`, `CENTIMETRE`, or `METRE` via `CONVERSION_BASED_UNIT` / `SI_UNIT` including NURBS control points, circle/torus radii, vector lengths, and `ITEM_DEFINED_TRANSFORMATION` translations
- **THEN** all resulting millimetre coordinates, extents, volumes, and assembly placements agree with exact unit-converted ground truth within `1e-6` relative error

#### Scenario: Bounded HYPERBOLA conic curves import exactly and round-trip through STEP

- **WHEN** `read_step_with_report_as` or `read_assembly_with_report_as` imports STEP parts or assemblies containing 3D `HYPERBOLA` edges (direct `EDGE_CURVE`, `SURFACE_CURVE`, or `TRIMMED_CURVE`) or 2D `PCURVE` `HYPERBOLA`s (including `W05`, `H15`, and `H21`)
- **THEN** each hyperbolic arc converts into an exact rational degree-2 NURBS curve with zero approximation error, passes `validate()` and watertight tessellation, matches OCCT 7.9.3 ground-truth volume within tolerance, projects cleanly through 4-view HLR, and re-exports cleanly for independent OCCT 7.9.3 STEP readback

#### Scenario: Disconnected composite curves or unknown conversion factors refuse explicitly

- **WHEN** a STEP file contains a `COMPOSITE_CURVE` with a gap exceeding tolerance between consecutive segments, a zero/non-finite `CONVERSION_BASED_UNIT` factor, a `HYPERBOLA` with non-positive/non-finite semi-axes or off-curve/unbounded trims, or an out-of-closure entity such as `CLOTHOID`
- **THEN** the STEP reader returns `StepError::Unsupported` (for malformed/degenerate parameters, invalid hyperbolas, or disconnected curves) or `StepError::Unknown` (naming the out-of-closure entity such as `CLOTHOID`) with zero panics

### Requirement: Clean-provenance 100+ dirty-STEP regression corpus gates healing diagnostics and Open CASCADE readback

`cadio-exchange` SHALL maintain a clean-provenance (`docs/provenance.md`), deterministic `>= 105`-case dirty AP214/AP242 STEP regression corpus covering all 10 defect and entity classes. Recoverable cases MUST heal with explicit Check -> Clean diagnostics and pass independent Open CASCADE STEP readback with zero false passes; unrecoverable cases MUST refuse deterministically without panicking.

#### Scenario: 100+ dirty-STEP regression suite executes deterministically with zero panics and explicit healing scorecards

- **WHEN** `cargo test --offline --locked -p cadio-exchange --test step_interop_corpus` and `step_corpus_bench` execute the full `>= 105`-case dirty-STEP corpus across all 10 defect categories
- **THEN** every case completes with zero panics, recoverable cases report exact pre/post Check -> Clean healing metrics and pass `validate()` + watertight tessellation, intentionally unrecoverable negative controls report explicit structured refusals, and two consecutive runs produce identical scorecards

#### Scenario: Healed and secondary-filleted STEP re-exports pass independent Open CASCADE readback

- **WHEN** healed dirty-STEP bodies and secondary-filleted `bored-bspline-cap.step` and `single_solid.step` solids are re-exported via `write_step` and checked by `scripts/check-step-transfer.sh` (Open CASCADE readback)
- **THEN** Open CASCADE reads back every exported file as a valid closed solid whose volume matches Cadio's exact B-Rep volume within `1e-3` relative error with zero false passes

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

### Requirement: Semantic MBD/PMI persists in Document Programs, exports to 2D sheets, and round-trips losslessly through STEP AP242

The Document Program SHALL persist `doc.add_datum_feature` and `doc.add_fcf` in `.cadio` with deterministic replay and atomic undo/redo, expose read-only `observe.pmi_validate` without mutating document revision, render projected semantic PMI in SVG/PDF/DXF drawing sheets, and round-trip all 8 geometric tolerance characteristics, `MMC`/`LMC` modifiers, and datum frames through STEP AP242 (`GEOMETRIC_TOLERANCE` subtypes and `DATUM_FEATURE`/`DATUM_SYSTEM`).

#### Scenario: Semantic PMI round-trips through .cadio replay, 2D SVG/PDF/DXF sheets, and STEP AP242 without semantic loss

- **WHEN** a document defines `DatumFeature`s and `SemanticFeatureControlFrame`s covering all 8 GD&T characteristics with `MMC`/`LMC` modifiers and datum frames, validates them via `observe.pmi_validate`, exports SVG/PDF/DXF drawing sheets and a STEP AP242 file, and reads the STEP AP242 file back
- **THEN** `.cadio` replay reproduces identical PMI anchors and `observe.pmi_validate` verdicts without changing `session.revision()`, SVG/PDF/DXF sheets contain every projected datum and feature control frame, and STEP AP242 readback recovers all 8 tolerance kinds, tolerance values, modifiers, datum precedence, and target associations losslessly

#### Scenario: Invalid PMI command payloads refuse atomically without altering document revision

- **WHEN** a caller invokes `doc.add_fcf` with a non-positive tolerance, invalid datum letter, or unknown anchor ID
- **THEN** the command returns `CommandError::Refused` naming the offending argument while keeping document revision and existing PMI intact

### Requirement: 2D Drawing Import loads DXF R12/R2010 and SVG 1.1 sheets into DrawingSheet with explicit unmapped-entity provenance diagnostics

`cadio-exchange::drawing_import` and `doc.import_drawing` SHALL import existing DXF R12 (`AC1009`), DXF R2010 (`AC1024`), and SVG 1.1 2D engineering drawings into a Cadio `DrawingSheet`, preserving layers, linetypes, 2D geometry, dimensions, callouts, and title-block metadata while emitting a deterministic `DrawingImportReport` recording preserved, approximated, and unmapped entities.

#### Scenario: Existing DXF R12/R2010 and SVG 1.1 engineering drawings import into DrawingSheet with complete provenance counts

- **WHEN** `cadio_exchange::drawing_import` (and `doc.import_drawing`) imports a multi-layer DXF R12/R2010 drawing and an SVG 1.1 drawing containing layers, dashed/center/continuous linetypes, geometry, dimensions, text/leader callouts, title-block metadata, plus one unsupported entity (`3DSOLID` in DXF or `<foreignObject>` in SVG)
- **THEN** the resulting `DrawingSheet` preserves every layer, linetype, dimension, callout, and title-block field deterministically, and `DrawingImportReport` explicitly names the unmapped `3DSOLID` / `<foreignObject>` entity (type, layer, and location) with zero silent drops

#### Scenario: Proprietary DWG or malformed 2D drawing files refuse explicitly by name

- **WHEN** a caller attempts to import a `.dwg` file or a syntactically truncated/malformed DXF or SVG file
- **THEN** `drawing_import` refuses upfront with a typed `DrawingImportError` (`UnsupportedFormat("DWG")` or syntax diagnostic) without mutating document state

### Requirement: Multi-axis CAM toolpaths, deterministic RS-274 G-code export, and read-only modal CAE observations integrate cleanly into Document Programs

The Document Program SHALL persist `doc.generate_toolpath` and support `doc.export_gcode` emitting deterministic ISO 6983 RS-274 G-code, alongside read-only `observe.cam_verify` and read-only `observe.modal_estimate` (always emitting `early_warning_only: true` and `EARLY_WARNING_DISCLAIMER` without mutating document revision).

#### Scenario: Multi-axis CAM setup exports byte-identical RS-274 G-code and read-only observe.modal_estimate leaves revision unchanged

- **WHEN** a document defines `Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, and `Indexed5Axis` toolpaths via `doc.generate_toolpath`, inspects them via `observe.cam_verify`, exports G-code via `doc.export_gcode`, and evaluates a cantilever beam via `observe.modal_estimate`
- **THEN** two consecutive `doc.export_gcode` runs produce byte-identical pure-ASCII ISO 6983 RS-274 G-code containing exact unit/modal/spindle/cycle/indexed-rotary blocks, `observe.cam_verify` reports zero gouges and scallop compliance, and `observe.modal_estimate` returns cantilever frequencies (`<= 3%` error) with `early_warning_only: true` while leaving `session.revision()` and undo history unchanged

#### Scenario: Gouging CAM setups or under-constrained modal requests refuse explicitly without mutating document state

- **WHEN** `doc.generate_toolpath` encounters a gouging or inaccessible cutter, `doc.export_gcode` receives an empty/invalid toolpath, or `observe.modal_estimate` is called on a multi-body assembly without `body_id` or with non-positive density
- **THEN** the command returns `CommandError::Refused` naming the violation while leaving document revision and geometry intact

### Requirement: First-class open-source `.rs` DSL custom feature packages share unified persistence and replay

`cadio-app` SHALL support registering and evaluating readable, zero-compile `.rs` DSL custom feature packages declaring metadata and typed parameter schemas (`id`, `label`, `kind` in `length`/`angle`/`count`/`bool`, `min`, `max`, `default`, `unit`) evaluated via `cadio-design::eval_rust_dsl`, exposing their inspectable source text in `doc.list_custom_features` and lowering outputs into canonical `+` records paired with `! custom_feature <id> <json>` under `# cadio-document 2`.

#### Scenario: Bundled and custom `.rs` DSL packages apply, edit, persist, and replay portably

- **WHEN** the bundled `cadio.dsl/mounting_gusset` package or a dynamically registered `.rs` package (`doc.register_custom_feature`) is applied, edited via `doc.edit_custom_feature`, undone/redone, saved to `# cadio-document 2`, and replayed in a fresh session without the package loaded
- **THEN** repeated evaluations produce deterministic lowered `+` records, verified closed-form B-Rep volumes, and canonical `! custom_feature` metadata
- **AND** `doc.undo`/`doc.redo` revert and reapply edits atomically while portable replay reproduces exact geometry without requiring the authoring `.rs` package

### Requirement: Optional zero-import `.wasm` compute backend enforces strict sandbox isolation

`cadio-app` SHALL provide an optional pure-Rust `.wasm` compute backend (`wasmi`, confined strictly to `cadio-app` and excluded from all core crates) implementing zero-import ABI `cadio_cf_v1` sharing the unified `CustomFeatureSchema` contract, enforcing zero host imports, fuel caps, linear-memory caps, cooperative timeouts, output-size bounds, and closed-schema geometry recipe validation through `cadio-kernel`.

#### Scenario: Sandbox violations and malformed outputs refuse explicitly with zero partial mutation

- **WHEN** a `.wasm` compute module declares any host import, exhausts its fuel cap, exceeds its linear-memory limit, exceeds its execution timeout, reports an unsupported ABI version, returns malformed or out-of-bounds JSON/recipe output, or emits geometry refused by `cadio-kernel`
- **THEN** registration or execution returns an explicit typed refusal naming the violation cause
- **AND** the active document's features, program records, revision, and undo/redo history remain completely unchanged

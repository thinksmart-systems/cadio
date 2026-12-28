# design-source Specification

## Purpose
Define the typed author of the document program: a Rust design source whose features carry
their own identity, whose rules are declared beside the geometry they constrain, whose edits
land on one statement, and whose answers come from evaluation.

## Requirements

### Requirement: A design is a project with a source and a program

A design SHALL be authored as a Rust crate whose source lowers to the document program, and
the project SHALL declare its inputs, its policy and its outputs in a project file. The
document program SHALL remain the persisted form, and the design source SHALL be the authored
form.

#### Scenario: Emit a program from a source

- **WHEN** a project's builder binary runs `emit`
- **THEN** it prints a document program whose records lower from the source's features
- **AND** the program replays to the same identities it was emitted with

#### Scenario: Open a design without its source

- **WHEN** a person opens an emitted program where no Rust toolchain is available
- **THEN** the parts, their parameters and the model report are readable
- **AND** the program states the unit, the kernel version and the tolerance it was built with

#### Scenario: The project file carries policy, not geometry

- **WHEN** a project file is read
- **THEN** it names the unit, the kernel version, the entry points, the check policy and the
  exports
- **AND** changing geometry requires a change to the source

### Requirement: A feature's identity comes from the source

Every feature SHALL carry the identity written in the source, qualified by its part, and that
identity SHALL be the entity identity used by the program, the check output, a refusal and a
patch. The id SHALL be required, SHALL be unique within its part, and SHALL NOT contain the
part separator.

#### Scenario: An insertion leaves identities in place

- **WHEN** a feature statement is added to a part
- **THEN** every other feature keeps its identity
- **AND** the change is reported as the added feature alone

#### Scenario: Two parts share a feature name

- **WHEN** two parts each hold a feature called `shell`
- **THEN** their identities differ by part (`back_cover/shell`, `frame/shell`)
- **AND** a finding about one of them names which part it belongs to

#### Scenario: A feature is written without an id

- **WHEN** a feature statement is written without an id
- **THEN** it does not compile, because `feature` takes the id as its first argument

#### Scenario: Two features of one part share an id

- **WHEN** two features of one part are given the same id
- **THEN** the statement is refused as it runs, and the design is not built
- **AND** the refusal names the line that had the id first and the line that repeats it

#### Scenario: A computed id is reproducible

- **WHEN** a design whose features take computed ids is emitted twice
- **THEN** both runs produce identical bytes
- **AND** each id derives only from the design's own values

#### Scenario: An id is renamed

- **WHEN** a feature's id changes
- **THEN** the change is reported as a removal and an addition
- **AND** the review sees the identity change

### Requirement: A part can state the box it must fit

A rule SHALL be able to state the box a body must fit inside, measured on the mesh the kernel
builds. A body inside the box SHALL pass; one outside SHALL fail naming the axis and the overage.
Every rule's report subject SHALL fit the report's 22-character column, and the reader SHALL slice
that line by characters, because a subject that overflows shifts the entity and the value.

#### Scenario: A part too big for its box fails and says which way

- **WHEN** a pan 80 mm across declares a 70 × 80 × 30 box
- **THEN** the rule fails
- **AND** its value states the measured extent and "10.00 beyond 70.00 on x"

#### Scenario: Widen the box and the same part passes

- **WHEN** the same part declares a 90 × 80 × 30 box
- **THEN** the rule passes

### Requirement: A rule bound may carry the allowance it accepts

A rule whose bound is a length SHALL be able to declare the allowance beside it
(`Rule::min_wall(mm(1.05), mm(0.005))`, Rust's spelling of `1.05 ± 0.005`). A measurement inside
the allowance SHALL pass, one outside it SHALL fail, and the failure SHALL state how short it is
and what the design allowed.

#### Scenario: Just outside the band fails, and says by how much

- **WHEN** a part declares a 1.05 bound with a 0.005 allowance and its wall is 1.04
- **THEN** the finding is a failure whose subject carries the band
- **AND** its value says the wall is 0.01 short of 1.05, beyond the 0.005 allowance

#### Scenario: Inside the band passes

- **WHEN** the same rule meets a wall of 1.047, or one above the bound
- **THEN** the rule passes

### Requirement: A write-back writes one statement

An edit from the window SHALL replace a range of the parsed source and SHALL change exactly
one statement, whatever number of physical lines that statement occupies. A feature authored
inside a loop SHALL be reported at the loop, and the loop SHALL be the edit target.

#### Scenario: Change a value

- **WHEN** a person changes a length in the window
- **THEN** the source changes in the literal that carries it
- **AND** the formatted result differs from the previous file in that statement only

#### Scenario: Add and remove a feature

- **WHEN** a person adds or removes a feature in the window
- **THEN** one statement is added or removed
- **AND** the result parses as Rust

#### Scenario: A feature comes from a loop

- **WHEN** a person selects a feature produced inside a loop
- **THEN** the edit reports the loop's location
- **AND** the remaining statements of the part stay editable

### Requirement: A rule is declared in the design source

A rule SHALL be a value in the design source naming the quantity it constrains, the bound it
must hold and the tolerance the comparison uses. Rules SHALL cover minimum wall, mass bound,
fit and clearance.

#### Scenario: A rule sits beside its geometry

- **WHEN** a reviewer reads a part
- **THEN** each rule is readable beside the geometry it constrains
- **AND** changing a rule's bound is one statement in the diff

#### Scenario: A minimum wall measures between faces

- **WHEN** a minimum wall is measured
- **THEN** the measurement compares faces of the body, and faces that share an edge are not
  compared with one another
- **AND** the rule reports the measured region beside the value

#### Scenario: A fit states its intent

- **WHEN** two faces are declared to fit
- **THEN** the declaration names the faces and the gap they must land in
- **AND** the answer states the measured gap beside the declared one

### Requirement: A check states its provenance and is deterministic

A check SHALL print a header naming the kernel version, the unit and the tolerance, and one
line per finding with its measured value and its outcome. The same source at the same kernel
version and tolerance SHALL print identical bytes. The run SHALL distinguish all findings
passing, a finding failing and the run failing.

#### Scenario: Repeat a check

- **WHEN** the same design is checked twice with the same kernel version and tolerance
- **THEN** both runs print identical bytes

#### Scenario: A rule cannot be answered

- **WHEN** a rule needs a measurement the kernel's closure does not provide
- **THEN** its line is reported as refused with the kernel's words
- **AND** the run's status reflects the check policy

#### Scenario: Findings are ordered

- **WHEN** several rules and fits report at once
- **THEN** findings sort by part, then rule, then entity

### Requirement: A refusal is data the source confirms

A refused feature SHALL be reported with its capability, its entity, its location and the
reason the kernel gave. A source SHALL confirm a refusal it intends to keep, with a reason,
and an unconfirmed refusal SHALL fail the check.

#### Scenario: An unconfirmed refusal fails

- **WHEN** a feature is refused and the source does not confirm it
- **THEN** the check fails
- **AND** the refusal's line names the entity and the kernel's reason

#### Scenario: A confirmation is recorded and visible

- **WHEN** the source confirms a refusal with a reason
- **THEN** the check passes and prints the refusal with its reason
- **AND** a confirmation matching no refusal is reported as stale

### Requirement: A design is checked before it is exported

Export SHALL be reachable only from a design that has been checked, so a file is never
written from a design whose rules were not answered.

#### Scenario: Export after a check

- **WHEN** a checked design is exported
- **THEN** STEP and STL are written from the evaluated model

#### Scenario: Export before a check

- **WHEN** a design has not been checked
- **THEN** the export path is not reachable in the source
- **AND** the compiler reports it where it is attempted

#### Scenario: A mesh that does not close is not written

- **WHEN** a part's mesh has an edge used once, so its triangles do not enclose one solid
- **THEN** the export is refused by name
- **AND** no file is written, not even for the parts that would have closed

### Requirement: A document record carries its source location

Each program record SHALL carry the source location that produced it. The document format
SHALL be version 2, and a reader SHALL accept version 2 and refuse version 1 naming both
versions.

#### Scenario: Locate a record

- **WHEN** a record is read
- **THEN** it names the source file and line that produced it
- **AND** the window can open the source at that statement

#### Scenario: Read an older document

- **WHEN** a version-1 document is opened
- **THEN** it is refused as an unimplemented version
- **AND** the refusal names both the file's version and the version the reader accepts

### Requirement: Units are types and preconditions are states

A length SHALL carry its unit as a type, and the operations that require a precondition SHALL
accept only the state that satisfies it: a closed profile extrudes, a plate is cut, and a
checked design exports.

#### Scenario: Two units do not add

- **WHEN** a length in millimetres is added to a length in inches
- **THEN** the compiler reports it
- **AND** no conversion is applied silently

#### Scenario: An open outline does not extrude

- **WHEN** an extrusion is attempted from an open outline
- **THEN** the compiler reports it
- **AND** closing the outline makes the extrusion expressible

### Requirement: A part states where it sits

A part SHALL state its placement as a translation in the design's unit, and the body the check
measures SHALL be that body where it sits. A gap between two parts SHALL be measured surface to
surface on the placed bodies, and a part that built no body SHALL be reported as refused rather
than as a gap of zero.

#### Scenario: A fit is measured between two placed parts

- **WHEN** two parts are placed 0.80 apart and one declares a fit of 0.80 ± 0.05 against the other
- **THEN** the answer names the pair and the measured gap, and holds

#### Scenario: A part moved out of band fails the same rule

- **WHEN** the placement moves a part so the gap is 0.30
- **THEN** the fit fails with the measured value
- **AND** the export is not written

#### Scenario: Parts that overlap are not a gap of zero

- **WHEN** a part is moved onto another
- **THEN** the pair is reported as interference
- **AND** the answer says how much material they share

### Requirement: A part's body is its features applied in order

A part's body SHALL be built by applying its statements in order: the first body-building
statement gives a body, a boolean combines two of the part's bodies, a fillet rounds a body the
part built, and the check SHALL measure what the last body-building statement leaves. A statement
the kernel refuses SHALL make the part's rules refused, quoting the kernel.

#### Scenario: A plate with a pocket is measured as one solid

- **WHEN** a part declares a plate, a pocket and the boolean between them
- **THEN** the mass and the minimum wall are the composed body's
- **AND** deepening the pocket flips the wall finding

#### Scenario: A refused statement is not skipped

- **WHEN** a fillet follows a boolean, which the kernel rebuilds rather than sweeps
- **THEN** the part's rules are refused
- **AND** the refusal quotes the kernel's sentence and the statement's line

### Requirement: A plate and a cylinder combine

A boolean SHALL combine a plate with one cylinder whose axis is perpendicular to the plate's
caps: a union raises a boss, a removal cuts a pocket, and a tool that passes through both caps is
the through-hole closure. The volume SHALL be the closed form, and a shape outside the closure
SHALL be refused by name.

#### Scenario: A boss adds the cylinder above the plate

- **WHEN** a radius-5 cylinder standing 3 above a 20 × 20 × 4 plate is unioned with it
- **THEN** the volume is 1600 + 75π to 1e-9
- **AND** the mesh closes

#### Scenario: An oblique axis is refused by name

- **WHEN** the cylinder's axis is not the plate's normal
- **THEN** the boolean is refused
- **AND** the refusal says the closure builds a cylinder standing on a face

#### Scenario: Round features compose in order

- **WHEN** a boss is unioned onto a plate and a pocket is then cut from the body that leaves
- **THEN** the volume is the plate plus the boss less the pocket, to 1e-9
- **AND** the mesh closes

#### Scenario: Two features that overlap are refused

- **WHEN** the second feature's circle overlaps the first's
- **THEN** the boolean is refused by name rather than stitched into one rim

#### Scenario: A feature that would split the plate is refused as tangent

- **WHEN** a hole's circle touches two of the plate's walls at once
- **THEN** the boolean is refused as tangent
- **AND** the answer is not a plate in two pieces, which is the one way this closure could be
  asked for a result of two separate solids

### Requirement: A spherical face trimmed by a plane is meshed

The mesher SHALL mesh a spherical face whose single trim loop is a circle about an axis: rings
run from the cap's pole to the trim loop's own samples, so the ring a neighbouring face draws is
the ring the cap ends on. The body's mesh SHALL close, and its volume and area SHALL be the closed
forms to within one part in a thousand. The gap SHALL be a rate, not a constant: it SHALL fall at
least as fast as the inverse of the triangle count.

#### Scenario: A cap two thirds deep is its closed form to a part in a thousand

- **WHEN** a sphere of radius 2 is cut by a plane at one, and the cap is meshed with the disc
  that closes it
- **THEN** the mesh closes
- **AND** the volume is 5 pi / 3 within 1 part in 1000 (measured 5.2336 against 5.2360)
- **AND** the area is the cap's curved area plus the disc's within 1 part in 1000

#### Scenario: A finer mesh closes the gap at the declared rate

- **WHEN** the same cap is meshed at three tolerances
- **THEN** every mesh closes
- **AND** the gap falls at least as fast as the inverse of the triangle count between each pair
- **AND** the finest gap is inside one part in a thousand

#### Scenario: The cap is a patch, not a pile

- **WHEN** the cap's own triangles are counted
- **THEN** every interior edge is walked once each way
- **AND** the trim ring is one closed cycle walked one way only, which is what lets the disc pair
  with it

#### Scenario: A trim through the centre is refused rather than guessed

- **WHEN** the trim ring passes through the sphere's centre
- **THEN** the mesh is refused
- **AND** the refusal says the face could be either half and the loops do not say which

### Requirement: A free-form face with an inner loop is meshed in its parameter domain

A free-form face with an inner loop SHALL be meshed by inverting each loop's samples into the
surface's parameter domain and triangulating the region between the loops there. Each parameter SHALL
be mapped back to the surface, keeping the loop's own sample where it came from a loop, so the chord
the face draws is the chord its neighbour draws.

#### Scenario: A capped slab with a hole closes to its closed form

- **WHEN** a 40 × 40 × 4 slab has free-form caps, each with a 10 × 10 hole
- **THEN** the mesh closes
- **AND** its volume is 6000 and its area 3800, the closed forms, within one per cent

#### Scenario: The trim's own chords are the ones the face draws

- **WHEN** a trimmed cap is meshed
- **THEN** each loop's chords are walked once, in one direction, so the walls that draw the same
  chords meet it

### Requirement: A trim sample off its surface, and a free-form intersection, are answered by name

A trim sample that is not on its own surface SHALL be refused by name. Two free-form surfaces SHALL
be met along a marched curve whose every sample lies on both surfaces within the tolerance asked
for, and a boolean SHALL refuse a sampled curve rather than approximate it.

#### Scenario: A trim sample off its surface is refused by name

- **WHEN** a curve of a trim loop leaves the surface by more than the body's tolerance
- **THEN** the mesher refuses the face, naming the sample that is not on its own surface

#### Scenario: Two free-form surfaces are met along a marched curve

- **WHEN** two free-form surfaces would be intersected
- **THEN** the curve between them is marched, sampled, and answered with every sample on both
  surfaces within the tolerance, closed where the loop closes
- **AND** a boolean that would consume it is refused by name while no cell decomposition trims with
  a sampled curve

### Requirement: A body already built is not built again

A run SHALL answer a statement whose command, parameters and consumed bodies are unchanged from
a cache of built bodies, and SHALL report how many statements it built. A cache entry SHALL be
derived data outside the source, and an unreadable entry SHALL be a miss.

#### Scenario: One edited statement out of a hundred and twenty

- **WHEN** the last statement of a 120-statement program is edited and the project reloads
- **THEN** the run reports one statement built and a hundred and nineteen answered
- **AND** the program and the answer are the ones a cold build gives

#### Scenario: A corrupt entry is not an answer

- **WHEN** a cache entry cannot be parsed
- **THEN** the statement is built again
- **AND** the body is the one a build with no cache produces

#### Scenario: Where a part sits is not part of the key

- **WHEN** a part is moved and nothing else changes
- **THEN** no statement is built again
- **AND** the body comes back placed

### Requirement: A feature opens on a horizontal face

A design SHALL state a profile plane's height along its own normal, and a round feature SHALL open
on any horizontal face of the body — a cap, another feature's top, or another feature's floor —
rather than on a cap alone. A feature's rim SHALL lie inside the face it opens on, a feature SHALL
be a run of walls where it crosses several faces, and a feature that would cross a pocket's floor —
where there is no material — SHALL be refused by name.

#### Scenario: A recess in the top of a boss

- **WHEN** a plate carries a boss and a smaller recess is cut into the boss's top face
- **THEN** the volume is the plate plus the boss less the recess, to 1e-9
- **AND** the mesh closes

#### Scenario: A feature that crosses several faces is one run

- **WHEN** a hole opens on a boss's top and runs out of the plate's bottom
- **THEN** the volume is the plate plus the boss less the cylinder the hole removes, to 1e-9
- **AND** the mesh closes

#### Scenario: A rim that does not fit its face is refused

- **WHEN** a pocket's circle straddles the edge of the face it would open on
- **THEN** the boolean is refused by name
- **AND** the answer says the rim has to be inside the face it opens on

### Requirement: A patch is reviewed before it is applied

A change proposed from outside the window SHALL arrive as a patch: the document text it would
leave, with its identity-level changes. A review SHALL parse and replay that text without applying
it, SHALL name the added, removed and changed entities, and SHALL report a statement that would
resolve to a different entity than the open document's. Applying SHALL replace the open document in
one step or leave it byte for byte as it was, and SHALL change nothing the second time.

#### Scenario: Four clicks reviewed as one patch

- **WHEN** a patch holds four record-level changes made on top of a saved document
- **THEN** the review lists those four, applying it leaves exactly the patched text, and reviewing
  it again finds nothing to change

#### Scenario: A patch written against a document that has moved on

- **WHEN** one of the patch's statements resolves to a different kind of entity than the open
  document's
- **THEN** the review reports the drift and applying it refuses, with the open document unchanged

### Requirement: An assembly states where its parts sit

A design source SHALL place a definition more than once, at stated positions and quantities, and
SHALL declare the gap two definitions must land in. Those statements SHALL lower to
`doc.occurrence` and `doc.fit` records rather than new verbs, and the check SHALL measure each
instance where it is placed. The bill of materials SHALL be counted from those placements.

#### Scenario: One definition placed twice

- **WHEN** an assembly places one definition at two positions
- **THEN** the window shows two instances, each with its own identity, and the bill of materials
  reports that definition with the quantity the source stated

#### Scenario: A fit is answered per instance pair

- **WHEN** the assembly declares a fit between two definitions that are each placed
- **THEN** the check reports one finding per pair of instances, naming both instances and the gap it
  measured, and the finding follows the declaration rather than a value on a part

#### Scenario: Stepping one placement moves one instance

- **WHEN** one occurrence statement's position is edited
- **THEN** that instance moves and the other instances of the same definition stay where they were

### Requirement: A picked face names its number

A window SHALL turn a picked face into the statement it is written in and the number of that
statement the face belongs to, and an edit SHALL be able to replace that number rather than the
first number that reads the same. A face whose statement states no single number SHALL be refused
by name, with the command that built it.

#### Scenario: A face of a composed body names the statement it came from

- **WHEN** a picked face belongs to a part that a boolean built
- **THEN** the answer names the statement whose surface that face lies on, with that statement's
  number, and a face whose surface is a profile's wall is refused naming the command that built it

#### Scenario: The top face of a wall is its `above`

- **WHEN** a face of a box feature whose normal points along +z is picked
- **THEN** the answer names `above`, the source line and the literal on it
- **AND** editing that index changes that number and leaves a twin that reads the same alone

#### Scenario: A profile's face is refused by name

- **WHEN** a face of a body swept from an outline is picked
- **THEN** the answer refuses it
- **AND** the refusal names `doc.create_profile` as the command that built it

#### Scenario: A program the window cannot replay still opens

- **WHEN** a project's program holds a record the window cannot replay
- **THEN** the project opens with its check's answer
- **AND** the answer says the program is not shown in the viewport

### Requirement: A source number can be dragged, and one undo puts it back

The revealed statement's numbers SHALL each be a handle a pointer can drag: a fixed travel SHALL
be one step of that number, the edit SHALL be the one the buttons make, and the finding the number
answers SHALL flip on the reload. `edit.undo` SHALL restore the source file when a source edit is
waiting, and SHALL undo the document when none is.

#### Scenario: A drag steps the wall and the finding flips

- **WHEN** the wall's number is pressed and the pointer moves one step
- **THEN** the source says the stepped value on that statement only
- **AND** the finding the wall answers becomes a pass

#### Scenario: One undo restores the file

- **WHEN** `edit.undo` runs after that drag
- **THEN** the source file is byte-identical to what it was
- **AND** the answer says the source was undone, not the document

### Requirement: A comparison states what its number is worth, and refuses what it cannot see

Comparisons SHALL measure added and removed material separately. A resolved Boolean difference gives its volume, including zero for an empty region. A failed classification SHALL NOT count as an empty region. Sampled answers SHALL state their grid spacing and uncertainty measured against a coarser grid. The comparison SHALL refuse a sample that cannot distinguish different meshes or whose uncertainty reaches the size of the change.

#### Scenario: A small addition with an empty reverse difference

- **WHEN** a 0.1 by 0.1 mm square boss extends 6 mm beyond the two caps of a plate in total
- **THEN** the added volume is 0.06 cubic millimetres and the removed volume is zero
- **AND** reversing the comparison exchanges the two volumes without sampling

#### Scenario: A sampled answer carries its grid and its measured error

- **WHEN** a pair with an unresolved directional difference is measured by sampling
- **THEN** the answer states the resolution and the discrepancy between grids
- **AND** that discrepancy is smaller than the measured change

#### Scenario: A change finer than a cell is refused, not reported as zero

- **WHEN** different cylinder radii yield no resolved difference and the grid cannot detect a changed cell
- **THEN** the comparison refuses and states the cell volume

#### Scenario: One body compared with itself is zero without a resolution

- **WHEN** a version is compared with itself
- **THEN** added and removed are zero
- **AND** no resolution is stated, because nothing was sampled

### Requirement: The written form is the record text

The text pane SHALL show and read the record form `doc.save` writes: `doc.load_text` SHALL parse
that text and replay it into the document, so one written surface exists and a document cannot say
one thing while building another. A record naming a command this build does not have SHALL be
refused naming that record, and the document SHALL be left as it was.

#### Scenario: The same document reads twice without doubling

- **WHEN** the text of a saved document is read twice
- **THEN** the document holds the same features as after one read

#### Scenario: A record this build cannot name is refused by name

- **WHEN** a document's record names a command this build does not have
- **THEN** the refusal names that record
- **AND** nothing is applied

### Requirement: A part can be turned

A part SHALL state a spin about z, a tilt about x and a roll about y, applied in that order before
its translation, and the body the check measures SHALL be that body turned: identity, face count
and volume stay what they were, and a partial arc lands where the rigid move puts it.

#### Scenario: A quarter turn swaps the bounding box

- **WHEN** a plate is turned a quarter turn about z
- **THEN** its volume and face count are unchanged
- **AND** the extents it spans along x and y are exchanged

#### Scenario: A tilted part is measured where it stands

- **WHEN** a lid stacked above its frame is tilted onto its edge
- **THEN** the fit and the clearance report the smaller gap its half-height leaves
- **AND** the pair still keeps its own space until it is lowered onto the frame, where it is a hit

#### Scenario: A turned part is measured turned

- **WHEN** a lid ten millimetres from its frame is turned forty-five degrees
- **THEN** the fit reports the smaller gap the corner leaves
- **AND** the run fails under the same policy it held before the turn

### Requirement: Forty parts of a thousand faces are checked inside the gate

A check of forty parts of about a thousand faces each, with a minimum wall rule on every part and
every pair measured for interference, SHALL finish inside five seconds in a release build.

#### Scenario: The gate is measured, not assumed

- **WHEN** forty thousand-sided prisms are checked in release
- **THEN** all forty rules and all 780 pairs are answered
- **AND** the run finishes inside five seconds

### Requirement: Part parameters and Sketch radius constraint lowering

`Part::param(name, expr)` SHALL declare named parameter expressions on a part and `ConstraintBuilder::radius(arc, value)` SHALL declare arc radius constraints on L2 `Sketch`, lowering deterministically to `Document` parameters, bindings, and `doc.set_constraints` records.

#### Scenario: Author Part::param and ConstraintBuilder::radius and lower to Document

- **WHEN** a `Part` declares parameters via `Part::param(name, expr)` and attaches an L2 `Sketch` using `ConstraintBuilder::radius(arc, value)` inside `.constrain(|c| ...)`
- **THEN** lowering populates `Document::parameters` (and matching `Document::bindings` where bound) and emits `doc.set_constraints` containing `{ "kind": "radius", "arc": arc, "value": value }`
- **AND** existing `Part`, `Sketch`, and `Rule` APIs remain backward-compatible

#### Scenario: Invalid parameter declarations or radius constraints refuse before build

- **WHEN** `Part::param` defines a cyclic or malformed expression, or `ConstraintBuilder::radius` specifies a non-positive or non-finite value
- **THEN** lowering/validation refuses cleanly with an explanatory error naming the parameter or constraint

### Requirement: Clean lift_document emission for parameters, bound expressions, and arc radius

`lift_document(&Document) -> LiftedDesign` SHALL emit `let <name>: f64 = <expr>;` declarations for document parameters paired with bound expressions on feature and constraint arguments and `c.radius(...)` inside `Sketch::constrain` blocks while preserving link provenance.

#### Scenario: Lift parameterized document into let declarations, bound expressions, and radius constraints

- **WHEN** `lift_document` processes a `Document` carrying `parameters`, `bindings`, and `Radius` sketch constraints
- **THEN** the generated Rust source emits `let <name>: f64 = <expr>;` declarations, pairs bound record fields with their parameter expressions, and emits `c.radius(arc, value)` inside `Sketch::constrain(|c| ...)`
- **AND** `is_complete()` remains `true` with empty `unlifted` when all commands are supported

#### Scenario: Parameter declarations and bound arguments preserve line and literal links

- **WHEN** `lift_document` lifts parameter declarations, bound expressions, and `Radius` constraints
- **THEN** `LiftedLineLink` and `LiftedLiteralLink` record valid source spans mapped to their owning parameter or `doc.set_constraints` record without breaking literal scrubbing

### Requirement: Pure-Rust syn-based safe Rust DSL subset evaluator

`eval_rust_dsl` SHALL evaluate a `syn`-parsed Rust DSL subset without `rustc`: `let` bindings, math (`+ - * /`, unary `-`, parens, `mm(...)`, `pi`, trig/`sqrt`/`min`/`max`/`abs`), `for` (`a..b`, `a..=b`, array tuples), `Part` L1/L2 (`box_*`, `cylinder*`, `slot*`, `revolve*`, `sketch`, `Sketch::on`, `.constrain`, `fillet*`, `shell`, `cut_hole*`, `union`/`subtract`/`intersect`, `place_feature`, `hide`, `dimension`), and `Assembly::{new, place, fit}`.

#### Scenario: Evaluate parametric let formulas, loops, L2 Sketch, and Assembly into a Document

- **WHEN** `eval_rust_dsl` evaluates a valid Rust DSL source using `let <name>[: f64] = <expr>;`, math expressions, `for` loops (`a..b`, `a..=b`, or tuple arrays), `Part` L1/L2 builders including `Sketch::on` + `.constrain(...)`, and `Assembly::{new, place, fit}`
- **THEN** evaluation succeeds in-process without spawning `rustc` and lowers to a canonical `Document` with `parameters` and `bindings`
- **AND** re-evaluating a lifted document produces geometry and parameters matching the source document

#### Scenario: Refuse unsupported Rust syntax with line and column diagnostics

- **WHEN** `eval_rust_dsl` receives unparsable Rust or unsupported arbitrary Rust constructs outside the safe DSL subset
- **THEN** it returns `DslEvalError` reporting the 1-based line and column diagnostic without panicking or mutating external state

### Requirement: Canonical Document lowering and AstBindingMap ownership classification

`eval_rust_dsl` SHALL lower the evaluated DSL to a canonical `Document` (`parameters` and `bindings`) paired with an `AstBindingMap` classifying every emitted numeric input as `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked`, and SHALL refuse unsupported Rust syntax with a line/column diagnostic.

#### Scenario: Classify DirectLiteral, SingleVar, FormulaLocked, and LoopLocked numeric inputs

- **WHEN** `eval_rust_dsl` evaluates a design mixing direct numeric literals, `let w = 40.0;` bindings, derived formulas (`let h = w / 2.0;` or `w + 5.0`), and expressions inside a `for` loop
- **THEN** `AstBindingMap` classifies each `(record_index, json_key)` input accurately as `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked` with exact line and byte-span metadata

### Requirement: Strict AST ownership write-back via rewrite_ast_binding

`rewrite_ast_binding` SHALL mutate Rust DSL source in place ONLY when the target entry is `DirectLiteral` or `SingleVar` (`let name = lit`), preserving formatting and comments, and SHALL refuse `FormulaLocked` and `LoopLocked` targets with a clear diagnostic naming the defining formula or loop line.

#### Scenario: Rewrite DirectLiteral and SingleVar targets in place preserving comments and structure

- **WHEN** `rewrite_ast_binding` writes a new finite `f64` value for a `DirectLiteral` or `SingleVar` (`let name = <lit>;`) entry
- **THEN** only that target literal byte range changes in the Rust source while surrounding comments, formatting, loops, and formulas remain intact

#### Scenario: Refuse UI write-back on FormulaLocked and LoopLocked targets with defining line

- **WHEN** `rewrite_ast_binding` is invoked on a `FormulaLocked` or `LoopLocked` entry
- **THEN** it returns an `EditError` refusing the overwrite and naming the defining formula expression or loop line, leaving the source string unchanged

### Requirement: Assembly::mate fluent builder lowering to doc.mate

`Assembly::mate(...)` SHALL declare typed parent-child mates using `MateKind`, `TopologyAnchor`, and optional scalar values, validating parameters against `cadio-model` and lowering deterministically to `doc.mate` records with `SourceLocation` provenance.

#### Scenario: Author Assembly::mate chain and lower to doc.mate records

- **WHEN** an `Assembly` chains `.place(...)` and `.mate(...)` calls for supported `MateKind` variants
- **THEN** `Assembly::lower()` emits canonical `doc.mate` records following the placed occurrences with recorded `SourceLocation` metadata
- **AND** invalid anchors, non-finite values, or cycle-forming mates refuse cleanly with an explanatory error

### Requirement: lift_document emits .mate(...) chains with zero unlifted commands

`lift_document(&Document) -> LiftedDesign` SHALL lift `doc.mate` records into fluent `.mate(...)` calls on `Assembly` with zero unlifted commands (`is_complete() == true`) while preserving `LiftedLineLink` and `LiftedLiteralLink` provenance.

#### Scenario: Lift mated assembly document cleanly without unlifted records

- **WHEN** `lift_document` processes a `Document` containing `doc.occurrence` and `doc.mate` records
- **THEN** the lifted Rust source emits `.mate(...)` calls inside the assembly function with `unlifted` empty and `is_complete() == true`
- **AND** `LiftedLineLink` and `LiftedLiteralLink` map mate scalar arguments to their owning `doc.mate` records

### Requirement: eval_rust_dsl evaluates .mate(...) chains with AST ownership

`eval_rust_dsl` SHALL evaluate `.mate(...)` chains on `Assembly` in-process without `rustc`, lowering to canonical `doc.mate` records and classifying mate scalar arguments in `AstBindingMap` under Strict AST Ownership.

#### Scenario: Evaluate .mate(...) chains in Rust DSL and classify scalar inputs

- **WHEN** `eval_rust_dsl` evaluates a Rust DSL assembly containing `.mate(...)` calls with literals, `let` bindings, or math formulas
- **THEN** it produces canonical `Document` `doc.mate` records whose evaluated placements match `Assembly::lower()`
- **AND** `AstBindingMap` records `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked` ownership for each mate scalar

### Requirement: Manifest export formats and Checked 3MF, DXF, and SVG delivery

`cadio-design` `Manifest` `[export]` (`Exports`) and `export.rs` (`Checked`) SHALL support `3mf`, `dxf`, and `svg` outputs alongside `step` and `stl`, gated identically by design rules and atomic pre-write validation so failing rules or unclosed solids write zero files.

#### Scenario: Export 3MF, DXF, and SVG from a checked design manifest

- **WHEN** a `Cadio.toml` `[export]` section configures output formats including `3mf`, `dxf`, and `svg` alongside `step` and `stl` and all design rules pass
- **THEN** `Checked` writes valid `.3mf`, `.dxf`, and `.svg` outputs into the configured export directory from the evaluated bodies

#### Scenario: Block 3MF, DXF, and SVG export when design rules fail or meshes do not close

- **WHEN** a design fails a rule under the project's `fail_on` policy or contains an unclosed solid mesh during export preparation
- **THEN** `Checked` refuses the export by part and reason and writes zero `3mf`, `dxf`, `svg`, `step`, or `stl` files to disk

### Requirement: Deterministic Rust DSL tokenizer and syntax-highlight categories

`cadio-design` SHALL provide a pure-Rust tokenizer classifying `cadio-design` L1/L2/L3 Rust DSL source into contiguous, ordered byte-span categories (`Keyword`, `TypeOrBuilder`, `Number`, `String`, `Comment`, `Operator`, `Identifier`, `Whitespace`) without weakening `AstBindingMap` ownership or literal/lock spans.

#### Scenario: Tokenize L1/L2/L3 Rust DSL contiguously with exact byte spans

- **WHEN** the `cadio-design` tokenizer scans a valid or partially edited L1/L2/L3 Rust DSL source buffer containing `let` bindings, `for` loops, `Part`/`Sketch`/`Assembly` calls, unit helpers, comments, strings, and numeric literals
- **THEN** emitted tokens cover `0..source.len()` contiguously in ascending byte order with accurate categories and deterministic bytes across repeated runs
- **AND** `AstBindingMap` classification (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`), literal byte spans, and `rewrite_ast_binding` Strict AST Ownership checks remain unchanged

### Requirement: Part mirror and linear/circular assembly patterns in design source and L1/L2 DSL

`cadio-design` SHALL support `Part::mirror(Plane)` (with `cadio_kernel::pcurve::fill_pcurves`), `Assembly::pattern_linear`, and `Assembly::pattern_circular`, expanding assembly patterns deterministically into placed `Occurrence`s counted in the bill of materials with zero duplicate solid geometry, and SHALL round-trip these operations through L1/L2 `eval_rust_dsl` and `lift_document`.

#### Scenario: Mirror a part and expand linear/circular assembly patterns via DSL and lift

- **WHEN** a Rust design source invokes `Part::mirror` across an arbitrary `Plane`, `Assembly::pattern_linear`, or `Assembly::pattern_circular`, and is evaluated via `eval_rust_dsl` or lifted from a `Document` via `lift_document`
- **THEN** `Part::mirror` produces a closed exact reflected solid preserving outward orientation and volume, `Assembly::pattern_linear` and `Assembly::pattern_circular` expand deterministically into placed `Occurrence`s counted in BOM without duplicating solid bodies, and `eval_rust_dsl` / `lift_document` preserve the L1/L2 statements cleanly

#### Scenario: Refuse degenerate mirror planes or invalid pattern parameters

- **WHEN** `Part::mirror` receives a zero-length plane normal or `Assembly::pattern_linear` / `Assembly::pattern_circular` receives a zero count or zero direction/axis vector
- **THEN** the operation refuses cleanly with a structured diagnostic without emitting invalid occurrences or unclosed geometry

### Requirement: Multi-SKU [configurations.<name>] manifest overrides, evaluation, and all-or-nothing export

`Cadio.toml` (`Manifest`) SHALL support `[configurations.<name>]` sections declaring per-SKU parameter overrides, `eval_rust_dsl_with_overrides` SHALL evaluate Rust design source under a SKU override map, `evaluate_configurations` SHALL compute deterministic per-SKU BOM, volume/mass, and rule findings, and `export_configurations` SHALL gate exports across all configured SKUs atomically so zero files are written if any SKU fails any rule or has an unclosed mesh.

#### Scenario: Evaluate per-SKU BOM, mass, and rule findings across [configurations.<name>]

- **WHEN** a `Cadio.toml` defines multiple `[configurations.<name>]` sections with distinct parameter overrides and `evaluate_configurations` runs against the design source
- **THEN** `eval_rust_dsl_with_overrides` evaluates each SKU cleanly and `evaluate_configurations` returns per-SKU BOM quantities, volume/mass measurements, and rule findings sorted deterministically by configuration name

#### Scenario: Block export_configurations atomically when any SKU fails a rule or has an unclosed mesh

- **WHEN** `export_configurations` runs across configured SKUs and at least one SKU fails a rule under the project's `fail_on` policy or produces an unclosed solid mesh during export preparation
- **THEN** `export_configurations` refuses naming the failing SKU and reason and writes zero files to disk across all SKUs (including passing SKUs)

### Requirement: Manifest export formats and Checked GLB/glTF 2.0 delivery

`cadio-design` `Manifest` `[export]` (`Exports`, `ExportFormat::{Glb, Gltf}`) and `export.rs` (`Checked::{export_glb, export_gltf}`) SHALL support `"glb"` and `"gltf"` outputs alongside `"step"`, `"stl"`, `"3mf"`, `"dxf"`, and `"svg"`, wired into rule-gated `export_formats` and atomic `export_configurations` so failing rules or unclosed meshes write zero files across all configured SKUs.

#### Scenario: Export GLB and glTF 2.0 from a checked design manifest and multi-SKU configurations

- **WHEN** `Cadio.toml` `[export]` declares `"glb"` or `"gltf"` (with or without `[configurations.<name>]` SKU overrides) and all design rules pass with closed meshes
- **THEN** `Checked::export_glb`, `Checked::export_gltf`, and `export_configurations` emit valid metres-scaled glTF 2.0 `.glb` / `.gltf` files containing `POSITION`/`NORMAL` buffers with `min`/`max` bounds, `pbrMetallicRoughness` materials, and TRS node transforms

#### Scenario: Block GLB and glTF export atomically when design rules fail or meshes do not close

- **WHEN** any part or SKU fails a rule under `Manifest::fail_on` or produces an unclosed solid mesh during `Checked::{export_glb, export_gltf}` or `export_configurations`
- **THEN** export refuses naming the failing part/SKU and reason and writes zero `.glb`, `.gltf`, or sibling format files to disk

### Requirement: ExportFormat::Pdf and rule-gated Checked::export_pdf across single and multi-SKU exports

`cadio-design` `Manifest` `[export]` (`Exports`) and `export.rs` (`Checked`) SHALL support `ExportFormat::Pdf` (`"pdf"`) and `Checked::export_pdf` wired into both `export_formats` and `export_configurations`, gated identically by design rules and atomic pre-write mesh-closure checks so failing rules or unclosed solids write zero files.

#### Scenario: Export PDF from a checked design and across passing multi-SKU configurations

- **WHEN** a `Cadio.toml` `[export]` section includes `"pdf"` (alone or alongside `"step"`, `"stl"`, `"3mf"`, `"dxf"`, `"svg"`) and all design rules and closed-mesh checks pass across `export_formats` or `export_configurations`
- **THEN** `Checked::export_pdf`, `export_formats`, and `export_configurations` emit valid `%PDF-1.4` engineering drawing sheets into the target export directory

#### Scenario: Block PDF export atomically when any rule fails or any SKU mesh is unclosed

- **WHEN** `Checked::export_pdf`, `export_formats`, or `export_configurations` runs on a design where any rule fails under `Manifest::fail_on` or any part/SKU produces an unclosed solid mesh
- **THEN** the export refuses naming the failing part or configuration and reason and writes zero `.pdf` or sibling export files to disk

### Requirement: Three-layer Rust design DSL with L1 builders, L2 Sketch, and L3 escape hatch

`cadio-design` SHALL expose L1 ergonomic `Part` builders (`box_`, `cylinder`, `slot`, `revolve`, `fillet`/`fillet_edges`, `shell`, `cut_hole`, `union`/`subtract`/`intersect`, `place_body`/`place_feature`, `hide`, `dimension`), L2 parametric `Sketch::on(Plane::...)` with constraints and extrusions, and L3 `.feature(id, Command)` while preserving all existing public APIs.

#### Scenario: Author and lower L1 feature builders without DTO boilerplate

- **WHEN** a part uses L1 builders (`box_`, `cylinder`, `slot`, `revolve`, `fillet`, `fillet_edges`, `shell`, `cut_hole`, `union`, `subtract`, `intersect`, `place_body`, `place_feature`, `hide`, `dimension`)
- **THEN** statements chain cleanly without raw `CreateBodyParams` / `CreateProfileParams` structs or per-feature `.expect(...)` calls
- **AND** existing APIs (`Part::new`, `Part::feature`, `Part::body`, `Part::placement`, `Part::rule`, `body_command`, `Profile<Open>`, `Assembly`, `Rule`) remain intact and lowering produces deterministic Document Program records

#### Scenario: Author a parametric L2 Sketch with all nine constraint kinds and extrude it

- **WHEN** a part attaches `Sketch::on(Plane::...)` with `.closed_loop(...)` or `.points(...)`, optional `.arc(...)` and `.hole(...)`, `.constrain(|c| ...)` covering `fixed`, `horizontal`, `vertical`, `distance`, `parallel`, `perpendicular`, `equal`, `concentric`, and `tangent`, and `.extrude(...)` or `.extrude_symmetric(...)`
- **THEN** lowering emits the corresponding `doc.create_profile` record followed by a `doc.set_constraints` record targeting that profile's feature identity
- **AND** all nine constraint kinds serialize in the canonical `doc.set_constraints` schema

#### Scenario: Compose L3 raw Command features alongside L1 and L2 builders

- **WHEN** a `Part` mixes L1 feature builders, L2 `Sketch` extrusions, and `.feature(id, Command)` escape-hatch statements
- **THEN** all statements preserve unique feature identities, source locations, and deterministic lowering order

### Requirement: Concise L1/L2 lifting, sketch-constraint pairing, and complete benchmark coverage

`lift_document(&Document) -> LiftedDesign` SHALL emit concise L1/L2 Rust DSL without raw JSON DTO boilerplate, SHALL pair `doc.create_profile` and matching `doc.set_constraints` into cohesive `Sketch` blocks, SHALL lift `nema17_bracket.cadio` completely (`is_complete() == true`, `unlifted.is_empty()`), and SHALL preserve accurate `LiftedLineLink` and `LiftedLiteralLink` mappings for all numeric parameters.

#### Scenario: Lift a document cleanly without raw DTO boilerplate

- **WHEN** `lift_document` lifts a document containing boxes, cylinders, slots, revolves, fillets, shells, booleans, hole cuts, placements, visibility toggles, and dimensions
- **THEN** the generated `source` emits L1 builder calls without raw `Command::CreateProfile(CreateProfileParams { ... })`, `Vec::new()`, `None`, or `.expect(...)` boilerplate
- **AND** every lifted feature line emits accurate `LiftedLineLink` entity mappings and `LiftedLiteralLink` parameter spans

#### Scenario: Pair doc.create_profile and doc.set_constraints into a single Sketch block

- **WHEN** `lift_document` encounters a `doc.create_profile` record paired with a `doc.set_constraints` record targeting the created feature identity
- **THEN** the lifter emits one cohesive `Sketch::on(...)` chain with `.constrain(|c| ...)` instead of an unlifted comment or separate raw DTO records
- **AND** every numeric constraint scalar and coordinate (such as `distance` `value` and `fixed` `x`/`y`) carries a valid `LiftedLiteralLink` pointing to its owning `doc.set_constraints` record and parameter key

#### Scenario: Lift nema17_bracket benchmark completely

- **WHEN** `lift_document` is called on `examples/benchmarks/nema17_bracket.cadio`
- **THEN** `lifted.is_complete()` is `true` and `lifted.unlifted` is empty
- **AND** every numeric dimension, fillet radius, hole radius, placement transform, occurrence coordinate, and sketch constraint scalar is linked in `lifted.literal_links` and `lifted.line_links`

### Requirement: A document program lifts to typed Rust design source with explicit unlifted reporting

`cadio-design` SHALL expose `lift_document`, projecting any `Document` into typed `cadio-design` Rust source, `Cadio.toml`, `src/bin/design.rs`, line links, and literal links. Records in the `cadio-design` vocabulary SHALL emit statements parseable by `locate_statements`, and unsupported shell records SHALL be reported in `unlifted` and annotated inline rather than dropped.

#### Scenario: Lift a supported document into complete Rust design source

- **WHEN** `lift_document` is called on a document containing `doc.create_body`, `doc.fillet`, `doc.shell`, `doc.occurrence`, and `doc.fit`
- **THEN** `is_complete()` is `true` and `unlifted` is empty
- **AND** `locate_statements` discovers the emitted feature statements in the generated Rust source
- **AND** `write_project` writes `Cadio.toml`, `Cargo.toml`, `src/lib.rs`, and `src/bin/design.rs` without overwriting an existing `Cadio.toml`

#### Scenario: Lift a document containing shell-only records honestly

- **WHEN** `lift_document` is called on a document containing `doc.set_constraints` or `doc.cut_hole`
- **THEN** `is_complete()` is `false` and `unlifted` lists each unlifted record id and command name
- **AND** the generated Rust source retains supported features and annotates each unlifted record inline

#### Scenario: Scaffold a Rust design project from a saved document program via CLI

- **WHEN** `cadio init <dir> --from <part.cadio>` runs on a valid `.cadio` file
- **THEN** it creates `<dir>/Cadio.toml`, `<dir>/Cargo.toml`, `<dir>/src/lib.rs`, and `<dir>/src/bin/design.rs` from `lift_document`

### Requirement: Part M4 builders and general_fuse boolean fallback in cadio-design

`Part` SHALL expose `datum_plane`, `datum_axis`, `chamfer`, `fillet_variable`, `draft`, `sweep`, and `loft` lowering to canonical `Document` records with `SourceLocation`, resolving named datums during evaluation, and falling back to `cadio_kernel::fuse::general_fuse` in `Part::{union, subtract, intersect}` on `KernelError::Unsupported`.

#### Scenario: Author and evaluate M4 Part features, named datums, and general_fuse fallback

- **WHEN** a `Part` constructs a named `datum_plane` or `datum_axis`, applies `chamfer`, `fillet_variable`, `draft`, `sweep`, or `loft` (referencing datums by name), or combines curved/non-prismatic solids via `union`, `subtract`, or `intersect` where `combine_bodies` returns `KernelError::Unsupported`
- **THEN** `Part` lowers each statement to its canonical `cadio_model::commands` record with `SourceLocation`, resolves datum references and M4 kernel geometry deterministically, and executes the boolean fallback via `cadio_kernel::fuse::general_fuse` while refusing invalid inputs cleanly

### Requirement: eval_rust_dsl, lift_document, and dsl_tokens support for M4 Rust DSL

`eval_rust_dsl` SHALL evaluate `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}` with `AstBindingMap` ownership and `rewrite_ast_binding`, `lift_document` SHALL lift M4 records with source links, and `tokenize_rust_dsl` SHALL classify M4 types/builders contiguously over `0..source.len()`.

#### Scenario: Evaluate, rewrite, lift, and highlight M4 Rust DSL programs deterministically

- **WHEN** `eval_rust_dsl` evaluates a Rust DSL program using `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}`, `rewrite_ast_binding` edits a writable scalar input, `lift_document` lifts the resulting `Document`, and `tokenize_rust_dsl` scans the source
- **THEN** `eval_rust_dsl` produces canonical `Document` records and accurate `AstBindingMap` ownership classifications (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`), `rewrite_ast_binding` preserves comments/formatting while refusing locked formulas/loops, `lift_document` round-trips M4 features with `LiftedLineLink`/`LiftedLiteralLink` provenance, and `tokenize_rust_dsl` classifies M4 parameter types under `DslTokenKind::TypeOrBuilder`

### Requirement: Direct B-Rep modeling, defeaturing, and explicit healing builders in cadio-design Rust DSL

`cadio-design` SHALL expose `Part::{offset_faces, move_faces, delete_faces, defeature, heal}`, evaluate them in `eval_rust_dsl` and `eval_rust_dsl_with_overrides` with `AstBindingMap` ownership classification, lift them back via `lift_document` with zero `UnliftedRecord`s, and highlight them contiguously via `dsl_tokens::tokenize_rust_dsl`.

#### Scenario: Evaluate, lift, rewrite literals, and tokenize Part direct modeling, defeature, and heal chains

- **WHEN** a `cadio-design` Rust source invokes `Part::offset_faces`, `Part::move_faces`, `Part::delete_faces`, `Part::defeature`, or `Part::heal`, is evaluated via `eval_rust_dsl`, lifted via `lift_document`, and scanned by `tokenize_rust_dsl`
- **THEN** `eval_rust_dsl` lowers each call into the corresponding typed `cadio_model::commands` record (`doc.offset_faces`, `doc.move_faces`, `doc.delete_faces`, `doc.defeature`, `doc.heal`) and registers scalar arguments (`distance`, translation components, `sew_tolerance`, `min_edge_length`) in `AstBindingMap` (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`)
- **AND** `lift_document` emits equivalent `Part` method calls with zero `UnliftedRecord`s, `rewrite_ast_binding` edits direct/single-var scalars while respecting locked expressions, and `tokenize_rust_dsl` produces contiguous ordered `DslToken` spans covering `0..source.len()`

#### Scenario: Refuse invalid parameters or out-of-closure direct/defeature/heal DSL arguments

- **WHEN** a Rust design source supplies non-finite parameters, empty face lists for `offset_faces`/`move_faces`/`delete_faces`, invalid `defeature` modes, or negative `heal` tolerances
- **THEN** `eval_rust_dsl` refuses cleanly with a structured diagnostic naming the offending argument without emitting invalid Document Program records

### Requirement: Placed cuts in Rust source

Lifting and evaluating a recorded `doc.cut` SHALL preserve the result identity, both placed operands and downstream supported face edits. Applying the source SHALL bind these edits to their cut supports for subsequent replay.

#### Scenario: Editing the bore of a placed cut

- **WHEN** a user changes the tool diameter in lifted Rust, applies the program, saves and reopens it
- **THEN** the hole retains its placement and wall offset through further parameter changes
- **AND** a cut using the same body for both operands refuses without changing the current model or undo depth

### Requirement: Assembly definitions survive a source round trip

A lifted placement SHALL identify the same body in the emitted part. A placement of a part ending in an in-place edit SHALL use the edited body. An ambiguous local definition SHALL be reported as unlifted.

#### Scenario: Placed cut with a later edit

- **WHEN** a user lifts and reapplies a cut, an occurrence of the cut, a subsequent face edit and another body
- **THEN** the placed instance references the qualified cut and reflects the face edit after repeated applications

#### Scenario: Mirrored part with a reference plane

- **WHEN** a part creates a mirrored body and then defines a datum
- **THEN** placing the part SHALL use the mirrored result and leave its input body unchanged

### Requirement: Associative endpoints in Rust sketches

A lifted sketch SHALL retain the source body, edge identity and endpoint mapping for projected vertices. The sketch SHALL recompute owned vertices from the source before extrusion and reject conflicting ownership.

#### Scenario: A projected rib follows an edited plate

- **WHEN** a plate width changes in Rust and again after applying, saving and reopening the document
- **THEN** the rib follows its projected edge while its free vertex remains fixed
- **AND** mapping both endpoints to the same vertex fails without consuming undo history

#### Scenario: Reuse a projected section
- **WHEN** an extrusion, sweep or loft references a projected sketch
- **THEN** the operation consumes the same resolved outline as the sketch body, including when that body comes from the cache

#### Scenario: Use a projection as reference geometry
- **WHEN** a user projects an edge and draws a contour away from both endpoints
- **THEN** the sketch retains the association without moving any contour vertices
- **AND** a missing edge still prevents evaluation

#### Scenario: Project from a placed instance
- **WHEN** a sketch projects an instance with a distinct placement from its definition
- **THEN** the instance keeps its identity, transform and quantity before the sketch in the program
- **AND** repositioning the instance uses absolute coordinates and updates the sketch on both cold and cached evaluation

#### Scenario: A source lies outside the part
- **WHEN** a sketch references a body that the current Rust part cannot build
- **THEN** the lift reports the sketch and its unavailable source as incomplete, even if a local body has the same short name

#### Scenario: A definition changes after placement
- **WHEN** a fillet changes the definition before a projected sketch is evaluated
- **THEN** the sketch and its cache key use the updated geometry at the instance placement
- **AND** a projection which requires the assembly mate solver is reported as incomplete

### Requirement: Primitive positions survive source conversion

A primitive authored at the part origin SHALL keep that origin on document replay. When the workbench lays out a new primitive beside another body, the record and generated Rust SHALL retain that reference.

#### Scenario: A centred tool cuts a plate

- **WHEN** a source declares stock and a cylindrical tool at the same origin and subtracts the tool
- **THEN** applying, saving and reopening retain the centred bore

#### Scenario: A spaced row of bodies

- **WHEN** the workbench arranges two boxes, a cylinder and a slot in a row
- **THEN** the generated Rust and its application reproduce all four positions
- **AND** resizing the first box in Rust preserves the spacing
- **AND** a missing neighbour is refused without committing the edit

### Requirement: Editing the base of a configured document

A Rust source edit SHALL retain the document's configuration table, descriptions and selection. The preview and committed geometry SHALL evaluate the selected variant against the edited base.

#### Scenario: A selected variant overrides an edited dimension
- **WHEN** the base width changes from 60 to 62 mm with a 70 mm variant active
- **THEN** the preview and applied width remain 70 mm, the base becomes 62 mm and only Apply creates an undo entry

#### Scenario: An edit removes a referenced input
- **WHEN** a source change removes the input used by a variant
- **THEN** the command identifies the affected row and leaves the document and undo stack unchanged

### Requirement: Variant overrides use document identities

A floating-point override SHALL address the registered document parameter. Selecting a value SHALL NOT change which input a part depends on.

#### Scenario: A plate and a rail have separate local width variables
- **WHEN** the plate or rail input changes, including a change to the other part's default width
- **THEN** only the intended dimension changes and the program and measured bill agree on each width

### Requirement: Nested quantities in design programs and bills

Each design occurrence SHALL count every parent mount in its total quantity. Source evaluation and compiled emission SHALL agree on the solved placement and count.

#### Scenario: Repeated carrier in a configuration
- **WHEN** three carriers each hold two copies of one plate
- **THEN** the solved occurrence has quantity six and the configuration bill measures six plates

#### Scenario: Unrepresentable variant
- **WHEN** a cycle, a missing part or an out-of-range placement quantity prevents a complete configuration bill
- **THEN** the batch refuses with a reason before writing any files

### Requirement: A generated project retains the selected product variant

A project generated from a configured document SHALL retain its input expressions, bindings, variant rows and selection. The generated builder SHALL evaluate the same selected dimensions for emission and checking. The project and document SHALL share one configuration row type. The design section records the active configuration. The optional meta.description string in each row is distinct from scalar parameter names.

#### Scenario: Generate and open a configured plate
- **WHEN** a 44 mm base plate has a 70 mm row selected and the user generates and opens a trusted design project
- **THEN** the project retains the row descriptions and selection, displays a 70 mm plate and returns to 44 mm when the standard row is selected in the manifest

#### Scenario: Preserve quoted metadata
- **WHEN** a row name contains a dot and its description contains quotes, a hash sign or a newline
- **THEN** the quoted name denotes one row and its description round trips without hiding a parameter named description

#### Scenario: Refuse invalid selections and output directory names
- **WHEN** the named selection does not exist, or an output component would refer to the current or parent directory
- **THEN** the manifest is rejected before project evaluation

#### Scenario: The unconfigured dimensions do not describe a valid part
- **WHEN** a width defaults to zero and the selected row supplies a valid positive width
- **THEN** the builder validates the selected geometry, retains the original input expression and refuses a selected row with zero width

### Requirement: Nested placement through vertical poses

Nested placements SHALL preserve the orientation and position of off-axis points when the composed tilt reaches either vertical limit.

#### Scenario: Compound quarter turn
- **WHEN** two tilted mounts compose to a positive or negative quarter turn, or close to it
- **THEN** the world placement matches applying both local transforms in order and converting back recovers the inner frame

### Requirement: Positioned STEP for each configuration

When a project declares assemblies and requests STEP, each configuration export SHALL include assembly.step with the solved hierarchy, quantities and placements alongside the individual part files.

#### Scenario: Three carriers holding two plates each
- **WHEN** the selected plate size is evaluated and the carriers are placed under a rotated parent
- **THEN** one product contains three carrier mounts and six placed plates with the dimensions and volume of the selected bill

#### Scenario: Output path collision
- **WHEN** a part export already uses the assembly filename
- **THEN** the batch reports the collision before writing any file

### Requirement: Saved design occurrences retain parent mounts

The typed occurrence command SHALL retain parent-local frames alongside solved world placement and quantity in a saved nested design.

#### Scenario: Reopen an active configuration
- **WHEN** a nested design is saved with a selected width, reopened and exported
- **THEN** the physical quantity, transformed plate centers, plate volume and carrier hierarchy agree with the design

#### Scenario: Invalid parent mount
- **WHEN** a parent count is zero or a product repeats on its own path
- **THEN** the command refuses without advancing the program

### Requirement: Reconstruct nested Rust assemblies

A lifted design SHALL retain each recoverable subassembly definition once, with parent-local positions and quantities. A partial projection SHALL NOT claim to be complete.

#### Scenario: Shared carrier
- **WHEN** the same product is used at two distinct mounts with the same local contents
- **THEN** lifting and evaluating the result restores both world placements, counts and product paths

#### Scenario: Divergent copies
- **WHEN** copies of a common mount cannot represent the recorded quantity or contents
- **THEN** the Rust projection reports the unsupported records and does not silently flatten the hierarchy

#### Scenario: Select a placement in a shared carrier
- **WHEN** a carrier has multiple local placements of a plate and is mounted more than once
- **THEN** each local placement line links to its corresponding occurrence in every mount, and selecting any occurrence highlights that line without highlighting the other plate placements

### Requirement: Evaluate every configured product in generated checks

A generated project SHALL display the selected dimensions and report a named result for every configured variant under the project policy. A failing inactive row SHALL produce a findings exit code.

#### Scenario: Review a family from the workbench
- **WHEN** the selected configuration passes a mass limit and another exceeds it
- **THEN** both outcomes identify their configurations, project status reports findings and the selected body remains displayed

#### Scenario: An entry is missing after a rename
- **WHEN** a generated project names an entry that matches neither an evaluated part nor an assembly
- **THEN** emission and checking fail with the missing name before producing a document, findings or exports

### Requirement: Deliver all checked rows from a generated project

For a configured project, the generated builder SHALL evaluate the same rows and policy for check and export. Export SHALL prepare each row’s BOM and declared formats before writing any output. It SHALL refuse unresolved parts and conflicting file destinations.

#### Scenario: One failing row
- **WHEN** the selected row passes but another row exceeds its mass limit
- **THEN** export exits with findings without creating any files

#### Scenario: Two passing rows
- **WHEN** a project with two configurations exports STEP and drawings
- **THEN** each directory includes its own BOM, part files and the assembly STEP when applicable

#### Scenario: Ambiguous destinations
- **WHEN** two configurations differ only in letter case
- **THEN** neither directory is written

### Requirement: Share drawing identity across formats

The checked design SHALL build one engineering drawing per part for the requested PDF, DXF and SVG outputs with the same configuration-specific part number and dimension values.

#### Scenario: Two variants leave their output directories
- **WHEN** a bracket is delivered in compact and wide variants
- **THEN** each drawing format identifies the variant and carries the matching width dimension

### Requirement: Keep nested placements relative to their mounts

An occurrence SHALL record its placement relative to the immediate parent. Each parent and leaf SHALL retain bindings to its own dimensions. Replay SHALL compose the resolved path into a world placement and Rust recovery SHALL preserve expressions.

#### Scenario: Move and rotate a carrier
- **WHEN** a configuration changes the carrier translation and angle and its leaf offset
- **THEN** the saved, reopened and reapplied assembly places all copies at the configured position, and switching rows restores the other transform

#### Scenario: Divergent definitions
- **WHEN** two instances of the same carrier use different bindings with equal numeric values
- **THEN** source recovery reports incomplete coverage instead of merging those definitions

### Requirement: Custom features lower from a typed Rust trait into grouped records

`cadio-design` SHALL provide a `CustomFeature` trait declaring a `CustomFeatureSchema` and an `apply` method that appends features to a `Part`. Applying a custom feature through `Part::apply_custom_feature` SHALL validate parameters against the schema, record all newly lowered record ids in a `CustomFeatureInstance`, and produce deterministic output on repeated builds.

#### Scenario: Applying a built-in custom feature groups its lowered records
- **WHEN** a design applies `cadio.std/counterbore_hole` or `cadio.std/mounting_boss` to a `Part`
- **THEN** the resulting `Document` contains the lowered modeling records and one `CustomFeatureInstance` listing those member record ids and authored parameter values

#### Scenario: Invalid custom feature parameters are refused before lowering
- **WHEN** a caller supplies a parameter outside its schema bounds or of the wrong type
- **THEN** `Part::apply_custom_feature` returns a structured refusal and leaves the `Part` unchanged

### Requirement: Design sources can declare and deterministically evaluate 3D-printing DFM rules

`cadio-design` SHALL provide `Rule::max_overhang(limit, build_axis)` and `Rule::print_clearance(process)` (`Fdm`, `Sla`, `Sls`) evaluated deterministically by `cadio-kernel`. Overhang evaluation SHALL ignore faces resting on the build plate (where projection onto the unit `build_axis` equals the body's minimum projection `min_proj` within tolerance), measure maximum overhang angles against the build axis, and report both the measured worst-case angle and the offending persistent `FaceId`s.

#### Scenario: Steep unsupported overhang fails the max_overhang rule with offending face IDs

- **WHEN** a part containing a horizontal roof ledge above the build plate is checked against `Rule::max_overhang(45.0.deg(), Axis::Z)`
- **THEN** evaluation fails deterministically, reports a measured overhang of `90.0°`, and lists the persistent `FaceId` of the unsupported underside face

#### Scenario: Chamfered 45-degree underside passes max_overhang

- **WHEN** a part whose steepest downward-facing non-base face is inclined at `45.0°` from vertical is checked against `Rule::max_overhang(45.0.deg(), Axis::Z)`
- **THEN** evaluation passes deterministically with measured worst-case overhang `<= 45.0°`

### Requirement: Design sources can declare and deterministically evaluate CNC machinability DFM rules

`cadio-design` SHALL provide `Rule::min_internal_fillet(min_radius, tool_axis)`, `Rule::no_undercuts(tool_axes)`, and `Rule::max_pocket_aspect_ratio(max_ratio, tool_axis)` evaluated deterministically by `cadio-kernel` and gateable via `cadio eval --strict-dfm`. Violations SHALL report the exact measured value and offending persistent `FaceId` or `EdgeId`s.

#### Scenario: Sharp internal pocket corner fails min_internal_fillet while filleted corner passes

- **WHEN** a rectangular pocket cut along `Axis::Z` with unfilleted 90° vertical internal corners is checked against `Rule::min_internal_fillet(2.0.mm(), Axis::Z)`
- **THEN** evaluation fails deterministically reporting `measured_radius == 0.0` and listing the four offending internal vertical `EdgeId`s
- **AND** adding `2.5.mm()` vertical fillets to those corners causes the same rule to pass

#### Scenario: Internal T-slot ledge fails single-axis no_undercuts check

- **WHEN** a block containing an internal T-slot undercut is checked against `Rule::no_undercuts([Axis::Z])`
- **THEN** evaluation fails deterministically and lists the occluded underside `FaceId`s of the T-slot

#### Scenario: Deep narrow slot fails max_pocket_aspect_ratio

- **WHEN** a pocket of depth `30.0.mm()` and internal corner radius `1.5.mm()` (tool diameter `3.0.mm()`, aspect ratio `10:1`) is checked against `Rule::max_pocket_aspect_ratio(4.0, Axis::Z)`
- **THEN** evaluation fails deterministically reporting the measured aspect ratio and offending pocket `FaceId`s

### Requirement: Design sources can declare structural weldments from standard stock profiles

`cadio-design` SHALL provide standard structural profiles (`Profile::square_tube`, `Profile::rect_tube`, `Profile::round_tube`, `Profile::angle_iron`, `Profile::c_channel`, `Profile::i_beam`) and a declarative `Weldment::build` API supporting member placement, joint trimming (`Miter`, `Butt`, `Cope`), gussets, end caps, base plates, and semantic weld callouts.

#### Scenario: Welded rectangular robot frame evaluates with zero clashes and full connectivity

- **WHEN** a `Weldment::build` design declares four mitered perimeter square tubes, two coped cross-braces, corner gussets, and end caps
- **THEN** `cadio eval --strict-interference --strict-connectivity` exits `0` with `interference_count == 0`, `component_count == 1`, and `floating_count == 0`

### Requirement: Built-in standard-parts library constructs deterministic ISO fasteners, helical threads, gears, bearings, and extrusions

`cadio-design::standard` SHALL provide typed, deterministic Rust builders for ISO metric fasteners (hex bolts, SHCS, hex nuts, washers), true helical and schematic cosmetic threads, involute spur and helical gears, rolling bearings, and aluminum T-slot extrusions usable directly in `eval_rust_dsl` without any plugin runtime. Existing `cadio-design::stdlib` entry points SHALL stay compatible, and invalid dimensions SHALL refuse upfront with a typed error.

#### Scenario: ISO M8 hex bolt with true helical thread and matching hex nut build deterministically

- **WHEN** a design source constructs an ISO `M8 × 25 mm` hex bolt (ISO 4017, `pitch = 1.25 mm`, `ThreadMode::TrueHelical`, `lead_in_turns = 0.5`) and an ISO `M8` hex nut (ISO 4032, `across_flats = 13.0 mm`, `height = 6.8 mm`) via `cadio_design::standard`
- **THEN** both parts lower to deterministic `.cadio` commands, build as closed validated manifold solids (`validate()`), match ISO 4017/4032 across-flats and pitch/minor-diameter bounds within `1e-3 mm`, and produce byte-identical topology and `EntityId` sequences on repeat evaluation
- **AND** switching the bolt to `ThreadMode::Cosmetic` yields a lighter schematic shank carrying the exact `M8×1.25` thread specification metadata

#### Scenario: Involute spur and helical gears match closed-form pitch, base, and tooth-thickness geometry

- **WHEN** a design source constructs a spur gear (`m = 2.0 mm`, `z = 20`, `alpha = 20°`, `backlash = 0.1 mm`, `face_width = 10.0 mm`, `bore = 10.0 mm`, `keyway = 3.0 × 1.4 mm`) and a helical gear (`beta = 15°`) via `cadio_design::standard`
- **THEN** both gears lower and evaluate in pure Rust as closed validated solids whose pitch diameter equals `m * z = 40.0 mm`, base diameter equals `m * z * cos(20°) ≈ 37.5877 mm`, and pitch-circle tooth thickness equals `pi * m / 2 - backlash` within `1e-3 mm`

#### Scenario: Rolling bearings and aluminum T-slot extrusions evaluate directly in `eval_rust_dsl`

- **WHEN** a Rust DSL script invokes standard `608` rolling bearing (`8 × 22 × 7 mm`) and `2020` aluminum T-slot extrusion (`length = 200.0 mm`) builders inside `eval_rust_dsl`
- **THEN** both parts compile and evaluate cleanly without any external plugin host or Wasm runtime, matching exact nominal bounding envelopes and deterministic `EntityId` assignments

#### Scenario: Invalid standard-part dimensions refuse upfront with typed diagnostics

- **WHEN** a caller requests a fastener with `pitch_mm <= 0.0` or `pitch_mm >= 0.5 * nominal_diameter_mm`, a gear with `z < 5`, `module_mm <= 0.0`, or a bore plus keyway that cuts through the root diameter, a bearing with `outer_dia_mm <= bore_dia_mm`, or an extrusion with non-positive size or length
- **THEN** `cadio-design::standard` refuses with a typed error naming the component and offending parameter without emitting partial document records

### Requirement: Design sources declare parametric sheet metal parts and gate flat-pattern DXF delivery

`cadio-design::sheet_metal` SHALL provide a typed `SheetMetal` fluent builder (usable in Rust source and `eval_rust_dsl`) for constant-thickness base flanges, edge bend flanges (bend angle, length, inside radius, K-factor or bend allowance/deduction), and corner bend reliefs (`Rectangular`, `Obround`, `Tear`). Sheet metal parts SHALL participate in `Checked` rule verification and rule-gated flat-pattern DXF export.

#### Scenario: Sheet metal U-channel authored in Rust DSL lowers cleanly and passes gated flat-pattern export

- **WHEN** a design source defines a `2.0 mm` aluminum U-channel with `SheetMetal::base_flange`, two opposing `90°` `edge_flange` calls (`inside_radius = 3.0 mm`, `k_factor = 0.40`), and `corner_relief(ReliefKind::Rectangular)` and checks it via `Checked`
- **THEN** the design lowers deterministically to `.cadio` sheet metal commands, validates as a closed 3D solid, and exports a layered flat-pattern DXF whose unfolded span matches the closed-form K-factor bend allowance formula within `1e-3 mm`

#### Scenario: Invalid sheet metal DSL parameters or failing design rules block lowering and export

- **WHEN** a sheet metal design declares a K-factor outside `(0.0, 1.0]`, a non-positive thickness, an unresolved edge selector, or fails an attached engineering `Rule` (such as minimum wall or clearance)
- **THEN** invalid declarations refuse before lowering with a typed error naming the feature and parameter, and rule-failing sheet metal parts are refused at `Checked` flat-pattern DXF export with no partial DXF written

### Requirement: Design sources declare gear, rack-and-pinion, cam-follower, limit-contact mates, and flexible sub-assemblies with lossless lifting

`cadio-design::assembly` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle` mates plus `flexible(true)` sub-assembly mounts. Lowered assembly programs containing these mates and flexible sub-assemblies SHALL round-trip losslessly through `lift_document` with zero unlifted records.

#### Scenario: Coupled gear-and-limit mechanism authored in Rust DSL lowers, evaluates, and lifts losslessly

- **WHEN** a Rust design source declares a parent assembly mounting a `flexible(true)` sub-assembly and binds occurrences with `gear_mate`, `rack_and_pinion_mate`, `cam_follower_mate`, `limit_distance_mate`, and `limit_angle_mate`
- **THEN** `eval_rust_dsl` lowers the source deterministically to `.cadio` commands, evaluates converged placements matching the kernel solver within `1e-9`, and `lift_document` produces valid Rust DSL with `unlifted.is_empty()` whose re-evaluation reproduces identical placements

#### Scenario: Invalid advanced mate DSL parameters refuse before lowering

- **WHEN** a design source declares a `gear_mate` with `ratio = 0.0`, a `rack_and_pinion_mate` with `pitch_radius <= 0.0`, or a `limit_distance_mate` with `min > max`
- **THEN** `cadio-design` refuses before emitting document commands with a typed error naming the mate ID and offending parameter

### Requirement: Design sources author constrained 3D sketches for sweeps, hollow tubes, and spatial weldments with lossless lifting

`cadio-design::sketch3d` SHALL provide typed fluent Rust builders (`Sketch3D`, `line_3d`, `arc_3d`, `spline_3d`, and all 10 3D constraint methods) usable in compiled Rust sources and `eval_rust_dsl`. Solved `Sketch3D` handles SHALL feed directly into `Part::sweep`, `sweep_hollow_tube`, and `Weldment::build` spatial frames, and lowered `.cadio` programs containing `Sketch3D` commands SHALL round-trip losslessly through `lift_document`.

#### Scenario: Spatial 3D sketch weldment frame and swept hollow tube round-trip through eval_rust_dsl and lift_document

- **WHEN** a Rust design source constructs a constrained `Sketch3D` (combining `line_3d`, `arc_3d`, `spline_3d` with `fixed`, `coincident`, `along_axis`, `distance`, `parallel`, `perpendicular`, `tangent`, `equal_length`, `on_plane`, and `angle` constraints) and uses it to drive both a `sweep_hollow_tube` part and a `Weldment::build` frame
- **THEN** `eval_rust_dsl` evaluates closed validated B-Rep solids with exact swept/cut-list lengths, `lift_document` lifts all `Sketch3D` and downstream commands with `unlifted.is_empty()`, and re-evaluating the lifted source yields identical geometry

#### Scenario: Invalid 3D sketch constraints or unresolved entity names in DSL refuse upfront

- **WHEN** a Rust design source adds a `Sketch3D` constraint referencing an undeclared point/entity ID or a non-positive `distance` / out-of-range `angle`
- **THEN** `cadio-design::sketch3d` refuses before lowering with a typed error naming the sketch feature and offending constraint argument

### Requirement: Design sources author Class-A fairing, G2/G3 surface matching, and Sub-D cages with lossless lifting

`cadio-design::surfacing` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for variational NURBS fairing, G1/G2/G3 surface continuity matching, and Catmull-Clark `SubdCage` solid construction and extraction. Lowered `.cadio` programs containing these operations SHALL round-trip losslessly through `lift_document` with `unlifted.is_empty()`.

#### Scenario: Fairing, surface match, and Sub-D cage authored in Rust DSL evaluate and lift losslessly

- **WHEN** a Rust design source constructs a `SubdCage` solid, fairs a NURBS surface with `delta_max`, and matches a boundary to `G2`/`G3` via `cadio-design::surfacing`
- **THEN** `eval_rust_dsl` produces validated watertight solids matching kernel metrics, `lift_document` lifts every surfacing command with `unlifted.is_empty()`, and re-evaluating the lifted source yields identical geometry

#### Scenario: Invalid surfacing DSL arguments refuse before lowering

- **WHEN** a Rust design source passes a non-positive `delta_max` or an empty `SubdCage`
- **THEN** `cadio-design::surfacing` refuses before emitting document commands with a typed error naming the feature and offending parameter

### Requirement: Design sources author Mold & Castings and Sketch3D-based Piping/Wire Routing with lossless lifting

`cadio-design::mold` and `cadio-design::routing` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for shrinkage scaling, core/cavity mold splitting, `Sketch3D`-driven pipe runs, standard fittings (`Elbow`, `Tee`, `Flange`), and multi-conductor wire harnesses. Lowered `.cadio` programs SHALL round-trip losslessly through `lift_document` with zero unlifted records.

#### Scenario: Mold core/cavity split and Sketch3D pipe/harness assembly round-trip through eval_rust_dsl and lift_document

- **WHEN** a Rust design source authors (a) a drafted enclosure with shrinkage and `Mold::split` core/cavity blocks and (b) a `Sketch3D`-driven `PipeRoute` with `Elbow`/`Tee`/`Flange` fittings and a `WireHarness`
- **THEN** `eval_rust_dsl` builds closed validated B-Rep solids conserving mold volume and satisfying routing BOM lengths, `lift_document` lifts all mold and routing commands with `unlifted.is_empty()`, and re-evaluating the lifted source produces bit-identical geometry and BOMs

#### Scenario: Out-of-bounds shrinkage or bend-radius violations in DSL refuse before lowering

- **WHEN** a Rust design source declares a pipe or harness with bend radius below `min_bend_radius_mm`, invalid pipe wall thickness, or non-positive shrinkage scale
- **THEN** `cadio-design::{mold,routing}` refuses before emitting document commands with a typed diagnostic naming the offending feature and parameter

### Requirement: Design sources declare semantic MBD/PMI datums, feature control frames, and CAM operations with lossless lifting

`cadio-design::pmi` and `cadio-design::cam` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for semantic `DatumFeature`s, `SemanticFeatureControlFrame`s (all 8 GD&T characteristics, `MMC`/`LMC` modifiers, datum frames), and neutral `CamOperation` toolpath setups (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, `Indexed5Axis`). Lowered `.cadio` programs SHALL round-trip losslessly through `lift_document` with `unlifted.is_empty()`.

#### Scenario: Semantic PMI annotations and multi-axis CAM setup authored in Rust DSL evaluate and lift losslessly

- **WHEN** a Rust design source attaches semantic `DatumFeature`s and `FeatureControlFrame`s via `cadio-design::pmi` and declares a multi-operation CAM setup via `cadio-design::cam`
- **THEN** `eval_rust_dsl` evaluates live PMI validation and zero-gouge CAM toolpaths deterministically, `lift_document` lifts all PMI and CAM commands with `unlifted.is_empty()`, and re-evaluating the lifted source yields identical validation results and RS-274 G-code

#### Scenario: Invalid PMI or CAM DSL parameters refuse before lowering

- **WHEN** a Rust design source declares a `Flatness` frame with a datum reference, a non-positive tolerance, or a CAM `ToolSpec` with `diameter_mm <= 0.0` or `feed_mm_min <= 0.0`
- **THEN** `cadio-design::{pmi,cam}` refuses before emitting document commands with a typed error naming the offending feature and parameter

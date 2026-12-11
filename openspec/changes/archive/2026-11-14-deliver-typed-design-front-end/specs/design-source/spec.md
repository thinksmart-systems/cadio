# Design source

## Purpose

Define the typed author of the document program: a Rust design source whose features carry
their own identity, whose rules are declared beside the geometry they constrain, whose edits
land on one statement, and whose answers come from evaluation.

## ADDED Requirements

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

Comparing two versions of a part SHALL report the material added and removed. Where the outline
boolean differences the pair the number SHALL be exact; everywhere else the pair SHALL be sampled,
and the answer SHALL carry the grid spacing and the error a second, coarser grid measured on the
same pair. A pair no grid can tell apart — a change finer than one cell, or an estimate the second
grid moves beyond the answer itself — SHALL be refused in words, never reported as zero.

#### Scenario: A sampled answer carries its grid and its measured error

- **WHEN** a pair the outline boolean cannot difference is compared
- **THEN** the answer states the resolution and a non-zero uncertainty
- **AND** the uncertainty does not swallow the answer

#### Scenario: A change finer than a cell is refused, not reported as zero

- **WHEN** a boss of a tenth of a millimetre is compared with the plate it stands on
- **THEN** the comparison is refused
- **AND** the refusal says the change is finer than the sampling can see and names the cell volume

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

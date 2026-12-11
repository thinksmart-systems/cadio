# Cad desktop shell

## Purpose

Define the observable behavior of Cadio's desktop application surface: how a
user starts a command, sees an engineering model, selects and edits entities,
and what the application must refuse to claim while no CAD capability exists
behind it.

## ADDED Requirements

### Requirement: Host shell outside the core dependency graph

The desktop application SHALL be a host crate that composes Model, Kernel and
Viewer, and SHALL NOT introduce a windowing toolkit dependency into any core
crate. `cadio-model`, `cadio-kernel`, `cadio-exchange` and `cadio-viewer`
SHALL remain importable and testable without a display server, a GPU, or a
window.

#### Scenario: Build and test the core without a window

- **WHEN** the core crates are built and tested in a headless environment
- **THEN** no core crate names a windowing, GPU or platform crate
- **AND** the dependency direction in `docs/architecture.md` is unchanged
- **AND** the shell crate is the only package that depends on the UI framework

### Requirement: Single command dispatch path

Every user-visible operation SHALL be a registered command with an identity,
label, enablement rule and typed parameters. The command bar, keybindings, the
command palette and the pending-feature panel SHALL dispatch the same command,
and a command SHALL NOT open a dialog on behalf of a programmatic caller.

#### Scenario: Same command from three entry points

- **WHEN** the same command is invoked from the command bar, from its
  keybinding, and from the command palette in three separate sessions
- **THEN** each invocation produces the same outcome and the same document state
- **AND** the command palette lists it with the same label, placement and
  shortcut the command bar shows

#### Scenario: Programmatic call stays headless

- **WHEN** a command is invoked programmatically while no property panel is open
- **THEN** it either completes or reports that user input is required
- **AND** no dialog, panel or modal is opened as a side effect

### Requirement: Viewport presentation from a host-neutral frame

The Viewer SHALL produce a backend-neutral frame describing what to draw —
camera state, faces with depth order and shading, edges with emphasis, and
overlay handles — and the host SHALL paint that frame without projecting,
sorting or picking. Picking SHALL resolve pointer positions to engineering
entities through the same camera used to produce the frame.

#### Scenario: Frame content matches the camera

- **WHEN** the viewport is rendered for a fixture scene at a given camera
- **THEN** the frame contains one item per visible fixture entity, ordered back
  to front, with entity identity preserved
- **AND** painting the frame requires no access to the engineering model
- **AND** a zero-size viewport, target equal to eye, and extreme zoom produce a
  declined frame rather than a panic or a non-finite coordinate

#### Scenario: Pointer picks the entity under it

- **WHEN** the pointer is over a face or edge of a body in the viewport
- **THEN** picking returns that entity's identity
- **AND** the dominant face is reported for a point over both a face and its
  boundary edge, according to the active selection filter

### Requirement: Selection and preselection semantics

The application SHALL distinguish hover preselection from committed selection,
SHALL support adding to and removing from the selection with modifiers, SHALL
support a selection filter that restricts which entity kinds can be picked, and
SHALL clear the selection on escape or on a click in empty space. Tree, timeline
and viewport SHALL show one selection state.

#### Scenario: Preselect then select

- **WHEN** the pointer moves over an edge without a button pressed
- **THEN** that edge is emphasized as preselected and nothing else changes
- **AND** a click commits it as the selection and clears the preselection
- **AND** the model tree shows the owning feature of the selected entity

#### Scenario: Modifier and filter behavior

- **WHEN** the user shift-clicks an already selected entity
- **THEN** it is removed from the selection
- **AND** with an edge-only filter active, clicking the middle of a face selects
  nothing and reports why in the status bar
- **AND** escape clears a non-empty selection before it closes anything else

### Requirement: Pending-feature transaction

Creating or editing a feature SHALL be a transaction: the panel shows the
parameters of the feature being edited, the viewport shows a preview derived
from those parameters, and only acceptance changes the document. Cancellation
SHALL leave the document unchanged. One accepted feature SHALL be one undo step.

#### Scenario: Preview, accept, undo

- **WHEN** a pending feature's parameter is changed
- **THEN** the viewport preview updates and the document and timeline do not
- **AND** acceptance adds exactly one timeline entry
- **AND** one undo removes it and restores the previous selection

#### Scenario: Cancel leaves no trace

- **WHEN** the user cancels a pending feature after changing parameters
- **THEN** the document, timeline, undo history and selection equal the state
  before the feature was started

### Requirement: Feature timeline and rollback

The application SHALL present the document's features in evaluation order with
selection, suppression and an explicit rollback position, and SHALL keep the
viewport consistent with that position.

#### Scenario: Roll back and restore

- **WHEN** the rollback position is moved above the last feature
- **THEN** the viewport and model tree show the document as of that position
- **AND** features after the position are visibly not evaluated
- **AND** moving the position back restores the full document with the same
  features and the same undo history

#### Scenario: Rollback is not an edit

- **WHEN** the rollback position moves
- **THEN** the document, its revision and its undo history are unchanged
- **AND** a selection of geometry that is no longer evaluated is dropped,
  because that geometry is not there to be selected
- **AND** a new feature is added at the end, past the rollback position

### Requirement: Long operations are cancellable and report progress

Rebuild and any operation that can exceed an interaction budget SHALL run off
the UI thread, SHALL report progress in the application surface, and SHALL be
cancellable without leaving the document in a partially applied state.

#### Scenario: Cancel a rebuild

- **WHEN** a rebuild is started and then cancelled before it completes
- **THEN** the document keeps its previous evaluated state
- **AND** the status bar returns to idle and no stale result is applied later
- **AND** the window remains responsive to pointer and keyboard input throughout

### Requirement: Design tokens govern appearance

Colours, spacing, type and control dimensions SHALL come from a token layer, and
feature code SHALL NOT contain raw colour literals or ad-hoc pixel sizes. Both a
dark and a light presentation SHALL exist for the same semantic token set, and
numeric engineering values SHALL be rendered with tabular numerals in a
monospace face.

#### Scenario: Build against tokens only

- **WHEN** the shell is checked by the token lint
- **THEN** no file outside the theme module contains a raw colour literal or a
  numeric size
- **AND** switching the presentation changes every surface through tokens only
- **AND** a numeric field's value uses tabular figures at the tokenised control
  height

### Requirement: Honest capability reporting

The application SHALL state what it does not compute. Fixture geometry SHALL be
identified as fixture geometry wherever the document or its source can be
observed, and the shell SHALL NOT present reading a CAD file, a modelling
operation, exact geometry, or platform support as implemented.

#### Scenario: Inspect a running shell

- **WHEN** a user launches the shell and opens the fixture document
- **THEN** the document name, tree root or status bar identifies the content as
  fixture geometry
- **AND** no format, kernel operation or platform is reported as supported
- **AND** commands whose behavior does not exist are registered as unavailable
  with a stated reason instead of failing silently or doing nothing

### Requirement: The document's text lives beside the model

The shell SHALL provide a text pane holding the document's declarative program,
with a labelled run action and a keyboard path that runs it. While the pane holds
the keyboard, a key SHALL be text rather than the command it is bound to.

#### Scenario: Type a part and build it

- **WHEN** a person opens the pane, types a program and runs it
- **THEN** the viewport shows the body the text describes
- **AND** the run's outcome is reported in the status surface

### Requirement: The application keeps track of a person's work

The application SHALL autosave a dirty document to a stable recovery location,
SHALL keep a bounded list of recently opened documents ordered by when each was
last opened, and SHALL offer recovery of work that survived a previous session as
one rescue rather than as an entry in a list. Saving the work SHALL end the offer
and remove the recovery file.

#### Scenario: Work is not lost silently

- **WHEN** a document has unsaved changes
- **THEN** its text is written to the recovery location without being asked
- **AND** recovery replays that text into a document
- **AND** starting a new document refuses while changes are unsaved, naming how
  to proceed, unless the caller says to discard them

#### Scenario: Recency is an order that survives a restart

- **WHEN** documents have been opened in some sequence
- **THEN** the list is ordered by when each was last opened, most recent first
- **AND** reopening an earlier document moves it to that position, not to an
  arbitrary one
- **AND** the order is read from what was stored, so a restart gives the same
  order

#### Scenario: A list on screen does not move under the pointer

- **WHEN** a surface showing the recent documents is open and a document is
  opened from it
- **THEN** the list that is on screen keeps the order it had when the surface
  opened
- **AND** the new order is visible the next time a surface opens

#### Scenario: Recovery is one answer, not a row

- **WHEN** unsaved work exists at launch
- **THEN** the interface offers recovering it or discarding it, once
- **AND** the offer is gone once it has been answered

### Requirement: Entry into a document is a start surface

While the document is new — no bodies, no program, no path and nothing unsaved —
the interface SHALL present a start surface offering a new part, building the first
body, opening a document, and the few documents opened most recently. Once the
document stops being new the surface SHALL be absent, because there is nothing to
start.

#### Scenario: The new application offers a way in

- **WHEN** the document is new and shows no bodies
- **THEN** the start surface names each recent document and when it was last
  opened
- **AND** choosing one opens it with its model and history
- **AND** the order it shows is the one it took when it appeared, so a document
  saved elsewhere cannot move a row under the pointer

#### Scenario: A start surface is not furniture

- **WHEN** a document is open
- **THEN** no start surface is drawn, and no space is reserved for one

### Requirement: The app bar switches documents

Once a document is open, the app bar SHALL offer a document switcher listing a new
document, opening one, the recent documents, and recovery when unsaved work from a
previous session exists. The switcher SHALL be reachable and usable without a
pointer: a key opens it, arrows move between rows and enter runs the marked one.

#### Scenario: Switching from the app bar

- **WHEN** a person opens the document switcher and chooses a recent document
- **THEN** that document becomes the current one, with its model and history
- **AND** the window title names it

### Requirement: Switching documents cannot lose unsaved work

Opening a document SHALL refuse while the current document has unsaved changes,
SHALL say how to proceed, and SHALL change nothing in that case. The interface
SHALL turn that refusal into a question naming the document, and discarding those
changes SHALL require answering it.

#### Scenario: An unsaved document is not replaced silently

- **WHEN** a document with unsaved changes is replaced by opening another
- **THEN** the open refuses, the current document is untouched, and the answer
  names the way forward
- **AND** the open succeeds when the caller discards the unsaved changes

### Requirement: One palette reaches commands and documents

The interface SHALL provide a command palette that lists registered commands and
recent documents in one place, filtered by what has been typed, so that the
recent list needs no permanent surface of its own.

#### Scenario: Finding a command by name

- **WHEN** a person opens the palette and types part of a command's name
- **THEN** matching commands are listed with their parameters, and running one
  is the same call a tile or a key makes

#### Scenario: Opening a document nobody has opened yet

- **WHEN** the query in the palette or the picker names a path
- **THEN** the interface offers to open that file, subject to the unsaved-changes
  rule, so a document outside the recent list is reachable without a native file
  dialog
- **AND** the recent list is not required to contain it first

#### Scenario: Finding a document by name

- **WHEN** a person types part of a recent document's name in the palette
- **THEN** that document can be opened from it, subject to the unsaved-changes
  rule

### Requirement: The interface reports what the document evaluates to

The interface SHALL present the document's evaluation results — body, face, edge
and vertex counts, volume, area, the evidence level of the capabilities used, and
the reasons for refusals — without requiring an observer command.

#### Scenario: A refusal is visible in the panel

- **WHEN** the document uses a capability the kernel refuses
- **THEN** the panel names the capability and its reason
- **AND** the numbers it shows agree with the document's own report

### Requirement: A body's placement is recorded, editable and applied

Where a body sits SHALL be a property of the document, recorded as its own
command, applied when the document is presented, and editable without rebuilding
the body it places.

#### Scenario: Two bodies do not occupy the same place

- **WHEN** a second body is created in a document that already has one
- **THEN** it is placed beside the first rather than on top of it
- **AND** the tree says where each body sits

#### Scenario: A placement is edited in the panel

- **WHEN** a person changes a selected body's position or turn in the properties
  panel
- **THEN** the change is one undo step, is recorded, and does not rebuild the body
- **AND** the viewport, fit and picking use the placed geometry

#### Scenario: A placement survives a round trip

- **WHEN** a document with placed bodies is saved and reopened
- **THEN** every body sits where it sat before, including its turn

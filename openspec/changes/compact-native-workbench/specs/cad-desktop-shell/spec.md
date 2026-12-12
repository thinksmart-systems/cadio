## ADDED Requirements

### Requirement: Compact command surface
The desktop SHALL offer a single row for common tools with the complete workflow ribbon available on demand. The original wordmark, search, registered commands, availability checks and keyboard ownership SHALL survive the layout change.

#### Scenario: Open a part
- **WHEN** a document opens in a 1440 by 900 client area in Model
- **THEN** the document bar and primary tool row use 37 and 35 logical points and history and status use 36 and 23 points
- **AND** the host supplies its own caption controls and their clearances

#### Scenario: Tile a window
- **WHEN** width falls to 640 logical points
- **THEN** the model and the active task remain reachable, including recovery from a refused edit and agent decisions
- **AND** opening a temporary panel does not overwrite the wider arrangement

#### Scenario: Change appearance with a field open
- **WHEN** system appearance changes while following it, or a person chooses a fixed theme
- **THEN** current values, drafts, selection and focus remain legible on matching surfaces

### Requirement: Shared document workspaces
The desktop SHALL expose Model, Code and Review with separate panel arrangements and one document state.

#### Scenario: Start a part
- **WHEN** a person starts from the welcome surface, sketches a rectangle and extrudes it
- **THEN** the preview is transient and one undo restores the empty document

#### Scenario: Trace a driven hole
- **WHEN** a person selects the motor plate and edits its bore diameter through a supported driving expression
- **THEN** the parameter, derived radius, evaluated shape and source agree and one undo restores the original
- **AND** changing workspaces preserves selection and camera while hovering a line only prehighlights geometry

#### Scenario: Inspect a transferred assembly
- **WHEN** a person opens the two-plate STEP assembly
- **THEN** both occurrences can be inspected and measured with their placements and no invented Rust authoring history

### Requirement: Review and restore agent work
The desktop SHALL distinguish completed changes, failures and proposals. It SHALL preserve authorization and revision checks and prevent task restoration from silently overwriting later human work.

#### Scenario: Compare a parameter task
- **WHEN** a person chooses Before for a restorable parameter task in Review
- **THEN** the viewport shows a detached rebuild with that task's original expressions and preserves later independent changes
- **AND** returning to Current preserves document revision, selection, camera and undo history
- **AND** a different document or a subsequent edit invalidates the preview

#### Scenario: Restore after a later edit
- **WHEN** a completed task changes bore and the user subsequently changes thickness
- **THEN** restoring the task leaves the manual thickness intact and is itself undoable

#### Scenario: Overlapping changes
- **WHEN** the user changes the same parameter or switches document before restoration
- **THEN** the application refuses a stale write and offers a safe decision without altering either document

### Requirement: Adaptive sketch controls
A sketch SHALL retain a fixed drawing row and one active numeric editor. The viewport, inspector and status bar SHALL use draft geometry, selection and solve results. The full ribbon SHALL retain advanced tools.

#### Scenario: Draw in a tiled window
- **WHEN** the user chooses a plane, draws a profile and enters dimensions at a width of 640 logical points
- **THEN** primary drawing tools, the numeric editor and the applicable action are reachable without horizontal paging
- **AND** the editor keeps its value when the inspector opens or closes

#### Scenario: Constrain the selection
- **WHEN** the selection changes between lines, arcs and mixed pairs
- **THEN** the selection count, measurements and suggested constraints follow the entire selection
- **AND** the interface omits existing relations, direct opposites and pair actions for larger selections
- **AND** Escape dismisses an input, then the selection, before exiting the draft

#### Scenario: Recover from a conflicting constraint
- **WHEN** a solver conflict occurs
- **THEN** the inspector distinguishes mapped relations from other applied relations and supports locating or removing a relation
- **AND** unmapped kernel indices never identify a removable relation
- **AND** draft undo restores geometry, formula bindings and constraint status without consuming document undo

### Requirement: Contextual workbench actions
The native workbench SHALL keep a stable primary row, bind canvas actions to the current selection or task and show corresponding fields in the inspector. Compact controls SHALL use the same command paths as the expanded ribbon or registered direct commands.

#### Scenario: Change selection during modeling
- **WHEN** the user picks a body, a face, a set of edges, or two bodies
- **THEN** body picks never imply direct editing of face zero, and incompatible selections suppress specialized edits
- **AND** push and pull target actual faces, blend commands use their own edge indices and subtraction follows selection order
- **AND** task actions replace selection actions until the preview is applied or cancelled

#### Scenario: Inspect an assembly
- **WHEN** the user selects an occurrence, a pair of occurrences, or their actual faces
- **THEN** isolation uses the single selected object, interference checks name both operands and centre distance describes a pair of whole occurrences only
- **AND** section offset and explosion factor can be entered numerically without editing the model

#### Scenario: Switch workspaces or open a drawing
- **WHEN** the user switches to Code, Review or Drawing
- **THEN** the compact row presents source modes, journal filters or the drawing controls, respectively, without a duplicate row in the panel
- **AND** projection exports remain distinct from authored sheet exports
- **AND** compact controls fit at 640 logical points and the full ribbon remains available

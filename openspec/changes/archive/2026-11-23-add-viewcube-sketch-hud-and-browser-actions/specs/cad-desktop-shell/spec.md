# Cad desktop shell

## Purpose

Define the observable Wave 3 ViewCube orientation widget, interactive Sketch HUD
with deterministic snap resolution, browser inline visibility control, floating
feature context menu, and supporting session commands in `cadio-app` while
preserving `docs/architecture.md` layering, design-token hygiene, and document
program replay compatibility.

## ADDED Requirements

### Requirement: Interactive 3D ViewCube, axis triad, and 1-click canonical view strip

`viewport:compass` SHALL render a camera-projected 3D wireframe cube with
colored world X/Y/Z axis spokes, SHALL keep clickable axis chips (`compass:x`,
`compass:y`, `compass:z`), and SHALL expose a 1-click canonical view strip
(`compass:front`, `compass:top`, `compass:right`, `compass:iso`) routed through
`view.named`, without claiming unimplemented 26-region hot-spot face/corner
picking or orthographic camera switching.

#### Scenario: ViewCube renders camera-projected 3D wireframe cube and colored axis triad

- **WHEN** the shell renders the viewport compass (`viewport:compass`) for any valid camera orientation
- **THEN** the compass paints a camera-projected 3D wireframe cube distinguishing front-facing and back-facing edges alongside colored X (`Tokens::axis_x`), Y (`Tokens::axis_y`), and Z (`Tokens::axis_z`) axis spokes radiating from the cube origin
- **AND** changing camera orientation (`view.orbit` or `view.named`) updates the projected cube edges, axis spokes, and axis chip positions to match the camera basis without collapsing at polar `Top` pitch

#### Scenario: Axis chips and canonical view strip route through view named without viewport drag side effects

- **WHEN** a user clicks or invokes `system.press` on `compass:x`, `compass:y`, `compass:z`, `compass:front`, `compass:top`, `compass:right`, or `compass:iso`
- **THEN** each control executes `view.named` (`right`, `top`, `front`, `front`, `top`, `right`, `iso` respectively) and frames the scene identically to programmatic `view.named`
- **AND** the canonical view chip matching the active `(yaw, pitch)` highlights via `Tokens::accent_soft`/`Tokens::accent_ink`, while clicking compass controls does not orbit or clear selection in the viewport underneath

### Requirement: Interactive Sketch HUD with live plane tracking, rubber-band, snap markers, and deterministic snapping

In sketch mode, the shell SHALL track live plane `(u, v)` cursor coordinates,
SHALL resolve snaps deterministically (`CloseLoop`, `Origin`, soft/`Shift`
`Horizontal`/`Vertical`, and opt-in 1 mm `Grid` via `sketch.toggle_snap`
defaulting to `false`), SHALL render vertex markers, a rubber-band line
(`Tokens::ok` when snapped), and snap markers, and SHALL publish `sketch:snap`
and live coordinate/length/angle/snap telemetry in `sketch:readout`.

#### Scenario: Live plane tracking updates rubber-band line, vertex markers, snap markers, and sketch readout

- **WHEN** a sketch is active (`sketch.begin` or `sketch.rounded`) and the pointer moves across `sketch:add` on `sketch.plane`
- **THEN** `Shell` updates the live plane `(u, v)` cursor, renders vertex markers for placed points, draws a live rubber-band line from the last point to the resolved cursor (coloured `Tokens::ok` when snapped and `Tokens::accent` when unsnapped) plus a snap marker when snapped, and updates `sketch:readout` with `(u, v)` coordinates, segment length/angle when a previous point exists, and active snap state
- **AND** when the pointer ray misses the sketch plane (edge-on), live cursor tracking clears cleanly without producing non-finite coordinates or adding points

#### Scenario: Deterministic snap resolution obeys priority, Shift orthogonal lock, and opt-in Grid snap

- **WHEN** pointer coordinates on the sketch plane fall near snap candidates with `sketch.toggle_snap` (`sketch:snap`) at its default `false` state or toggled `true`
- **THEN** snap resolution resolves deterministically in precedence order: `CloseLoop` (when `!arc_armed` and at least `3` points exist within `12 px` screen distance of the first point), `Origin` (within `0.15 mm` of `(0, 0)`), `Horizontal`/`Vertical` alignment to the previous point (when `!arc_armed` and within `0.08 mm` soft threshold or forced to the closer axis while `Shift` is held), opt-in `1 mm` `Grid` rounding when `sketch:snap` is `true`, and `0.1 mm` rounding otherwise
- **AND** hovering and clicking apply the same snap resolution so the committed point matches the live HUD preview, while `sketch.close` with fewer than `3` points still refuses honestly and keeps the open sketch intact

### Requirement: Session feature visibility, rename, tree menu commands, and ui task parameter pre-fill

The session command registry SHALL provide recorded, undoable `doc.set_hidden`
and `doc.rename_feature` commands, SHALL validate target feature identity in
`ui.tree_menu`, SHALL register side-effect-free `sketch.toggle_snap`, and SHALL
accept optional `params` pre-fill in `ui.task` (`TaskBeginParams`) without
breaking closed schemas or headless callers.

#### Scenario: Visibility command hides and shows features with undo and selection clearing

- **WHEN** `doc.set_hidden` is invoked with `{ "id": id, "hidden": true }` on an existing feature (including one currently selected or preselected)
- **THEN** `feature.hidden` becomes `true`, the entity disappears from `Session::scene()`, `Selection::picks()` and `Selection::preselect()` forget that entity, and the edit is recorded in the document program as one undoable step
- **AND** invoking `doc.undo` or `doc.set_hidden` with `hidden: false` restores viewport visibility (`hidden == false`), while an unknown `id` is refused without mutating the document

#### Scenario: Rename command trims whitespace, rejects blank names, preserves identity, and replays

- **WHEN** `doc.rename_feature` is invoked with `{ "id": id, "name": "  Plate Top  " }`
- **THEN** `feature.name` updates to `"Plate Top"` while persistent `feature.id` remains unchanged, the edit records one undoable step, and `doc.save` followed by `program::replay` reproduces the updated feature name
- **AND** invoking `doc.rename_feature` with an empty or whitespace-only `name` or unknown `id` refuses without creating an undo step or changing the document

#### Scenario: Optional ui task params pre-fill and side-effect-free tree menu validation

- **WHEN** `ui.task` is invoked with `{ "command": "doc.rename_feature", "params": { "id": id, "name": current_name } }` or `ui.tree_menu` is invoked with `{ "id": id }`
- **THEN** `ui.task` pre-fills `TaskState.params` with the supplied object entries (focusing the text field when no numeric row precedes it) without mutating `Session` revision or undo history when called headlessly
- **AND** `ui.tree_menu` succeeds without mutating `Session` when `id` exists in `Session::features()`, and refuses with an error naming the missing `id` when absent

### Requirement: Browser inline visibility toggle and floating right-click context menu

The browser feature tree SHALL provide an inline `tree:vis:{id}` eye button at
the trailing edge of each `tree:feature:{id}` row leaving the row centre
unobstructed for selection and shift-selection, SHALL open a floating 5-row
`tree:menu` on right-click or `ui.tree_menu`, and SHALL dismiss `tree:menu`
deterministically on `ui.escape`, outside viewport drag, document change, or
menu action execution.

#### Scenario: Inline visibility eye button toggles visibility without blocking row-centre selection

- **WHEN** the browser renders feature rows (`tree:feature:{id}`)
- **THEN** each row exposes `tree:vis:{id}` bound to `doc.set_hidden` (`{ "id": id, "hidden": !feature.hidden }`) at its trailing edge, keeping the row's horizontal centre unobstructed for plain click and `Shift`-click selection/multi-selection
- **AND** clicking or pressing `tree:vis:{id}` toggles that feature's visibility without triggering parent row selection, and dims the hidden row while updating the icon between visible and hidden states

#### Scenario: Floating context menu exposes five feature actions and dismisses deterministically

- **WHEN** a user right-clicks a browser row (`tree:feature:{id}`) or invokes `ui.tree_menu` for a valid feature `id`
- **THEN** floating `tree:menu` renders above the workspace panes with five command rows: `tree:menu:visibility` (`doc.set_hidden`), `tree:menu:suppress` (`doc.set_suppressed`), `tree:menu:rollback` (`doc.rollback`), `tree:menu:rename` (`ui.task` pre-filling `doc.rename_feature` with `id` and current `name`), and `tree:menu:delete` (`doc.delete_feature`)
- **AND** `tree:menu` dismisses cleanly whenever `ui.escape` executes (consuming Escape before clearing selection), when a drag/press starts outside the menu in the viewport, when the document changes (`doc.*`, `edit.undo`, `design.*`), or when any `tree:menu:*` action executes

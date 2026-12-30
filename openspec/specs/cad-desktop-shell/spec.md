# cad-desktop-shell Specification

## Purpose

Define the consolidated observable desktop shell, viewport interaction, and
source-linked workbench requirements across `cadio-app`, `cadio-viewer`, and
`cadio-design` support helpers (Baseline + Waves 1–13): unique command registration and
full-catalogue palette, schema-driven task cards with live pre-commit preview
and selection slot UX, scrollable workspace panes, monochrome geometric
`C Λ D I O` wordmark and two-tier workflow Ribbon, polished
Browser/Properties/History/Status chrome with double-click edit, Isolate, and
Zoom to Feature, multi-entity/edge GPU highlighting, 3D red interference
visualization, and cached identity picking, 3D studio shading, ground contact
shadow, and display-only material presets, 3D ViewCube, precision navigation
(Zoom-to-Cursor, Orthographic/Perspective, Normal-To), GPU Section Plane with
stencil-buffered 45° hatched solid caps, display-only assembly Explode Factor,
exact B-Rep Measure, viewport and browser context menus, planar-face Sketch
HUD/re-edit/tools/offset/projection/numeric entry and persistent 9-constraint
2D sketch solver (`session::sketch_constraints`, `doc.set_constraints`, 1-step
`sketch.close` undo coalescing), 3D direct-manipulation wgpu gizmos (`Dimension`,
`Move`, `Rotate`, and inline numeric entry), `Window`/`Crossing` marquee
selection, bidirectional Viewport × Source linking and non-mutating literal
scrubbing (including `doc.set_constraints`), reviewable `doc.patch` 3D diff
workbench, interactive agent timeline filters/Locate/guarded Undo, structured
P5 refusal recovery cards, off-thread cancellable document rebuild scheduling
(`RebuildScheduler`, `status:rebuild` / `status:rebuild_stop`), multi-resolution
(`1280×720`, `1440×900`, `3840×2160`) dark/light layout invariants, and
50-body GPU mesh-generation cache reuse, while preserving `docs/architecture.md`
layering, design-token hygiene, fixed chrome heights (`136 px` top token sum,
`66 px` bottom), and document program replay compatibility.

## Requirements

### Requirement: Unique command registration and full-catalogue command palette

Every command in the registry SHALL have a unique identifier, every command
SHALL report its unavailability reason consistently with `available()`, and the
command palette (`ui.palette`) SHALL display the entire registered command
catalogue without a fixed entry cap, showing unavailable commands alongside
their unavailability reason, keyboard shortcut, and group label, and filtering
by label, identifier, or group label.

#### Scenario: No command identifier is registered twice

- **WHEN** the built-in command registry is enumerated
- **THEN** every registered `Command::id` appears at most once
- **AND** for every command and session state, `command.unavailable_reason(&session).is_none()` equals `command.available(&session)`

#### Scenario: Palette shows full catalogue with availability reasons, shortcuts, and groups

- **WHEN** a user opens the command palette (`ui.palette` or `Ctrl+K`) with an empty query
- **THEN** the palette lists all registered commands without stopping at an 8-item cap
- **AND** each command entry displays its label, group label, declared shortcut when present, and—when unavailable—its `unavailable_reason` in a disabled state
- **AND** recent documents, explicit `.cadio` paths, and `.step`/`.stp` import entries remain offered alongside commands

#### Scenario: Palette filters by label, identifier, or group and blocks unavailable runs

- **WHEN** a user types a query matching part of a command's label, identifier, or group label
- **THEN** matching commands remain listed in the scrollable palette list
- **AND** activating an unavailable command does not execute it, does not mutate the document, and surfaces its unavailability reason

### Requirement: Schema-driven parameter task card for interactive commands

Launching a parameterized command whose required parameters are not satisfied
by selection alone from a ribbon tile or the command palette SHALL open a
schema-driven task card in the property panel derived from the command's
parameter schema, while programmatic calls to document commands SHALL remain
headless and Escape SHALL cancel an active task card before clearing selection.

#### Scenario: Ribbon or palette launches a parameterized command into a task card

- **WHEN** a user activates a command requiring parameters (such as `doc.shell`, `doc.fillet`, `doc.fit`, or `doc.boolean`) from its ribbon tile or the command palette
- **THEN** the property panel opens a task card built from `task_fields` over the command's parameter schema (`Entity`, `EntityList`, `Number`, `Choice`, `Text`) and seeded by `seed_task_params` from the current selection and defaults
- **AND** updating fields dispatches `ui.task_param` / `set_task_param`, and committing (`ui.task_commit`) executes the underlying command once as one undoable step and closes the card on success

#### Scenario: Refused task commit keeps the task card open

- **WHEN** the user commits a task card whose parameters are refused by the session or kernel
- **THEN** the task card remains open in the property panel with its current parameter values preserved
- **AND** the refusal reason is visible on the task card so the user can edit values and retry or cancel

#### Scenario: Programmatic calls stay headless and declarative task commands are side-effect-free

- **WHEN** `doc.shell`, `doc.fillet`, or another parameterized command is invoked directly through `Registry::call` (or the driver/MCP/agent channel) without required parameters
- **THEN** it returns `CommandError::InvalidParams` without opening any task card or mutating the document
- **AND** calling `ui.task`, `ui.task_param`, `ui.task_commit`, or `ui.task_cancel` directly through `Registry::call` validates inputs and leaves the document and session state unchanged

#### Scenario: Escape cancels the active task card before clearing selection

- **WHEN** one or more entities are selected and a parameter task card is open
- **THEN** pressing Escape or invoking `ui.escape` cancels the open task card and leaves the entity selection intact
- **AND** pressing Escape a second time clears the preselection or selection as usual

### Requirement: Multi-entity selection deletion from ribbon and shortcut

`doc.delete_features` SHALL bind to the active multi-entity selection (`ids`
array), enabling both its ribbon tile and the `shift-delete` keyboard shortcut
whenever one or more bodies are selected and removing all selected bodies as one
undoable edit.

#### Scenario: Delete multiple selected bodies via ribbon or shortcut

- **WHEN** two or more bodies are selected in the document
- **THEN** `doc.delete_features` is enabled on the ribbon (`toolbar:doc.delete_features`) and via `shift-delete`
- **AND** invoking either deletes all selected bodies in one undo step without leaving stale selection picks

#### Scenario: Delete selection is disabled when nothing is selected

- **WHEN** no body is selected
- **THEN** `doc.delete_features` reports `unavailable_reason` `"select at least one body"`
- **AND** its ribbon tile is published as disabled

### Requirement: Scrollable workspace containers, active palette app-bar control, and inspect compare tile

Overflowing workspace containers SHALL scroll rather than clip their contents,
inert app-bar settings furniture SHALL be replaced by an active palette button,
and `ui.toggle_diff` SHALL appear on the `Inspect` ribbon under `Observe`.

#### Scenario: Browser, side panes, ribbon, timeline strip, and palette scroll when overflowing

- **WHEN** the browser tree, an open side pane (`text`, `diff`, `bom`, `agent`, or `design`), the ribbon tiles strip, the history timeline strip, or the command palette list holds more items than fit the viewport bounds
- **THEN** each container uses a stateful native scroll container along its overflow axis (vertical for tree, side panes, and palette; horizontal for ribbon tiles and history chips) so controls and rows remain reachable without clipping
- **AND** fixed timeline transport controls and summary counters remain visible outside the horizontal chip scroll region

#### Scenario: App bar triggers the palette and Inspect ribbon exposes Compare

- **WHEN** the shell renders the application bar and the `Inspect` ribbon tab
- **THEN** the application bar publishes `appbar:palette` bound to `ui.palette` with no inert `appbar:settings` furniture
- **AND** activating `appbar:palette` opens the command palette
- **AND** the `Inspect` tab's `Observe` group renders `toolbar:ui.toggle_diff` (`Compare`), which toggles the version-comparison side pane

### Requirement: Single property report summary and always-visible capability refusals

The property panel SHALL display the document evaluation summary once and SHALL
keep capability refusal lines visible even when a body is selected, without
claiming unimplemented kernel or viewer capabilities.

#### Scenario: Selecting a body shows one evaluation summary and keeps refusals visible

- **WHEN** a document has kernel capability refusals and one body is selected in the property panel
- **THEN** the `Bodies`, `Faces`, `Edges`, `Volume`, and `Area` document summary block is rendered once rather than duplicated below the parameter rows
- **AND** the capability refusal lines from the document report remain visible in the scrollable property panel alongside the selected body's editable parameters and measurements

### Requirement: Multi-entity, individual-edge, and mode-complete GPU viewport highlighting

The GPU renderer SHALL highlight up to `MAX_HIGHLIGHTS` (`64`) concurrent faces,
individual edges (`edge_id`), and entities within a downlevel-compatible uniform
table using theme-token colours, SHALL preserve depth occlusion behind nearer
solids, and SHALL render highlights in `SeeThrough` and `Wireframe` while
emitting zero edges in unhighlighted `Shaded` mode.

#### Scenario: Concurrent multi-entity, multi-face, and preselection highlights under downlevel limits

- **WHEN** multiple committed picks (`selection.picks()`) and an active hover preselection (`selection.preselect()`) are supplied to `Renderer::set_highlights` up to `MAX_HIGHLIGHTS` (`64`) using linear theme-token colours (`Tokens::accent` with lighter hover preselection alpha on GPU, `Tokens::preview_face` on CPU fallback, and `Tokens::warning`)
- **THEN** all matching faces, edges, and entities highlight concurrently in one render pass on a `wgpu::Limits::downlevel_defaults()` device without storage buffers
- **AND** when two highlight entries address the same fragment, the earlier entry in slice order takes precedence

#### Scenario: Individual edge highlight uses per-edge edge_id without highlighting adjacent faces

- **WHEN** a specific edge of a body is targeted with `HighlightKind::Edge` (or `PickKind::Edge`)
- **THEN** only the quads of that edge matching `edge_id` are tinted in the highlight pass, leaving neighbouring faces and sibling edges unhighlighted
- **AND** targeting a face with `HighlightKind::Face` continues to outline its bounding edges while washing only that face

#### Scenario: Highlights appear in SeeThrough and Wireframe while unhighlighted Shaded draws zero lines

- **WHEN** a highlight is active in `SeeThrough` (`ghost = true`) or `Wireframe` (`faces = false, edges = true`)
- **THEN** `SeeThrough` renders both translucent face/entity highlight washes and edge outlines, and `Wireframe` renders highlighted edge lines with zero filled face pixels
- **AND** when `highlights` is empty in `Shaded` mode (`faces = true, edges = false`), `Renderer::render` emits zero edge line pixels

#### Scenario: Highlighted faces and edges remain occluded behind nearer solid bodies

- **WHEN** a highlighted face, edge, or entity sits behind a nearer opaque solid body along a view ray
- **THEN** depth testing against the solid depth buffer prevents any highlight accent pixels from painting inside the nearer body's covered interior

### Requirement: Cached GPU identity picking across stationary frames

`Renderer::pick` SHALL cache the full `R32Uint` identity image keyed on
`(mesh_generation, view_projection, size)` using reusable readback buffers so
repeated picks on an unchanged mesh and stationary camera perform zero GPU
render passes and zero blocking `device.poll` calls, and SHALL invalidate
deterministically when mesh geometry, camera projection, or target size changes.

#### Scenario: Repeated picks on a stationary scene and camera reuse the cached identity image

- **WHEN** `Renderer::pick` is queried multiple times across distinct viewport coordinates with the same `Mesh` (`generation`), identical `view_projection` matrix, and unchanged renderer dimensions
- **THEN** only the first query executes the `picking` GPU pass and `device.poll` (`pick_passes()` increments by `1`)
- **AND** subsequent queries return identical `(entity, face)` hits or `None` directly from cached memory with zero additional GPU passes or polls

#### Scenario: Pick cache invalidates deterministically on mesh, camera, or size changes

- **WHEN** a new `Mesh` is uploaded (new `generation`), `view_projection` changes, or the renderer is recreated at a new viewport size
- **THEN** the next `Renderer::pick` call executes one fresh identity pass for the updated state rather than returning stale identities
- **AND** out-of-bounds coordinates or empty meshes (`mesh.count == 0`) return `None` without submitting invalid GPU work

### Requirement: Diagnostic viewport highlighting for failing design findings and active command refusals

Failing `design:finding:*` findings and active command refusals (`panel:refusal`,
`report:refusal:*`) SHALL highlight offending scene entities in `Tokens::warning`
on both GPU and CPU fallback viewport paths, and SHALL clear deterministically
when resolved, escaped, or selected away.

#### Scenario: Failing design findings highlight offending entities on GPU and CPU paths

- **WHEN** an opened design project reports one or more `design:finding:*` entries with `outcome != "ok"`
- **THEN** every visible scene entity matching a failing finding (by exact feature id, part prefix, or `" ↔ "` fit/interference pair name) is highlighted in `Tokens::warning` on both the GPU render path and the CPU fallback `sheet()` path
- **AND** when the design is edited and reloaded so the finding passes (`"ok"`), or the project is replaced or closed, the warning highlight clears

#### Scenario: Active command refusals highlight offending entities and clear deterministically

- **WHEN** a command or `ui.task_commit` is refused (surfacing `panel:refusal` or `report:refusal:*`) or a pending feature carries `pending.error`
- **THEN** offending entities referenced by the command parameters, active `TaskState`, refusal text, or `pending` body are highlighted in `Tokens::warning` on both GPU and CPU fallback paths even if currently selected
- **AND** the active refusal warning clears deterministically when resolved by a succeeding command or parameter fix, when cancelled/escaped (`ui.escape`, `ui.task_cancel`, `doc.cancel_body`), or when selection moves or clears via a committed `select.*` command (while hover `select.hover*` preserves the diagnostic)

### Requirement: Wave 1.5 palette refusal retention, task exclusivity, fillet edge reset, and text input isolation

The shell SHALL keep the command palette open with inline `picker:refusal` on
unavailable commands while closing for `confirm:open`, SHALL enforce mutual
exclusion between `Session::pending` and `Shell::task`, SHALL clear stale
`doc.fillet` `edges` when `id` changes via `ui.task_param`, SHALL isolate
`task:input:{key}` from multi-char shortcuts, and SHALL drop unused `Choice::Command.short`.

#### Scenario: Palette keeps open with inline picker refusal on unavailable commands and closes for unsaved-work confirmation

- **WHEN** the user activates an unavailable command in the command palette via `Enter`, click, or `ui.palette_run`
- **THEN** the palette remains open displaying `picker:refusal` with the command's unavailability reason in `Tokens::warning` and leaves the document unchanged
- **AND** when opening a document from the palette or picker triggers `confirm:open` due to unsaved changes, the palette closes so `confirm:open` and `confirm:cancel` remain unobstructed

#### Scenario: Pending body build and parameter task card are mutually exclusive

- **WHEN** a parameter task card is opened via `ui.task` while `Session::pending` is active, or `doc.begin_body` / `doc.begin_cylinder` / `doc.begin` starts a pending build while `Shell::task` is open
- **THEN** the previously active workflow is cancelled cleanly before activating the new one so `Session::pending` and `Shell::task` never coexist
- **AND** pressing `Enter` (`doc.commit_body`) or `Escape` (`ui.escape`) acts strictly on the visible workflow

#### Scenario: Changing fillet target via ui.task_param clears stale edge indices

- **WHEN** a `doc.fillet` task card has seeded `edges` indices for one body and the user switches `id` to another body via `ui.task_param`
- **THEN** stale `edges` from the previous body are removed (or re-derived solely from explicit edge picks belonging to the new target `id`) before `ui.task_commit` executes

#### Scenario: Focused task text input isolates multi-char shortcuts and drops unused Choice command short

- **WHEN** a `task:input:{key}` text field inside an open task card has focus
- **THEN** printable characters edit the field, `Enter` commits (`ui.task_commit`), `Escape` unfocuses/cancels, and multi-character shortcuts (`tab`, `shift-delete`, `ctrl-z`, `ctrl-n`, `ctrl-o`, `ctrl-k`) do not mutate selection or document state
- **AND** `Choice::Command` contains no dead `short` field requiring `#[allow(dead_code)]`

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

### Requirement: Pure monochrome Silicon Valley geometric CADIO brand wordmark in application bar

The application bar SHALL replace the blue square emblem and plain `"Cadio"`
text with an upright pure monochrome geometric vector `C Λ D I O` wordmark
(`appbar:brand`, crossbarless arrow `A`, true circular geometry) painted from
`Tokens::app_bar_ink` inside the top-left window-drag handle, with no separate
square icon box alongside it.

#### Scenario: Top-left app bar renders geometric CADIO wordmark inside window drag handle

- **WHEN** the desktop shell renders `app_bar` in either dark or light theme
- **THEN** `appbar:brand` publishes positive bounds inside the top-left of `app_bar` to the left of `appbar:undo` rendering the `C Λ D I O` vector wordmark via `currentColor` tinted from `Tokens::app_bar_ink`
- **AND** no separate blue square badge sits before the wordmark, while dragging the wordmark continues to move the window via `start_window_move`

### Requirement: Workflow-ordered two-tier CAD Ribbon with curated sections and domain icons

The Ribbon SHALL organize `Model`, `View`, and `Inspect` tabs into CAD
workflow sections rendered with a two-tier Hero (`42 px`) and 2-row Compact
(`20 px`) tile hierarchy, curated domain Lucide icons, active tab underline and
stateful tile highlights, `select.filter` presets, and `ui.toggle_text`
(`Source`) on `Inspect`, while moving redundant duplicate commands `.off_tile()`
without removing them from `Registry`.

#### Scenario: Model tab orders sections by CAD workflow and pairs Hero tiles with flush 2-row Compact columns

- **WHEN** the shell renders the default `Model` tab
- **THEN** sections appear in strict left-to-right workflow order: `Sketch` (`ribbon:section:Sketch`), `Create` (`ribbon:section:Create`), `Modify` (`ribbon:section:Modify`), `Boolean` (`ribbon:section:Boolean`), `Feature` (`ribbon:section:Feature`), `Assembly` (`ribbon:section:Assembly`), `Build` (`ribbon:section:Build`), and `File` (`ribbon:section:File`)
- **AND** Hero tiles (`toolbar:sketch.begin`, `toolbar:doc.create_body`, `toolbar:doc.fillet`, etc.) span full tile height (`>= 40 px`) flush with paired 2-row Compact stacked columns (such as `toolbar:doc.combine_union` over `toolbar:doc.combine_removal` and `toolbar:doc.export_step` over `toolbar:doc.export_stl`) sharing the column X coordinate and height span
- **AND** superseded duplicate tiles (`toolbar:doc.union`, `toolbar:doc.subtract`, `toolbar:doc.intersect`, `toolbar:doc.delete_feature`, `toolbar:doc.open`) are omitted from the ribbon while remaining registered and executable via `Shell::call`, Command Palette, and document replay

#### Scenario: View and Inspect tabs expose selection filter presets and Source panel toggle

- **WHEN** a user clicks or invokes `system.press` on `ribbon:tab:View` or `ribbon:tab:Inspect` (backed by closed-schema `.off_tile()` `ui.tab`)
- **THEN** `View` renders `ribbon:section:Orient` ("Camera"), `ribbon:section:Display` (including `shaded_edges`, `shaded`, `wireframe`, `see_through`, `view.toggle_grid`, omitting redundant `view.style_next`), and `ribbon:section:Selection` (`toolbar:select.filter:both`, `toolbar:select.filter:faces`, `toolbar:select.filter:edges`, `toolbar:select.clear`, `toolbar:ui.escape`), where pressing filter tiles updates `Selection::filter()`
- **AND** `Inspect` renders `ribbon:section:Panels` (`toolbar:ui.toggle_bom`, `toolbar:ui.toggle_diff`, `toolbar:ui.toggle_text`, `toolbar:ui.toggle_agent`) and `ribbon:section:Diagnostics`, highlighting active panels, views, display styles, grid, sketch mode, and selection filters with `Tokens::accent_soft`/`Tokens::accent_ink`

### Requirement: Polished Browser feature tree with guide rails, domain glyphs, active indicator, and nested details

The Browser dock SHALL display domain-typed feature icons, a leading active
selection accent bar on selected rows, clean feature titles separated from
placement coordinates, indented guide rails connecting nested `tree:detail:{id}`
metadata rows (which carry kind and any non-default placement), and unobstructed
trailing `tree:vis:{id}` toggles.

#### Scenario: Browser feature rows separate clean titles from nested guide-railed details

- **WHEN** the Browser renders one or more features (including a body with non-default placement)
- **THEN** each `tree:feature:{id}` row spans at least `22 px` in height with its `tree:vis:{id}` control trailing clear of row centre and displays `feature.name` without embedding `(x, y, z)` coordinates in the main title
- **AND** its paired `tree:detail:{id}` row renders directly beneath it in tree hierarchy order and selects the owning feature on click or `system.press`

### Requirement: Unclipped Properties inspector with metric strips, grouped transform sliders, and side-by-side footer

`panel:properties` SHALL allocate full vertical height to its scrollable
inspector body above the compact side-by-side footer so `report:selected` and
`report:claims` are not clipped prematurely, SHALL group geometry parameters ahead
of `TRANSFORM` rows while keeping `param:roll -> report:selected` within one
divider (`< 20 px`), and SHALL render 3-column summary/selected metric strips
and a quiet diagnostics card.

#### Scenario: Selected body telemetry and side-by-side footer sit cleanly without vertical void

- **WHEN** a body is created and selected at standard desktop window size
- **THEN** `report:summary`, `report:selected`, and `report:claims` appear in vertical order above the footer (`report:selected.y + report:selected.height < panel:add_body.y`) with `< 20 px` gap from `param:roll` to `report:selected`
- **AND** `panel:add_body` and `panel:begin_body` align horizontally side-by-side on the same footer row (`|add.y - begin.y| <= 2 px` and `add.x < begin.x`)

### Requirement: Segmented History timeline and hairline-divided deduplicated Status Bar

The History timeline SHALL order transport actions `history:start`,
`history:back`, `history:forward`, `history:finish` from left to right and display
domain-typed feature chips, while the bottom Status Bar SHALL separate concise
telemetry chips and the interactive `status:filter` pill with crisp vertical
hairlines without horizontal overlap or chrome height growth.

#### Scenario: History transport order and non-overlapping Status Bar segments work end to end

- **WHEN** the shell renders `history` and `status_bar`
- **THEN** transport controls order strictly left-to-right (`history:start.x < history:back.x < history:forward.x < history:finish.x`)
- **AND** `status:unit`, `status:source`, `status:revision`, `status:undo`, `status:filter`, `status:message`, and `status:mode` render non-overlapping bounds in left-to-right order, with clicking `status:filter` cycling `PickFilter`

### Requirement: Cursor-pinned Zoom-to-Cursor, Orthographic/Perspective projection, and planar Normal-To navigation

The camera and command surface SHALL support `Projection::{Perspective, Orthographic}`
toggled or set via `view.projection` and `nav:projection`, cursor-pinned `view.zoom`
(`dolly_at`) keeping the target-plane point stationary under pointer `(x, y)`, and
`view.normal_to` aligning the camera perpendicular to a selected or explicit planar B-Rep
face while preserving zero chrome height changes.

#### Scenario: Perspective/Orthographic toggle, Zoom-to-Cursor, and Normal-To work end to end

- **WHEN** `view.projection` toggles to Orthographic, `view.zoom` is invoked with an off-center cursor `(x, y)`, or `view.normal_to` runs on a selected planar face
- **THEN** `observe.ui` reports `"projection": "orthographic"`, `camera.dolly_at` shifts `camera.target` toward `(x, y)` so the target-plane point stays projected at the same pixel, and `view.normal_to` aligns `eye_direction()` with the face's world outward normal while refusing with a clear message when no planar face is selected

### Requirement: GPU live Section Plane with axis/offset HUD and interior wall shading

The viewer state, GPU renderer, and viewport HUD SHALL support an interactive section
clipping plane (`view.section`) along `X`, `Y`, or `Z` with `offset` and `flip`,
floating `section:bar` controls when active, PickCache invalidation on section changes,
and distinct double-sided interior cut-wall shading.

#### Scenario: Section plane slices open geometry and updates GPU pick cache and HUD

- **WHEN** `view.section` enables slicing along an axis with a given `offset` or `flip`
- **THEN** `section:bar` renders `section:axis:{x,y,z}`, `section:minus`, `section:offset`, `section:plus`, `section:flip`, and `section:close`, the GPU shader discards clipped fragments while shading exposed interior walls differently from exterior faces, and toggling section off restores full unclipped rendering and picking

### Requirement: Exact B-Rep Measure tool with 3D dimension leader and floating readout HUD

The session and shell SHALL compute exact B-Rep measurements (`observe.measure` from
placed `CurveDef` and `SurfaceDef`) for single edges, single faces, and two-entity
selections, toggleable via `ui.toggle_measure` / `nav:measure` with `measure:bar` HUD
and a 3D projected dimension leader overlay inside the viewport.

#### Scenario: Measure tool reports exact B-Rep line length, circle diameter, and parallel-face distance

- **WHEN** `ui.toggle_measure` opens `measure:bar` with a line edge, cylindrical face/edge, or two parallel planar faces selected
- **THEN** `observe.measure` and `measure:bar` report the exact model length, diameter, or perpendicular distance in document units without mutating document revision, and render the projected leader line between `anchor_a` and `anchor_b` when both anchors exist

### Requirement: Right-click viewport context menu with deterministic Escape dismissal

Right-clicking the viewport or invoking `ui.viewport_menu` SHALL present `viewport:menu`
containing planar-face contextual actions (`Normal to face`, `Measure`, `Section`,
`Fillet`, `Hide body`) or empty-space view actions (`Fit view`, `Ortho / Persp`,
`Section plane`, `Measure tool`, `Toggle grid`) and SHALL dismiss cleanly on `ui.escape`
before clearing selection.

#### Scenario: Viewport context menu surfaces contextual actions and dismisses cleanly

- **WHEN** `ui.viewport_menu` opens over a selected planar face or background and `ui.escape` is subsequently invoked
- **THEN** `viewport:menu` exposes the matching contextual actions (`viewport:menu:normal_to` on a planar face, `viewport:menu:fit` otherwise) and closes on `ui.escape` without clearing the active selection

### Requirement: Selected planar face sketching, flush `at`-offset extrusion, and automatic Normal-To/Orthographic framing

The session and shell SHALL support starting sketches hosted directly on selected
cardinal planar faces (`sketch.begin { on_face: true }` and `"Sketch on face"` inside
the planar-face `viewport:menu`), automatically orienting the camera `Normal-To` the
sketch plane in `Orthographic` projection on entry and restoring the prior camera upon
`sketch.close` or `sketch.cancel`, while honoring `CREATE_PROFILE` `at` offsets without
lateral auto-placement shift.

#### Scenario: Sketching on a selected planar face extrudes flush and restores camera

- **WHEN** a user selects a cardinal planar face on an existing body, opens `viewport:menu` (`viewport:menu:sketch`), enters sketch mode (`on_face: true`), and commits a profile of depth `D`
- **THEN** the camera aligns `Normal-To` the face in `Orthographic` mode while sketching, the resulting solid extrudes flush from that face outward (`Placement::default()` and exact `at` offset), `sketch.close` restores the pre-sketch camera, and non-cardinal tilted faces or missing face selections return clear refusals

### Requirement: Sketch drawing tools (`Line`, `Rect`, `Circle`, `Arc`), plane switching, and step undo

The sketch command surface and `sketch:bar` HUD SHALL provide `Line`, 2-click `Rect`,
center-radius `Circle`, segment `Arc`, pre-point `XY`/`XZ`/`YZ` plane switching
(`sketch.plane`), and `Backspace` / `sketch.undo_point` vertex/arc removal while keeping
all legacy sketch handles intact and keeping `sketch:bar` clear of the top-right `ViewCube`.

#### Scenario: Rect/Circle creation, plane switching, and step undo work deterministically

- **WHEN** a user switches between `Line`, `Rect`, and `Circle` tools, changes empty sketch plane via `sketch.plane`, or steps back with `sketch.undo_point` / `Backspace`
- **THEN** `Rect` produces a valid 4-corner CCW extrusion, `Circle` produces an exact 2-semicircle cylindrical solid matching `πr² × depth`, `sketch.plane` succeeds only before points exist and updates the aligned camera, and `sketch.undo_point` removes the latest point or armed/attached arc without aborting the sketch

### Requirement: On-canvas live dimension tags and direct keyboard numeric entry

While sketching, the viewport SHALL paint closed shape previews (`Rect` and `Circle`) in
`sheet()`, display non-blocking live dimension tags (`sketch:dim`) for active segment
lengths, rectangle extents, and circle radii, and accept direct numeric entry
(`sketch.input` and keyboard `sketch:typed` buffer) with two-stage `Escape`/`Backspace`.

#### Scenario: Live canvas dimension pill and numeric keyboard entry place exact geometry

- **WHEN** an active sketch has an anchor point and live cursor or typed numeric input (`"12"`, `"8x4"`, `"4.5"`)
- **THEN** `sketch:dim` renders exact current geometry measurements on canvas, `sketch:typed` previews buffered keystrokes (`commit: false`), and committing applies exact segment length, `W × H` rectangle, or radius `R` circle dimensions with two-stage `Backspace`/`Escape` handling

### Requirement: 3D Direct Manipulation Gizmos (`Dimension` & `Move` triad)

The desktop shell SHALL display screen-constant 3D manipulation handles (`gizmo:*`) for an
active pending build, open parameterizable task card, or selected committed body in
`Dimension` or `Move` mode (`ui.gizmo_mode` / `G` / `nav:gizmo`), supporting interactive
ray-axis pointer drags and agent-driven `ui.gizmo_drag` edits with single-step undo grouping
on committed features and live `gizmo:badge` readouts.

#### Scenario: Dragging Dimension arrows and Move triad updates geometry in one undo step

- **WHEN** a committed body is selected, `ui.gizmo_drag` drags `gizmo:above` by `+4.0`, and then `ui.gizmo_mode` switches to `move` (`G`) and `ui.gizmo_drag` drags `gizmo:move:x` by `+6.0`
- **THEN** `observe.handles` exposes non-overlapping `gizmo:*` tip handles outside the body center, each drag updates the body dimension/placement accurately, and each committed edit reverts cleanly in a single `doc.undo` step

### Requirement: Live Pre-Commit Task Preview and Refusal Feedback

While a preview-capable task card is open, the shell SHALL evaluate candidate parameters against a cloned scratch session without mutating document revision or undo history, render live preview solids or tool wireframes unless toggled off via `ui.task_preview`, highlight conflicts on pre-commit refusal, and bind viewport picking to committed geometry.

#### Scenario: Live task preview renders valid edits, flags impossible parameters before commit, and leaves revision untouched

- **WHEN** `ui.task` opens `doc.fillet` on a body and adjusts `radius` smoothly and then to an oversized value before cancelling or opening `doc.boolean` (`difference`)
- **THEN** valid values update live preview geometry without incrementing `session.revision()`, oversized values enter `Refused` state highlighting the conflicting entity pre-commit, toggling `ui.task_preview` shows/hides the preview without mutating the document, and `ui.task_commit` produces the exact final solid

### Requirement: Task Card × Viewport Selection Slot UX

Opening a parameterized task SHALL auto-switch and restore the viewport `PickFilter` unless overridden manually via `select.filter`, color-code selection slot roles in the viewport, expose slot focus/clear controls (`ui.task_slot`, `task:edges`, `task:slot_clear:*`), and mount a top-center floating `task:banner`.

#### Scenario: Task slot filtering, role guidance banner, and clear controls round-trip cleanly

- **WHEN** `doc.fillet` or `doc.boolean` opens from `PickFilter::Both`
- **THEN** `doc.fillet` switches to `Edges` and publishes `task:banner` + `task:edges`, `ui.task_slot` can focus or clear `edges`, `doc.boolean` distinguishes Target vs Tool slots, and cancelling or committing restores the prior `PickFilter`

### Requirement: Viewport Window and Crossing Marquee Selection

The viewer and shell SHALL provide geometric `MarqueeMode::{Window, Crossing}` selection
via `Pick::in_rect` / `Selection::apply_box`, `select.box`, and toggleable `select.box_mode`
(`W` / `nav:box_select` / `View > Selection`), where left-to-right drags require full screen
containment (`Window`, solid accent overlay) and right-to-left drags match contained or
intersected geometry (`Crossing`, dashed green overlay) without interfering with left-drag
orbit or single-click selection.

#### Scenario: Window and Crossing boxes select bodies and batch-select fillet edges

- **WHEN** a user activates box-select (`select.box_mode` / `W` or `Shift`/`Alt` drag) and drags left-to-right (`Window`) over one of two bodies or right-to-left (`Crossing`) across multiple edges under `Edges` filter
- **THEN** `Window` selects only fully enclosed entities, `Crossing` selects enclosed or intersected entities (including all four vertical edges of a prism in one drag for `doc.fillet`), and `Escape` exits `box_select_mode` cleanly before clearing selection

### Requirement: 3-Point Studio Shading, Ground Contact Shadow, and Viewport Material Presets

The GPU viewport renderer and session command surface SHALL render solids with 3-point
key/fill/Fresnel-rim studio lighting and `+Y` hemisphere bounce, SHALL support an optional
soft ground contact shadow quad beneath opaque shaded bodies when sectioning is inactive,
and SHALL provide display-only `view.material` presets (`clay`, `aluminum`, `slate`,
`acrylic`) exposed under `View > Display` without altering fixed chrome heights or document
undo history.

#### Scenario: Material presets switch viewport look without mutating document history or chrome bounds

- **WHEN** a solid body is displayed and `view.material` is invoked or pressed via `View > Display` (`toolbar:view.material:clay`, `toolbar:view.material:aluminum`, `toolbar:view.material:slate`, `toolbar:view.material:acrylic`)
- **THEN** `ViewState::material` updates to the chosen preset (`clay` default), the GPU studio shader renders distinct material albedo/specular/Fresnel-rim luminance profiles, `toolbar:view.material:<active>` highlights as current, `session.revision()` and undo/redo history remain unchanged, and fixed shell chrome heights (`136 px` top, `66 px` bottom) do not grow

#### Scenario: Ground shadow and CPU fallback behave cleanly across modes and headless adapters

- **WHEN** `ground_shadow` is enabled on opaque shaded solids vs. in `SeeThrough` / `Wireframe` / active section modes or when no GPU adapter is available
- **THEN** opaque unsectioned GPU shaded frames render a soft feathered contact shadow on the horizontal ground plane beneath the model while `SeeThrough`, `Wireframe`, and active section passes omit the ground shadow, default `Clay` maintains smooth curved-wall luminance ramps, and CPU fallback keeps rendering solid faces from theme tokens without failing `view.material`

### Requirement: Solid Stencil-Buffered Hatched GPU Section Cap

When live GPU sectioning (`view.section`) is enabled on opaque shaded solids, the GPU
renderer SHALL seal sliced closed solid interiors using a two-sided `Depth24PlusStencil8`
stencil parity pass and a world-space 45° diagonal hatched cross-section cap that preserves
through-holes and internal voids rather than leaving hollow openings.

#### Scenario: Section plane seals a closed solid with world-space 45° hatching and leaves through-holes open

- **WHEN** `view.section` slices across a closed solid containing a through-hole or internal void in `Shaded` or `ShadedEdges` mode
- **THEN** pixels inside solid cross-sections are filled by the anti-aliased world-space 45° hatched `section_cap` pass locked to the clip plane basis, while pixels inside the through-hole or internal void retain stencil `0` and remain open to reveal interior walls or background behind the cut

#### Scenario: Non-opaque modes and picking remain unaffected by section capping

- **WHEN** `view.section` is active in `Wireframe` or `SeeThrough` mode, on CPU fallback without GPU, or during `Renderer::pick`
- **THEN** `Wireframe` and `SeeThrough` omit solid section caps, CPU fallback avoids fabricating unclipped caps, and GPU identity picking (`pick_depth` `Depth32Float`) continues returning exact visible face identities

### Requirement: True 3D wgpu Gizmo Pipeline with Perspective Foreshortening and Depth/X-Ray Cueing

When GPU rendering is available, the viewport SHALL render `Dimension` arrows (3D cylinder
shaft, 3D tapered cone head, and anchor collar), `Move` triad (3D arrows and 3D hub sphere),
and `Rotate` rings (3 orthogonal RGB 3D tori and active drag sector sweep) through a
dedicated 3D wgpu gizmo pipeline with camera-distance sizing, true 3D perspective
foreshortening, studio shading, and two-pass depth/X-ray cueing, retaining 2D vector
rendering only as a non-GPU fallback.

#### Scenario: 3D gizmo primitives preserve color channels, perspective foreshortening, and X-ray depth cueing

- **WHEN** the GPU renderer draws `GizmoMeshKind::{Arrow, Hub, Ring}` primitives alongside scene solids
- **THEN** world-aligned X, Y, and Z primitives present red, green, and blue respectively in the host’s negotiated texture format, an arrow tilted toward the camera foreshortens in screen span relative to a perpendicular arrow of equal world length, portions in front of solids render opaque with 3D studio shading, and portions behind solids render softly translucent through the `gizmo_xray` pass

#### Scenario: Interactive hitboxes remain synchronized and 2D paint_gizmos serves as non-GPU fallback

- **WHEN** the shell renders active gizmos on a GPU-capable host vs. a host without a GPU adapter
- **THEN** both paths publish matching interactive `gizmo:*` hitboxes and `gizmo:badge` positions for pointer input and `observe.handles`, the GPU path avoids duplicate 2D arrow/ring strokes over the 3D render, and the non-GPU path falls back cleanly to 2D `paint_gizmos`

### Requirement: 3D Rotate Gizmo (`GizmoMode::Rotate`) and Inline 3D Numeric Input

`ui.gizmo_mode` (`g` / `nav:gizmo`) SHALL support four modes (`dimension`, `move`,
`rotate`, `off`) cycling through all four on repeated `g` / `nav:gizmo` invocations;
`Rotate` mode SHALL expose three orthogonal RGB rings driving `tilt` (X), `roll` (Y),
and `spin` (Z) with ray-plane angular dragging, `Shift` 15° snapping, live sweep/degree
readout, and single-step undo; and clicking a gizmo handle (`<= 3 px`) or clicking
`gizmo:badge` SHALL open `gizmo:inline_input` backed by `ui.gizmo_set`.

#### Scenario: Rotate mode cycles via `g`, drags placement angles with 15° Shift snap, and undoes in one step

- **WHEN** a committed body is selected, pressing `g` cycles `dimension -> move -> rotate -> off -> dimension`, and in `rotate` mode the user drags `gizmo:rotate:tilt`, `gizmo:rotate:roll`, or `gizmo:rotate:spin` (or invokes `ui.gizmo_drag`) with optional `Shift` / `snap: true`
- **THEN** `observe.handles` publishes the active `gizmo:rotate:*` handles, ray-plane dragging updates placement rotation with 15° increments when snapped while displaying live degree readout and GPU sector sweep, and the entire drag reverts in a single `doc.undo` step

#### Scenario: Click-to-edit opens gizmo inline numeric input and commits exact value via `ui.gizmo_set`

- **WHEN** a user clicks an active gizmo handle with drag distance `<= 3 px` or clicks `gizmo:badge`, types an exact numeric value into `gizmo:inline_input`, and presses `Enter` (or presses `Escape`)
- **THEN** `gizmo:inline_input` opens near the handle tip isolating keystrokes from viewport shortcuts; `Enter` executes `ui.gizmo_set { handle, value }` to apply the exact edit in one undo step and closes the box; `Escape` closes the box with zero document mutation; and `ui.gizmo_set` refuses empty handles, unknown handles, or non-finite values with structured errors

### Requirement: Sketch Re-Edit on Host Plane with In-Place Parameter Commit

The shell and session command surface SHALL allow re-entering any existing
`doc.create_profile` feature on its host sketch plane via `sketch.edit { id }` or
by double-clicking its row in Browser or History, loading its existing points,
arcs, plane offset, and extrusion depth, supporting vertex dragging and dimension
edits, and committing edits in-place via `doc.set_params` as one undoable step
that preserves feature identity and downstream features.

#### Scenario: Double-clicking or invoking sketch.edit re-opens the host sketch and commits in-place

- **WHEN** a `doc.create_profile` feature (including one created on an offset planar face with `at != 0.0` or referenced by a downstream `doc.occurrence`) is double-clicked in Browser (`tree:feature:{id}`) or History (`history:{id}`), or `sketch.edit { id }` is invoked
- **THEN** the shell enters sketch mode on the feature's host plane (`plane` and `at`) aligned `Normal-To` in `Orthographic` projection with the existing vertices, arcs, and `depth = below + above` loaded
- **AND** dragging a vertex on the canvas (or calling `sketch.move_vertex`) or changing depth/dimensions and committing via `sketch.close` updates the feature in-place via `doc.set_params` (with recomputed `width`/`height` span) in one undo step, preserving `feature.id`, downstream features, and refreshing dependent occurrences, while `doc.undo` restores the exact prior solid and `sketch.cancel` / `Escape` aborts without document mutation

#### Scenario: Invalid targets or self-crossing edits refuse cleanly without corrupting the model

- **WHEN** `sketch.edit` is invoked on an unknown `id` or a non-profile feature (such as `doc.create_body`, `doc.create_cylinder`, or fixture geometry), or a re-edited loop is dragged into a self-intersecting shape and `sketch.close` runs
- **THEN** `sketch.edit` refuses with a message naming the feature and its unsupported recipe kind without entering sketch mode, and a refused `sketch.close` keeps the active sketch open with the refusal reason visible and zero document or undo mutation

### Requirement: High-Frequency Sketch Tools, Construction Mode, Parallel Offset, and Edge Projection

`SketchTool` (`shell/sketch.rs`) and the sketch command surface SHALL provide
`CenterRect` (`center_rect`) and stadium `Slot` (`slot`, 2 arcs + 2 straight
segments) drawing tools, a construction-line toggle (`sketch.construction`)
excluded from solid extrusion while providing snap and constraint references,
closed-loop parallel offset (`sketch.offset { distance }`), and visible scene
body edge projection onto the active sketch plane (`sketch.project_edges`).

#### Scenario: CenterRect, Slot, construction toggle, parallel offset, and edge projection compose cleanly

- **WHEN** a user activates `center_rect` (`sketch.tool { tool: "center_rect" }`) or `slot` (`sketch.tool { tool: "slot" }`), toggles construction lines (`sketch.construction`), offsets a closed loop (`sketch.offset { distance }`), or projects visible scene body edges (`sketch.project_edges`)
- **THEN** `CenterRect` builds a 4-corner CCW loop centered at its first point, `Slot` builds a valid 4-point, 2-arc stadium profile (`cadio_model::Profile::slot` topology) that extrudes to an exact cylindrical-ended solid on `sketch.close`, construction lines and projected scene edges render as dashed snap/constraint references excluded from `doc.create_profile` / `doc.set_params`, and `sketch.offset` expands (positive) or contracts (negative) closed loops (straight or arc-bounded) while checking `Profile::check()` validity

#### Scenario: Degenerate offsets, construction-only closes, or missing projection targets refuse honestly

- **WHEN** `sketch.offset` receives zero/non-finite distance, runs without a closed loop, or contracts an arc/edge below minimum radius (`< 0.05`) or into self-intersection, OR `sketch.close` runs when only construction/projected geometry exists, OR `sketch.project_edges` names an unknown or hidden entity
- **THEN** the command returns a structured refusal explaining the geometric failure without mutating the open sketch points, arcs, or document

### Requirement: Lightweight 2D Geometric Constraints with Iterative Projection Solver, Glyphs, and Status Badge

Within `crates/cadio-app/`, the sketch HUD and `sketch.constrain` SHALL support
all nine 2D constraints — `Horizontal`, `Vertical`, `Equal`, `Concentric`,
`Distance(f64)`, `Parallel`, `Perpendicular`, `Fixed`, and `Tangent` — enforced
by a pure-Rust iterative projection solver during vertex drags and edits,
displaying on-canvas glyphs (`H`, `V`, `=`, `◉`, distance value, `∥`, `⊥`,
`Fix`, `T`) and an under-/fully-/over-constrained status badge in `sketch:bar`.

#### Scenario: Assigning 2D constraints enforces invariants during vertex drags and updates glyphs and DOF badge

- **WHEN** constraints (`Horizontal`, `Vertical`, `Equal`, `Concentric`, `Distance(f64)`, `Parallel`, `Perpendicular`, `Fixed`, `Tangent`) are assigned via `sketch:bar` controls or `sketch.constrain` and a vertex is subsequently dragged or moved via `sketch.move_vertex`
- **THEN** the iterative projection solver converges constrained vertices/arcs within `1e-6` tolerance (or surfaces `"Over-constrained"` cleanly without `NaN` when contradictory), preserves Wave 10 DOF assertions in `shell_ux_wave10.rs` (where unpinned `H+V+H+V+Distance(w)+Distance(h)` retains 2 translational DOF as `UnderConstrained(2)` while adding `Fixed` eliminates translation to `FullyConstrained` / `0 DOF`), on-canvas constraint glyphs (`sketch:constraint:{idx}` rendering `H`, `V`, `=`, `◉`, distance value, `∥`, `⊥`, `Fix`, or `T`) track the updated geometry anchors, and `sketch:constraint_status` updates deterministically between `"Under-constrained"`, `"Fully constrained"`, and `"Over-constrained"` based on constraint Jacobian rank (`2 * V - rank(J)`)

#### Scenario: Extended sketch:bar controls and canvas glyphs preserve 1280x720 zero-HUD-overlap and fixed chrome invariants

- **WHEN** `sketch:bar` mounts all 9 constraint controls (`sketch:constrain:{h,v,eq,concentric,dist,parallel,perpendicular,fixed,tangent}`) with active `∥`, `⊥`, `Fix`, and `T` canvas glyphs at `1280×720` (`1×`) and `3840×2160` (`2×`)
- **THEN** `sketch:bar`, `viewport:compass`, and `viewport:nav` remain pairwise disjoint inside the viewport and fixed top (`136 px` token sum) and bottom (`66 px`) shell chrome heights do not grow

#### Scenario: Invalid constraint assignments refuse clearly without altering sketch geometry

- **WHEN** `sketch.constrain` specifies an out-of-range segment/vertex index, non-positive or non-finite `Distance`, non-finite or half-specified `Fixed` coordinates, `Equal`/`Parallel`/`Perpendicular` across mismatched straight/arc geometry or identical segments, `Concentric` on non-arc segments, or `Tangent` without one straight `line` and one non-collinear `arc` segment
- **THEN** `sketch.constrain` returns a clear refusal naming the incompatibility and leaves existing sketch vertices, arcs, and constraints unchanged

### Requirement: Browser and History Double-Click Edit, Context-Menu Isolate, and Zoom to Feature

The Browser context menu (`tree:menu`) SHALL retain its five existing feature
actions while adding `Isolate` (`ui.isolate { id }` / `ui.unisolate` restoring
prior visibility without document mutation) and `Zoom to Feature`
(`view.zoom_feature { id }`), and double-clicking any feature row in Browser
(`tree:feature:{id}`) or History (`history:{id}`) SHALL invoke `sketch.edit`
for `doc.create_profile` features or select and focus editable parameters in
Properties for parametric features.

#### Scenario: Isolate and Zoom to Feature inspect single parts without mutating document or undo history

- **WHEN** a user invokes `Isolate` (`tree:menu:isolate` -> `ui.isolate { id }`) or `Zoom to Feature` (`tree:menu:zoom` -> `view.zoom_feature { id }`) on a visible body in a multi-body document with mixed hidden/visible features, and later invokes `ui.unisolate`
- **THEN** `ui.isolate` hides all other entities in the viewport without mutating `feature.hidden`, `session.revision()`, `session.undo_depth()`, or `session.is_dirty()`, `view.zoom_feature` frames `SceneEntity::bounds` cleanly in the camera without document mutation, `ui.unisolate` restores every feature's exact prior visibility, and `ui.isolate` / `view.zoom_feature` on unknown, non-geometry, or suppressed/hidden features refuse clearly

#### Scenario: Double-clicking Browser or History rows routes profile features to sketch edit and parametric features to edit focus

- **WHEN** a user double-clicks a `doc.create_profile` row vs. a parametric feature row (such as `doc.create_body` or `doc.create_cylinder`) in Browser (`tree:feature:{id}`) or History (`history:{id}`)
- **THEN** double-clicking a `doc.create_profile` feature enters `sketch.edit { id }` on its host plane, while double-clicking a parametric feature selects it and focuses its first editable `param:*` control in Properties (`param_focus`) without unintended document edits

### Requirement: 3D Red Interference Highlight Visualization and Display-Only Assembly Explode Factor

When `doc.fit`, `observe.clash`, or design-project clash inspection detects
interfering placed bodies, the GPU and CPU fallback viewport renderers SHALL
highlight all interfering bodies in 3D red (`Tokens::axis_x`), and the shell
and view commands SHALL provide a display-only `Explode Factor` (`0%..100%`,
`view.explode { factor }`, `explode:bar`) that radially offsets visible assembly
bodies/occurrences for visual inspection without mutating `Placement` or undo
history.

#### Scenario: Interfering bodies highlight in 3D red and clear when resolved

- **WHEN** two placed bodies or occurrences overlap and `doc.fit`, `observe.clash`, or a design check reports interference between them, and then one body is moved clear via `doc.place`
- **THEN** both GPU (`viewport_highlights`) and CPU fallback (`cpu_diagnostic_overlays`) render the interfering bodies with priority 3D red highlighting (`Tokens::axis_x`) while interference persists, and clear the red highlight deterministically as soon as the overlap is resolved

#### Scenario: Display-only Explode Factor radially separates assembly parts without mutating Placement or history

- **WHEN** an assembly containing multiple bodies or occurrences is inspected with `view.explode { factor: 50.0 }` or `view.explode { factor: 100.0 }` (or via `explode:bar`), and then reset with `view.explode { factor: 0.0 }`
- **THEN** `Session::build_scene()` radially offsets visible bodies/occurrences outward from the assembly centroid proportionally to `factor / 100.0`, `observe.ui` reports `explode`, every feature's persisted `Placement`, `session.revision()`, `session.undo_depth()`, `session.is_dirty()`, and saved `.cadio` program remain completely unchanged, `0.0` restores exact nominal placement, and values outside `0.0..=100.0` or non-finite values are refused

### Requirement: Viewport × Source Bidirectional Selection and Hover Linking

Selecting a body or face in the 3D viewport SHALL highlight and scroll its owning source
line (`source:line:{n}`) into view in `text_pane` or active `design_pane` (descending
through `Session::face_owner` for boolean/derived faces), and hovering a source line
(`source:line:{n}`) SHALL highlight the corresponding 3D body(ies) in the viewport
non-mutatingly without altering committed selection, revision, or undo history.

#### Scenario: Viewport body or boolean-face selection highlights and scrolls owning source line

- **WHEN** a user selects a committed body or picks a face on a boolean/derived body in the 3D viewport with `text_pane` open or a `cadio-design` project open in `design_pane`
- **THEN** the owning source line handle `source:line:{n}` (resolving to the operand statement's source line via `Session::face_owner` for boolean faces, or the creating record line in `text_pane`) highlights with theme accent tokens and scrolls into the visible viewport of the scrollable lines container
- **AND** design features generated inside a Rust `for` loop reveal and highlight the owning loop line (`loop_line`) without misattributing a single-instance line

#### Scenario: Hovering a source line highlights its 3D body without mutating selection or history

- **WHEN** the pointer hovers over `source:line:{n}` in `text_pane` or `design_pane` (or `ui.source_hover { line: Some(n) }` executes) and subsequently moves off the line
- **THEN** the owning 3D entity(ies) render with non-mutating hover preselection highlighting on both GPU (`viewport_highlights`) and CPU fallback (`sheet()`) paths while `Selection::picks()`, `session.revision()`, `session.undo_depth()`, and `session.is_dirty()` remain unchanged
- **AND** moving off the line or calling `ui.source_hover { line: None }` clears the source-hover highlight immediately without disturbing committed picks

### Requirement: Live Non-Mutating Source Numeric Literal Scrubbing and Preview

Numeric literals inside Document Program record lines in `text_pane`
(`source:literal:{line}:{nth}`) SHALL support interactive drag scrubbing and inline
numeric editing backed by `TaskPreviewCache` scratch evaluation, previewing updated 3D
geometry or pre-commit refusals live without mutating document revision or undo history,
committing in one undoable step on release or `Enter`, and reverting cleanly on `Escape`.

#### Scenario: Scrubbing a numeric literal previews 3D geometry live, commits in one step, and reverts on Escape

- **WHEN** `text_pane` is open on a Document Program and a user drags or edits `source:literal:{line}:{nth}` via pointer scrub or `ui.source_scrub` with `commit: false`
- **THEN** `TaskPreviewCache` evaluates the modified candidate program in a non-mutating scratch replay (`program::replay`), updating the 3D viewport preview geometry while `session.revision()`, `session.undo_depth()`, and `session.is_dirty()` remain unchanged
- **AND** releasing the drag or pressing `Enter` (`commit: true`) commits the edit as one undoable step (`doc.undo` restores both the previous 3D solid and the previous Document Program text), whereas pressing `Escape` (`ui.source_scrub_cancel`) restores the original `text_buffer` and committed geometry with zero document mutation

#### Scenario: Impossible scrubbed parameters surface refusal highlights without corrupting the document

- **WHEN** a scrubbed numeric literal in `text_pane` produces a syntax error or kernel refusal (such as an oversized fillet radius or zero dimension)
- **THEN** `TaskPreviewCache` enters `Refused` state, `source:preview_status` displays the exact refusal message, the conflicting entity highlights in `Tokens::axis_x`, and releasing or cancelling never corrupts `Session` or records a broken undo step

### Requirement: Reviewable Agent Patch 3D Diff Workbench (`doc.patch` / `doc.apply_patch`)

Invoking `doc.patch { path }` SHALL enter a non-mutating Pending Patch Review state
surfaced in `diff_pane` and `patch:bar` with GPU and CPU 3D diff overlays (`Tokens::ok`
added, `Tokens::axis_x` removed wireframe/wash, `Tokens::warning` modified), structured
`ΔV`, face/edge, parameter, and drift readouts, and one-click Accept (`patch:accept` /
`diff:patch_accept`) and Reject (`patch:reject` / `diff:patch_reject` / `Escape`).

#### Scenario: Pending Patch Review visualizes added, removed, and modified bodies with deltas and drift state

- **WHEN** `doc.patch { path }` evaluates a valid same-unit patch adding one body, removing another body, and changing a parameter on a third body
- **THEN** `Session` revision, undo depth, and document state remain unchanged while `diff_pane` opens and both GPU (`gpu_frame()`) and CPU (`sheet()`) render green (`Tokens::ok`) highlights on added geometry, red (`Tokens::axis_x`) wireframe/wash on removed geometry, and amber (`Tokens::warning`) highlights on modified geometry
- **AND** `diff_pane` displays `diff:patch_delta_volume` (`ΔV`), `diff:patch_delta_faces`, `diff:patch_delta_edges`, and per-parameter `before → after` rows (`diff:row:{id}:{parameter}`), and if the open document subsequently mutates or the patch carries initial drift, `diff:patch_drift` surfaces the divergence and disables `Accept`

#### Scenario: Accept applies reviewed patch in one undoable step while Reject or Escape dismisses cleanly

- **WHEN** a clean Pending Patch Review (zero drift) is confirmed via `patch:accept` or `diff:patch_accept` (`ui.patch_accept`), vs. dismissed via `patch:reject`, `diff:patch_reject`, or `Escape` (`ui.patch_reject` / `ui.escape`)
- **THEN** `Accept` executes `doc.apply_patch` recording one undoable step so a subsequent `doc.undo` restores both pre-patch 3D bodies and pre-patch Document Program text, and clears the diff overlays
- **AND** `Reject` or `Escape` dismisses the Pending Patch Review and clears all 3D diff overlays without mutating `session.revision()`, `session.undo_depth()`, or `Selection::picks()`, while `Accept` on a drifted patch refuses cleanly and keeps the review open

### Requirement: Interactive Agent Journal Timeline with Filters, Locate, and Guarded Undo

`agent_pane` SHALL render an interactive timeline supporting category filter pills
(`agent:filter:all`, `agent:filter:mutations`, `agent:filter:refused`), per-entry
**Locate** (`agent:locate:{index}` selecting and framing the entry's target body via
`select.entity` + `view.zoom_feature`), and a guarded **Undo** button
(`agent:undo:{index}` via `ui.agent_undo`) enabled strictly for the latest reversible,
un-superseded agent mutation and refusing out-of-order undo cleanly.

#### Scenario: Agent timeline filters entries and locates target geometry

- **WHEN** the agent channel records a mix of read-only queries, mutating commands (such as `doc.create_body` or `doc.fillet`), and refused calls, and the user presses `agent:filter:mutations` or `agent:filter:refused`, then presses `agent:locate:{index}` on a mutating entry
- **THEN** `agent_pane` filters visible `agent:row:{index}` entries strictly to the chosen category (`agent:filter:all` restores all entries)
- **AND** activating `agent:locate:{index}` selects the target entity (`select.entity`) and frames its world bounds (`view.zoom_feature`) without mutating the document, while Locate on a deleted, hidden, or suppressed target refuses clearly

#### Scenario: Guarded Undo reverts only the latest un-superseded agent mutation and refuses out-of-order undo

- **WHEN** an agent applies mutation A (`rev 0 -> 1`) and `agent:undo:{index}` (`ui.agent_undo`) runs immediately vs. after a subsequent human or agent edit B (`rev 1 -> 2`)
- **THEN** when A is still the latest mutation (`entry.revision_after == session.revision()`), `ui.agent_undo` reverts A in one undo step (`doc.undo`) and advances revision so A cannot be double-undone
- **AND** once edit B moves `session.revision()` past A (`revision_after != session.revision()`), A's `agent:undo:{index}` control is disabled and invoking `ui.agent_undo` for A refuses cleanly with an out-of-order guard message without undoing B or corrupting history

### Requirement: Structured P5 Refusal Fallback Cards with Actionable Recovery

Kernel and session `Refused` outcomes SHALL render as structured actionable P5
refusal fallback cards (`outcome:refusal_card`, preserving `panel:refusal`) displaying
the exact refusal reason, affected command and entity, and concrete recovery actions
(`"Open in Task Card"`, `"Reduce parameter 50%"` when a positive numeric parameter
drove the refusal, `"Locate target"`, and `"Dismiss"`) aligned with `docs/roadmap.md` P5.

#### Scenario: Numeric refusal surfaces actionable recovery card and resolves via 50% reduction or Task Card

- **WHEN** a command with a positive numeric parameter (such as `doc.fillet` with an oversized `radius` or `doc.shell` with an oversized `wall`) is refused by the kernel or session
- **THEN** `outcome:refusal_card` renders alongside `panel:refusal` displaying the exact refusal sentence, affected command (`outcome:refusal:command`), affected entity (`outcome:refusal:entity`), and enabled recovery controls `outcome:refusal:open_task`, `outcome:refusal:reduce_50`, `outcome:refusal:locate`, and `outcome:refusal:dismiss`
- **AND** pressing `outcome:refusal:reduce_50` halves the numeric parameter and re-evaluates/applies the command (resolving the refusal on valid geometry or updating the card with the reduced value), pressing `outcome:refusal:open_task` opens `ui.task` pre-filled with the failed parameters, pressing `outcome:refusal:locate` selects and frames the target body, and pressing `outcome:refusal:dismiss` (`ui.dismiss_refusal`) clears the refusal card without mutating the document

#### Scenario: Non-numeric or targetless refusals omit inapplicable recovery controls cleanly

- **WHEN** a command refuses without a positive numeric parameter or without a valid scene target (such as `doc.delete_features` with nothing selected or `doc.import_step` on a missing file)
- **THEN** `outcome:refusal_card` displays the exact refusal reason and `"Dismiss"` (`outcome:refusal:dismiss`) while omitting `"Reduce parameter 50%"` (and `"Locate target"` when no drawn target exists) rather than offering inapplicable or fabricated edits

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

### Requirement: Off-thread cancellable document rebuild scheduler with monotonic generation and coalescing

`session::rebuild::RebuildScheduler` and `replay_document_cancellable` SHALL run
document evaluation off the UI thread with zero `gpui` imports in `session/`,
SHALL drop stale progress and completions via a monotonic `u64` generation
counter, SHALL stop mid-flight via `Arc<AtomicBool>` (`RebuildSink::is_cancelled()`)
preserving prior state untouched, and SHALL coalesce unstarted queued rebuilds.

#### Scenario: Monotonic generation counter drops stale completions and coalesces unstarted bursts

- **WHEN** an initial slow rebuild (generation `1`) is running off-thread and multiple newer rebuild requests (`2..=N`) arrive rapidly before the worker pops the next pending job
- **THEN** `RebuildScheduler` raises the running generation's cancellation flag, overwrites the single pending slot so intermediate unstarted requests (`2..N-1`) are coalesced rather than executed sequentially, drops any progress or completion belonging to superseded generations (`< N`), and applies only the final generation `N` cleanly

#### Scenario: Cooperative cancellation stops mid-flight replay and preserves prior evaluated state

- **WHEN** `replay_document_cancellable` is running an evaluation off-thread and `RebuildSink::is_cancelled()` becomes `true` (via `RebuildScheduler::cancel` or `ui.rebuild_cancel`) before completion
- **THEN** `replay_document_cancellable` aborts cleanly at the next record boundary or delay slice returning `RebuildError::Cancelled`, drops any stale worker completion for that generation, and leaves the active session's prior evaluated features, 3D scene, `revision()`, `undo_depth()`, and `is_dirty()` completely unchanged

#### Scenario: Failed off-thread evaluation preserves the prior valid document

- **WHEN** `RebuildScheduler` or `ui.rebuild_async` evaluates a syntactically valid program whose later record refuses in the kernel or triggers an identity mismatch
- **THEN** the background evaluation returns a structured failure without mutating the active session's prior evaluated features, 3D scene, `revision()`, or `undo_depth()`, and surfaces the refusal cleanly

### Requirement: Closed-schema async rebuild commands, observe.ui telemetry, and non-growing status bar controls

The registry SHALL expose closed-schema `.off_tile()` commands
`ui.rebuild_async { text?: String, delay_ms?: u64 }` (`delay_ms` capped at
`5000 ms`) and `ui.rebuild_cancel {}` with zero path parameters;
`RebuildProgress` (`generation`, `phase`, `completed`, `total`,
`active_feature`, `elapsed_ms`) SHALL surface via `observe.ui` (`UiInfo::rebuild`)
and `status:rebuild` / `status:rebuild_stop` inside the `28 px` status bar.

#### Scenario: Async rebuild reports progress to observe.ui and status:rebuild, and ui.rebuild_cancel stops via status:rebuild_stop

- **WHEN** `ui.rebuild_async` starts a multi-step rebuild with deterministic `delay_ms` (capped at `5000 ms` even when a larger integer is passed)
- **THEN** `observe.ui` reports `rebuild` telemetry (`generation`, `phase`, `completed`, `total`, `active_feature`, `elapsed_ms`), `status_bar` renders `status:rebuild` and `status:rebuild_stop` within the existing `28 px` status bar (`66 px` bottom chrome, `136 px` top token sum) without overlapping `status:unit`..`status:mode`
- **AND** activating `status:rebuild_stop` or invoking `ui.rebuild_cancel {}` cancels the in-flight rebuild, clears `status:rebuild` and `status:rebuild_stop` back to idle, and preserves the prior evaluated document and scene unchanged

#### Scenario: Async rebuild commands satisfy closed schemas, path policy, negative controls, and session layering

- **WHEN** `ui.rebuild_async` and `ui.rebuild_cancel` schemas, negative controls, and `just ui-layering` are checked
- **THEN** both commands declare `.off_tile()`, `Group::System`, non-recording, closed `params_schema` and `result_schema` (`additionalProperties: false`), and zero file-path parameters (preserving `scoped_commands`), blank/invalid `text` or unknown commands refuse before spawning background work, idle `ui.rebuild_cancel {}` returns `cancelled: false` without mutation, and `crates/cadio-app/src/session/` contains zero `gpui`, `winit`, `wgpu`, or `raw_window` references

### Requirement: Multi-resolution layout invariants across 1280x720, 1440x900, and 3840x2160 in dark and light themes

Across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) window
configurations in both dark and light themes, the desktop shell SHALL preserve
fixed top (`136 px`) and bottom (`66 px`) chrome heights, a vertically unclipped
ribbon with horizontal scrolling for overflow, visible docks (`>= 148 px`),
a usable viewport (`height > 400 px`),
non-overlapping status bar segments, and zero pairwise overlap across active
viewport HUD overlays.

#### Scenario: Chrome, docks, ribbon, viewport, and HUD overlays remain legible and non-overlapping across 1280x720, 1440x900, and 3840x2160

- **WHEN** the desktop shell renders at `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`, `1920×1080` logical at `scale = 2.0`) in both dark and light themes with `Model`/`View`/`Inspect` ribbon tabs and active viewport HUD bars (`viewport:compass`, `nav:*`, `section:bar`, `measure:bar`, `explode:bar`, `task:banner`, `patch:bar`, `sketch:bar`, and active `status:rebuild`/`status:rebuild_stop`)
- **THEN** top token heights remain `136 px` (`viewport.y == 136 px`), bottom chrome remains `66 px` (`history` `38 px` + `status_bar` `28 px`), `card:browser.width >= 148 px` and `panel:properties.width >= 148 px`, `viewport.height > 400 px`, ribbon sections fit vertically without clipping (`<= 68 px`), status bar handles stay left-to-right non-overlapping, and visible viewport HUD overlays have zero pairwise bounding-box overlap

#### Scenario: The default workbench retains the GPUI layout at 1× scale

- **WHEN** Bolted Flange is open in the Model workbench at a `1440×900` client area
- **THEN** the browser is `208 px` wide, the Inspector is `244 px` wide, each divider is `5 px` wide, and the viewport starts at `(213, 136)` and measures `978×698 px`
- **AND** the app bar orders Open, Save, Export, Undo, Redo and document tabs from left to right with the theme and command search right-aligned, and the viewport retains a right-aligned compass and centered navigation strip

### Requirement: Large-scene GPU mesh-generation reuse across camera orbit and hover updates

On a 50-body GPU scene, pure camera orbit (`view.orbit`) and hover preselection
(`select.hover_at` / `select.hover_entity`) updates SHALL reuse the uploaded
`gpu::Mesh` (`Shell::gpu_mesh_generation()` unchanged) without re-tessellating
unchanged geometry, while geometry mutations invalidate and advance
`gpu_mesh_generation()`.

#### Scenario: 50-body scene reuses GPU mesh generation across orbit and hover and invalidates on edit

- **WHEN** a 50-body document renders on a GPU-capable host and processes repeated `view.orbit` and `select.hover_at` / `select.hover_entity` updates vs. adding or modifying a body
- **THEN** `Shell::gpu_mesh_generation()` remains identical across orbit and hover frames (zero re-tessellation or re-upload of unchanged geometry), advances strictly when document geometry mutates, and returns `None` cleanly on hosts without a GPU adapter

### Requirement: Closure traceability for deliver-gpui-cad-shell tasks 3.7 and 6.2

Completing Wave 12 async rebuild scheduling/cancellation and multi-resolution
verification SHALL close `openspec/changes/deliver-gpui-cad-shell/tasks.md`
items `3.7` (backed by automated scheduler and shell tests) and `6.2` (backed by
recorded `1280×720` and `3840×2160` live smoke QA covering one driver-driven
session and one manual interaction session with executed build, GPU, and
compositor provenance).

#### Scenario: Automated tests and live multi-resolution smoke QA close baseline tasks 3.7 and 6.2

- **WHEN** Wave 12A (`tests/ui_ux/`), Wave 12B (`tests/ui_ux/`), and Wave 12 live smoke QA (`1280×720` and `3840×2160` driver and manual sessions) pass
- **THEN** `openspec/changes/archive/2026-11-24-deliver-gpui-cad-shell/tasks.md` items `3.7` and `6.2` are marked completed (`[x]`) with exact test names and platform verification recorded in the change tasks and `docs/evidence/`

### Requirement: Pure-Rust 9-constraint 2D solver promoted to session::sketch_constraints

`crates/cadio-app/src/session/sketch_constraints.rs` SHALL own the pure-Rust 2D
constraint types and solver with zero `gpui`, `winit`, `wgpu`, or `raw_window`
dependencies (`just ui-layering`), retaining
`crates/cadio-app/src/shell/sketch_constraints.rs` as a thin re-export during
transition.

#### Scenario: session::sketch_constraints compiles free of windowing dependencies and solves all 9 kinds

- **WHEN** `just ui-layering` and `session::sketch_constraints` unit tests inspect module dependencies and evaluate `Parallel`, `Perpendicular`, `Fixed`, `Tangent`, and all 5 Wave 10 constraints
- **THEN** `crates/cadio-app/src/session/` contains zero `gpui`, `winit`, `wgpu`, or `raw_window` references, `shell::sketch_constraints` re-exports `session::sketch_constraints`, unpinned `H+V+H+V+Distance(w)+Distance(h)` reports `UnderConstrained(2)` while adding `Fixed` reaches `FullyConstrained (0 DOF)`, explicit `anchored_vertices` tests continue passing unchanged, and `Parallel`/`Perpendicular`/`Tangent` converge within `1e-6` (and report `OverConstrained` with finite coordinates on conflicts)

### Requirement: First-class Document Program persistence via recorded doc.set_constraints

Without modifying `cadio-model`, `session::Feature` SHALL persist
`sketch_constraints` (`Session::sketch_constraints`, `Session::set_constraints`),
and the registry SHALL register closed-schema `.recorded()`,
`.on_selection("id")`, `.off_tile()` command `doc.set_constraints` storing
tagged JSON constraint objects in canonical `.cadio` text across replay,
`doc.compare`, `doc.patch`, and `observe.document`.

#### Scenario: doc.set_constraints persists tagged constraints, drives 3D geometry, replays, diffs, patches, and clears cleanly

- **WHEN** `doc.set_constraints { id, constraints }` attaches valid constraints (`{"kind":"distance","a":0,"b":1,"value":40.0}`, `{"kind":"fixed","vertex":0,"x":0.0,"y":0.0}`, `{"kind":"concentric","a":...,"b":...}`, `{"kind":"tangent","line":...,"arc":...}`, etc.) to a `doc.create_profile` feature, followed by `doc.save` -> `doc.open` / `doc.load_text` / `program::replay` / `ui.rebuild_async`, `doc.compare`, `doc.patch` / `doc.apply_patch`, `observe.document`, and `doc.set_constraints { id, constraints: [] }`
- **THEN** `.cadio` canonical text records readable tagged JSON constraint objects, `Session::set_constraints` re-solves the profile and rebuilds the 3D `Body` (so changing a constraint via `doc.set_constraints` or accepting a `doc.patch` drives 3D geometry and volume deltas), `doc.compare` surfaces `"constraints"` changes, `observe.document` publishes `FeatureInfo::constraints` (`skip_serializing_if = "Vec::is_empty"`), clearing with `constraints: []` removes stored constraints cleanly, and `the_scoped_commands_are_the_reviewed_ones` + closed schemas hold

#### Scenario: Over-constrained, invalid-geometry, or non-profile doc.set_constraints calls refuse without mutation

- **WHEN** `doc.set_constraints` targets an unknown feature ID, a non-profile feature (`doc.create_body`, `doc.create_cylinder`, or fixture), `OverConstrained` constraints, out-of-range/incompatible constraints, or solved vertices producing an invalid/self-crossing profile
- **THEN** `doc.set_constraints` refuses with an explanatory error leaving `Session::features()`, `Session::sketch_constraints(id)`, `revision()`, `undo_depth()`, `is_dirty()`, and `program()` completely unchanged

### Requirement: Persistent sketch constraints across sketch.edit, sketch.close, and 1-step undo coalescing

`Shell` SHALL remove ephemeral `Shell::sketch_constraints`, `sketch.edit` SHALL
load persisted constraints from `Session::sketch_constraints(id)`, and
`sketch.close` SHALL persist or clear constraints via `doc.set_constraints`
grouped with `doc.create_profile` or `doc.set_params` through
`Session::coalesce_last_undo_step` as a single undoable step.

#### Scenario: Closing a constrained sketch and re-editing persists across reopen and reverts in one undo step

- **WHEN** a user draws or edits a profile with constraints, commits via `sketch.close`, opens a new session from `doc.save` -> `doc.open`, re-enters `sketch.edit { id }`, and later invokes `doc.undo` followed by `doc.redo`
- **THEN** `sketch.close` commits geometry and `doc.set_constraints` in **one** undo step (`undo_depth` increases by `1`), `sketch.edit` loads all persisted constraints (without relying on `Shell::sketch_constraints`) across both in-session re-edit and saved-file reopen, clearing all constraints and closing updates `doc.set_constraints` with `[]`, `doc.undo` reverts both the geometry edit/creation and persisted constraints in one step, and `doc.redo` restores both geometry and persisted constraints cleanly

### Requirement: Bidirectional text_pane feature linking and live source scrub for doc.set_constraints

`text_pane` SHALL bidirectionally link `doc.set_constraints` lines
(`source:line:{n}`) with their owning feature and SHALL expose live
non-mutating `ui.source_scrub` on `Distance` (`value`) and `Fixed` (`x`, `y`)
scalar numeric literals (`source:literal:{line}:{nth}`) driving the 3D preview
solid live via `TaskPreviewCache`.

#### Scenario: Selecting feature highlights doc.set_constraints line, hovering highlights body, and scrubbing Distance/Fixed drives 3D preview

- **WHEN** `text_pane` is open on a Document Program containing a `doc.create_profile` feature and its `doc.set_constraints` record, the user selects the feature in the 3D viewport, hovers the `doc.set_constraints` `source:line:{n}`, and scrubs a `Distance` (`value`) or `Fixed` (`x`/`y`) `source:literal:{line}:{nth}` pill via `ui.source_scrub { commit: false }` vs. `commit: true` or `Escape`
- **THEN** selecting the feature highlights both the creating line and its `doc.set_constraints` line in `text_pane`, hovering the `doc.set_constraints` line highlights the owning 3D body non-mutatingly without changing selection/revision/undo, scrubbing `Distance` or `Fixed` literals updates the 3D preview solid live while keeping `session.revision()`, `session.undo_depth()`, and `session.is_dirty()` untouched (excluding topology index integers from scrub pills), an `OverConstrained` or invalid scrub surfaces `source:preview_status` with `Tokens::axis_x` highlights, `commit: true` commits in one undo step, and `Escape` (`ui.source_scrub_cancel`) reverts cleanly

### Requirement: Wave 13 live visual QA verification across 1280x720 and 3840x2160

Before closing Wave 13, live `CADIO_AGENT=1` desktop smoke sessions at
`1280×720` (`1×`) and `3840×2160` (`2×`) SHALL visually verify the 9-constraint
`sketch:bar` controls, crisp `∥`, `⊥`, `Fix`, `T` canvas glyphs, persisted
constraints surviving `doc.save` → `doc.open`, 1-step `doc.undo`/`doc.redo`,
and live `text_pane` `ui.source_scrub` on a `doc.set_constraints` literal with
zero HUD overlap and invariant `136 px` / `66 px` chrome.

#### Scenario: Live multi-resolution visual QA records executed build, GPU, compositor, and screenshot inspection

- **WHEN** Wave 13 QA builds `cadio` from the Wave 13B commit and executes driver-driven and manual-interaction sessions at `1280×720` and `3840×2160`
- **THEN** visually inspected screenshots (recorded under `docs/evidence/` and automated UI tests) confirm crisp `∥`, `⊥`, `Fix`, `T` glyphs, zero HUD/chrome overlap, `doc.save` → `doc.open` constraint persistence, 1-step undo/redo, and live constraint literal scrub 3D preview

### Requirement: Sketch ConstraintKind::Radius solver, glyph, and sketch:bar control

`session::sketch_constraints` SHALL implement `ConstraintKind::Radius { arc, value }` as the tenth 2D constraint with `R{value:.1}` canvas glyphs, Jacobian DOF accounting, and iterative circumcircle convergence, exposed on `sketch:bar` without breaking `136 px` / `66 px` chrome.

#### Scenario: Apply Radius constraint to an arc and verify convergence, DOF, and persistence

- **WHEN** `ConstraintKind::Radius { arc, value }` is applied via `sketch.constrain` or `sketch:bar` and committed via `sketch.close`
- **THEN** the solver adjusts the arc circumcircle to radius `value` within `1e-6`, updates Jacobian DOF rank, renders `R{value:.1}` on the canvas, and persists `{"kind":"radius","arc":...,"value":...}` via `doc.set_constraints` across `doc.save` / `doc.open` and 1-step `doc.undo`

#### Scenario: Refuse invalid or geometrically impossible Radius constraints

- **WHEN** `Radius` specifies a non-positive or non-finite value, an out-of-range or non-arc segment, or `2 * radius < chord` while arc endpoints are pinned
- **THEN** the solver or command refuses cleanly with a diagnostic reason and leaves sketch points, arcs, and document untouched

### Requirement: 3D edge reference projection and sketch trim/mirror utilities

The shell SHALL provide closed-schema, path-free `sketch.project_reference` projecting 3D linear and circular edges onto the active sketch plane as dashed reference geometry, a `Project 3D` control on `sketch:bar`, and pure-Rust segment trim and point-mirror sketch utilities.

#### Scenario: Project 3D linear and circular edges as sketch reference geometry

- **WHEN** `sketch.project_reference` or `Project 3D` on `sketch:bar` projects a visible 3D linear edge or coplanar circular edge onto the active sketch plane
- **THEN** linear edges project to `ProjectedSegment` and coplanar circles project to `ProjectedCircle` dashed reference geometry usable for snapping and `Concentric` constraints without extruding solid walls

#### Scenario: Trim intersecting segments and mirror sketch points cleanly

- **WHEN** the trim utility splits or trims a sketch segment at intersections or the mirror utility reflects points across a reference line
- **THEN** resulting coordinates are finite and geometrically exact, while unknown projection targets or invalid trim/mirror inputs refuse without mutating the sketch

#### Scenario: Extended sketch:bar Radius and Project 3D controls preserve chrome and HUD layout

- **WHEN** `sketch:bar` renders `Radius` and `Project 3D` controls alongside existing constraint controls at `1280×720` (`1×`) and `3840×2160` (`2×`)
- **THEN** `sketch:bar`, `viewport:compass`, and `viewport:nav` have zero pairwise bounding-box overlap and fixed top (`136 px` token sum) and bottom (`66 px`) chrome heights remain invariant

### Requirement: Closed-schema parameter commands and Unified Inspector parameters section

The registry SHALL expose `.off_tile()`, closed-schema, path-free `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, and `observe.parameters`, and the Unified Inspector Dock SHALL display `inspector:parameters` with evaluated values and formula badges on bound parameters.

#### Scenario: Set, bind, observe, and remove parameters with undo and formula badges

- **WHEN** `doc.set_parameter`, `doc.bind_parameter`, and `doc.remove_parameter` manage document parameters and bindings
- **THEN** each `doc.*` call records an undoable edit updating evaluated geometry, `observe.parameters` reports raw expressions, evaluated `f64` values, and bindings read-only, `inspector:parameters` lists parameters in the Unified Inspector Dock, and bound feature parameters show formula badges

#### Scenario: Parameter commands enforce closed schemas, zero paths, and clean refusals

- **WHEN** `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, or `observe.parameters` schemas are inspected or given cyclic expressions or missing targets
- **THEN** all four commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields (preserving `the_scoped_commands_are_the_reviewed_ones`), and invalid inputs refuse without mutating the document

### Requirement: Closed-schema doc.apply_rust_dsl and observe.ast_ownership commands

The registry SHALL expose `.off_tile()`, `#[serde(deny_unknown_fields)]`, zero-path commands `doc.apply_rust_dsl` (evaluating Rust DSL via `eval_rust_dsl`, replaying into `Session` in one atomic undo step, and preserving the user-authored Rust buffer and `AstBindingMap` across undo/redo) and read-only `observe.ast_ownership` returning ownership classifications and defining locations.

#### Scenario: Apply Rust DSL atomically in one undo step while preserving source buffer and ownership

- **WHEN** `doc.apply_rust_dsl { "source": ... }` executes valid Rust DSL and is followed by `observe.ast_ownership {}`, `doc.undo`, and `doc.redo`
- **THEN** geometry updates atomically in one undo step, `observe.ast_ownership` reports each parameter's classification and defining line, and `doc.undo` / `doc.redo` restore both prior geometry and the associated Rust buffer and `AstBindingMap`
- **AND** both commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields without modifying `the_scoped_commands_are_the_reviewed_ones`

#### Scenario: Refuse invalid Rust DSL without mutating Session geometry or undo history

- **WHEN** `doc.apply_rust_dsl` receives a Rust syntax error, unsupported DSL construct, or kernel-refused operation
- **THEN** it returns a structured error naming the diagnostic location and leaves existing 3D geometry, `Session::revision()`, `undo_depth()`, `is_dirty()`, and prior Rust buffer untouched

### Requirement: In-pane Rust DSL live editor with Apply and non-clobbering diagnostics

The Rust DSL view in `text:pane` SHALL provide an editable `source:rust:edit` buffer with Apply and `Ctrl+Enter` hot-reload via `doc.apply_rust_dsl`, surfacing inline parse/eval diagnostics with line/column locations on error without clobbering the active 3D geometry, `Session` revision, or undo history.

#### Scenario: Edit Rust DSL in-pane and hot-reload or surface inline diagnostics safely

- **WHEN** a user edits `source:rust:edit` in the `Rust DSL` tab and triggers Apply or `Ctrl+Enter`
- **THEN** valid edits invoke `doc.apply_rust_dsl` to update 3D geometry live in one undo step
- **AND** invalid edits keep the user's buffer open with an inline line/column diagnostic while preserving the previously valid 3D viewport geometry and `136 px` / `66 px` shell chrome

### Requirement: Strict AST ownership badges and click-to-jump across Inspector and Rust DSL tabs

Inspector parameter rows and Rust DSL source views SHALL surface read-only locked badges (`= <expr>` for `FormulaLocked` and `loop L<line>` for `LoopLocked`) enforcing Strict AST Ownership write-back rules, and clicking a locked badge or `SingleVar` binding SHALL jump to and highlight its defining line across Inspector and Rust DSL tabs.

#### Scenario: Display read-only formula and loop badges and jump to defining line on click

- **WHEN** a document evaluated via `doc.apply_rust_dsl` contains `DirectLiteral`, `SingleVar`, `FormulaLocked`, and `LoopLocked` inputs across `Inspector` and `Rust DSL` tabs
- **THEN** `FormulaLocked` inputs render read-only `= <expr>` badges and `LoopLocked` inputs render read-only `loop L<line>` badges that refuse direct scrub/edit write-back
- **AND** clicking a locked badge or `SingleVar` binding jumps to and highlights the defining `source:rust:line:{line}` in the `Rust DSL` tab while preserving `136 px` top / `66 px` bottom chrome

### Requirement: Closed-schema mate commands and observe.mates observation

The registry SHALL expose `.off_tile()`, `#[serde(deny_unknown_fields)]`, zero-path commands `doc.mate`, `doc.remove_mate`, `doc.set_mate_value`, and read-only `observe.mates` reporting mate definitions, kinds, anchors, and solved DOF values.

#### Scenario: Execute mate commands and query observe.mates with closed schemas

- **WHEN** `doc.mate`, `doc.set_mate_value`, `doc.remove_mate`, and `observe.mates {}` are called and their schemas inspected
- **THEN** `observe.mates` returns every active mate's `id`, `kind`, parent/child `TopologyAnchor`, and solved scalar/DOF state without mutating `Session`
- **AND** all four commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields without breaking `the_scoped_commands_are_the_reviewed_ones` or `just ui-layering`

### Requirement: Inspector mates rows in Browser and Inspector

The Browser/Inspector SHALL render `inspector:mates` rows listing active assembly mates with kind/anchor labels, scalar DOF readouts, and edit/remove controls while keeping `136 px` top and `66 px` bottom chrome invariant.

#### Scenario: Display inspector:mates rows and preserve fixed chrome heights

- **WHEN** an assembly document with one or more `doc.mate` entries opens in the desktop shell
- **THEN** `inspector:mates` renders a row per mate showing its identifier, `MateKind`, parent/child anchors, and current scalar/DOF value
- **AND** removing or editing a mate updates the tree and 3D placements while keeping `136 px` top and `66 px` bottom chrome heights intact

### Requirement: Interactive single-joint DOF preview committing in one undo step

For `Revolute` (angle) and `Slider` (offset) mates, dragging or scrubbing the `inspector:mates` DOF control SHALL preview the child subtree transform live without mutating `Session` history and SHALL commit `doc.set_mate_value` atomically in 1 undo step.

#### Scenario: Live Revolute or Slider DOF drag previews smoothly and commits in one undo step

- **WHEN** a user drags or scrubs a `Revolute` angle or `Slider` offset control in `inspector:mates` and releases to commit (or presses `Escape` to cancel)
- **THEN** mid-drag preview updates the viewport child subtree placement via `solve_mate_tree` without incrementing `Session::revision()`, `undo_depth()`, or `is_dirty()`
- **AND** releasing commits `doc.set_mate_value` in **1** undo step reverted cleanly by `doc.undo`, while cancelling restores the pre-drag placement unchanged

### Requirement: Reviewed closed-schema 3MF, DXF, and SVG export commands

The command registry SHALL provide `#[serde(deny_unknown_fields)]` export commands `doc.export_3mf`, `doc.export_dxf`, and `doc.export_svg` declaring `"format": "path"` parameters, listed in `scoped_commands`, and refusing invalid targets, unclosed meshes, or disallowed paths without side effects.

#### Scenario: Export 3MF, DXF, and SVG through reviewed scoped commands

- **WHEN** `doc.export_3mf`, `doc.export_dxf`, or `doc.export_svg` executes with an allowed output path on a valid document
- **THEN** the command writes the requested manufacturing file and returns structured export metadata
- **AND** `scoped_commands` matches the explicitly reviewed list (`the_scoped_commands_are_the_reviewed_ones`), unknown fields are rejected, and disallowed or relative paths refuse

### Requirement: Path-free read-only observe.hlr_projection command

The registry SHALL register a path-free, read-only `.off_tile()` `#[serde(deny_unknown_fields)]` command `observe.hlr_projection` returning `cadio-kernel::hlr` projection segments and bounds for a requested `ProjectionView` without mutating `Session` or requiring `allow_paths`.

#### Scenario: Query HLR projection without mutating session or scoped_commands

- **WHEN** `observe.hlr_projection` is invoked for a valid `ProjectionView` on a non-empty document
- **THEN** it returns projected `Visible`, `Hidden`, and `Silhouette` segments and 2D bounds deterministically while leaving `Session::revision()`, `undo_depth()`, and `is_dirty()` unchanged
- **AND** `observe.hlr_projection` declares `.off_tile()` and zero `"format": "path"` parameters

### Requirement: Ribbon File group 3MF, DXF, and SVG controls preserving chrome and zero IconName

The `Model` tab's `ribbon:section:File` group SHALL expose `toolbar:doc.export_3mf`, `toolbar:doc.export_dxf`, and `toolbar:doc.export_svg` backed by curated inline SVG `CadioIcon` entries with zero `IconName` usage, preserving `136 px` top and `66 px` bottom fixed chrome heights.

#### Scenario: Render File export controls within fixed shell chrome across resolutions

- **WHEN** the desktop shell renders the `Model` ribbon `File` section at `1280×720`, `1440×900`, and `3840×2160`
- **THEN** `toolbar:doc.export_3mf`, `toolbar:doc.export_dxf`, and `toolbar:doc.export_svg` publish non-overlapping bounds inside `ribbon:section:File` without `IconName`
- **AND** top chrome remains `136 px` (`viewport.y == 136 px`) and bottom chrome remains `66 px` with zero ribbon clipping

### Requirement: B-Rep face anchor derivation and doc.mate_from_picks command

`derive_topology_anchor` SHALL extract local `TopologyAnchor` frames directly from B-Rep planar and cylindrical faces, and the registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.mate_from_picks` (`{ id, parent_entity, parent_face, child_entity, child_face, kind }`).

#### Scenario: Derive anchors from planar and cylindrical B-Rep faces and create a mate in one undo step

- **WHEN** `doc.mate_from_picks` targets valid planar or cylindrical faces on two occurrences with a valid `MateKind`
- **THEN** `derive_topology_anchor` computes both `TopologyAnchor` frames from B-Rep `SurfaceDef::{Plane, Cylinder}` geometry and inserts the mate atomically in one undoable step
- **AND** `doc.mate_from_picks` declares `.off_tile()`, `additionalProperties: false`, and zero host path fields without breaking `the_scoped_commands_are_the_reviewed_ones`

#### Scenario: Refuse unsupported surface kinds or missing face picks without mutating the document

- **WHEN** `derive_topology_anchor` or `doc.mate_from_picks` targets a non-planar/non-cylindrical surface, unknown occurrence, or out-of-range face index
- **THEN** the call refuses with an explanatory diagnostic naming the entity or face and leaves the document, mate list, and undo history unchanged

### Requirement: Interactive 2-pick ui.mate_wizard and inspector:mate_wizard card

The registry and Inspector SHALL provide path-free `.off_tile()` `ui.mate_wizard` entering a 2-pick interactive face-selection workflow and mounting `inspector:mate_wizard` to choose `MateKind` and commit via `doc.mate_from_picks` or cancel cleanly.

#### Scenario: Complete 2-pick mate wizard flow and cancel cleanly on Escape

- **WHEN** `ui.mate_wizard` activates, the user picks a parent face and a child face in the 3D viewport, chooses a `MateKind` in `inspector:mate_wizard`, and commits (or presses `Escape` to cancel)
- **THEN** committing executes `doc.mate_from_picks` in one undoable step, updates child placement via `solve_mate_tree`, and closes `inspector:mate_wizard`
- **AND** cancelling or pressing `Escape` exits the 2-pick wizard without mutating the document or chrome heights (`136 px` / `66 px`)

### Requirement: Sketch trim, mirror, project_picked commands and sketch:bar controls

The registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `sketch.trim`, `sketch.mirror`, and `sketch.project_picked`, and `sketch:bar` SHALL expose `Trim` (`sketch:tool:trim`), `Mirror` (`sketch:tool:mirror`), and `Proj` (`sketch:project_pick`) preserving `1280×720` / `3840×2160` zero HUD overlap and `136 px` / `66 px` fixed chrome.

#### Scenario: Trim, mirror, and project picked 3D feature edges/faces inside active sketch

- **WHEN** a user invokes `sketch.trim`, `sketch.mirror`, or `sketch.project_picked` (or activates `sketch:tool:trim`, `sketch:tool:mirror`, `sketch:project_pick` on `sketch:bar`)
- **THEN** `sketch.trim` splits/trims the targeted segment at intersections, `sketch.mirror` reflects selected sketch geometry across the reference segment, and `sketch.project_picked` projects picked 3D feature faces/edges as dashed reference geometry excluded from extrusion
- **AND** invalid targets or non-projectable picks refuse cleanly without mutating active sketch points or document history

#### Scenario: Extended sketch:bar preserves multi-resolution HUD isolation and fixed chrome

- **WHEN** `sketch:bar` renders `sketch:tool:trim`, `sketch:tool:mirror`, and `sketch:project_pick` at `1280×720` (`1×`) and `3840×2160` (`2×`)
- **THEN** `sketch:bar`, `viewport:compass`, and `viewport:nav` maintain zero pairwise bounding-box overlap and fixed top (`136 px`) and bottom (`66 px`) chrome heights stay unchanged

### Requirement: Formula strings in sketch dimension and radius inputs binding parameters

Sketch dimension and radius inputs (`sketch.input` / `sketch:typed`) SHALL accept `=<expr>` formula strings (such as `=plate_w / 2`), resolve them against `Session::evaluated_parameters()`, apply the evaluated value, and record `! bind` upon `sketch.close`.

#### Scenario: Resolve sketch formula input via evaluated_parameters and persist ! bind on close

- **WHEN** a user enters `=plate_w / 2` into a sketch distance or radius input where `plate_w` exists in `evaluated_parameters` and commits via `sketch.close`
- **THEN** the sketch dimension/radius immediately evaluates to `plate_w / 2`, `sketch.close` records `! bind` targeting that parameter in the Document Program alongside the created/edited profile, and subsequent parameter updates recompute the geometry
- **AND** unknown parameter names, malformed formulas, or non-positive/non-finite results refuse cleanly without losing the open sketch

### Requirement: Multi-line cursor, selection, clipboard, and hot-reload in source:rust:edit

`source:rust:edit` SHALL track UTF-8 safe `rust_cursor` and `rust_anchor` selection, supporting `ArrowLeft/Right/Up/Down`, `Home/End`, `Shift+Arrow/Home/End`, `Backspace/Delete`, auto-indent `Enter`, `Tab` (4 spaces), `Ctrl+A/C/X/V`, `Ctrl+Enter` apply + hot reload, and click-to-position cursor.

#### Scenario: Navigate, select, indent, copy/paste, click-position, and Ctrl+Enter hot-reload Rust DSL

- **WHEN** `source:rust:edit` is active and the user clicks line `(L, col)`, navigates with `Arrow*`/`Home`/`End` or `Shift+` range selection, types `Enter`/`Tab`/`Backspace`/`Delete` or `Ctrl+A/C/X/V`, and triggers `Ctrl+Enter`
- **THEN** `rust_cursor` and `rust_anchor` update cleanly on UTF-8 boundaries, `Enter` preserves leading indentation, `Tab` inserts 4 spaces, clipboard shortcuts copy/cut/paste the selected span, and `Ctrl+Enter` runs `doc.apply_rust_dsl` hot reload atomically without dropping diagnostics on error

### Requirement: Token-based Rust DSL syntax highlighting preserving AST literal and lock badges

`source:rust` SHALL render syntax-highlighted Rust DSL tokens derived strictly from `Tokens` fields (zero hardcoded colors) while preserving `source:rust:literal:*` scrub pills, `source:rust:lock:*` badges, and Strict AST Ownership enforcement.

#### Scenario: Render theme-tokenized Rust syntax highlighting alongside AST literal/lock badges

- **WHEN** the `Rust DSL` pane renders L1/L2/L3 source in dark or light theme (`Tokens`)
- **THEN** keywords, types/builders, numeric literals, strings, comments, and operators color exclusively from `Tokens` with zero raw color literals (`just ui-tokens` passes)
- **AND** `source:rust:literal:*` writable scrub pills, `source:rust:lock:*` read-only badges, and Strict AST Ownership refusals on `FormulaLocked`/`LoopLocked` targets remain intact

### Requirement: Path-free closed-schema doc.mirror, doc.pattern_linear, and doc.pattern_circular commands

The command registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.mirror`, `doc.pattern_linear`, and `doc.pattern_circular`, each committing atomically in one undoable step (`doc.undo` / `doc.redo`) and refusing invalid targets, degenerate planes/axes, or non-positive counts without mutating the document.

#### Scenario: Execute and undo doc.mirror, doc.pattern_linear, and doc.pattern_circular in one step

- **WHEN** `doc.mirror`, `doc.pattern_linear`, or `doc.pattern_circular` is called with valid parameters (and rejected when unknown fields, host paths, or invalid geometry/counts are passed)
- **THEN** `doc.mirror` creates the exact reflected solid via `Body::mirrored` + `fill_pcurves`, `doc.pattern_linear` and `doc.pattern_circular` create placed occurrences counted in BOM with zero duplicate solids, each edit reverts cleanly in one `doc.undo` step and restores on `doc.redo`, and `the_scoped_commands_are_the_reviewed_ones` continues passing

### Requirement: Session configuration commands, observe.configurations, and CONFIGURATIONS pill switcher

The command registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.set_configuration`, `doc.remove_configuration`, `doc.activate_configuration`, and `observe.configurations`, and `panel:properties` SHALL mount a compact `CONFIGURATIONS` pill switcher (`inspector:config:{name}`) directly above `PARAMETERS` without growing fixed top (`136 px`) or bottom (`66 px`) chrome.

#### Scenario: Manage, activate, and switch configurations via commands and inspector:config:{name} pills

- **WHEN** configurations are added via `doc.set_configuration`, inspected via `observe.configurations`, activated via `doc.activate_configuration` or clicking `inspector:config:{name}` above `PARAMETERS`, or removed via `doc.remove_configuration`
- **THEN** activating a configuration updates active parameter overrides and recomputes evaluated 3D geometry/metrics/BOM, changes persist across `.cadio` save/reload (`! config` / `! active_config`), undo/redo restores configuration state cleanly, and `1280×720` / `3840×2160` layout invariants hold

### Requirement: Horizontal scrolling and clean trailing-newline trimming in Rust DSL workbench

`source:rust` and `source:rust:edit` SHALL enable horizontal scrolling with non-wrapping code lines (`overflow_x_scroll` / `whitespace_nowrap`) so long Rust lines are never clipped, and `ui.rust_edit` SHALL trim trailing newline when initializing `rust_edit_buffer` so the initial cursor sits at the end of the last code line rather than a stray blank line.

#### Scenario: Scroll long Rust DSL lines horizontally and start ui.rust_edit cursor on the last code line

- **WHEN** `source:rust` or `source:rust:edit` displays Rust DSL lines exceeding the pane width, or `ui.rust_edit` initializes `rust_edit_buffer` from a trailing-newline source snapshot
- **THEN** code lines stay single-line (`whitespace_nowrap`) inside an `overflow_x_scroll` container without clipping long statements, and `rust_edit_buffer` trims the trailing newline so `rust_cursor` lands at the end of the final code line

### Requirement: Collapsible PROVENANCE section and SELECTED BODY vs LATEST BODY header clarity

`panel:properties` SHALL render `PROVENANCE` as a collapsible section (`provenance_collapsed: bool` defaulting to `true`) toggled via path-free `.off_tile()` `ui.provenance_toggle` and `inspector:provenance_toggle` while keeping a compact `report:refusals` chip and active `report:refusal:{i}` visibility when refusals exist, and SHALL distinguish `SELECTED BODY` from `LATEST BODY` in `report:selected` while preserving the `report:selected` handle.

#### Scenario: Collapse PROVENANCE by default while preserving refusals and distinguish SELECTED BODY vs LATEST BODY

- **WHEN** `panel:properties` renders with `provenance_collapsed == true` (default) or toggled via `ui.provenance_toggle` / `inspector:provenance_toggle`, and when a body is explicitly selected vs. falling back to the latest body with no selection
- **THEN** `PROVENANCE` starts collapsed while keeping a compact `report:refusals` summary chip and active `report:refusal:{i}` visibility whenever refusals are present, toggling `inspector:provenance_toggle` expands/collapses provenance details cleanly, and `report:selected` displays `SELECTED BODY` when a body is selected and `LATEST BODY` when no body is selected

### Requirement: Reviewed closed-schema doc.import_dxf and doc.import_svg commands

The command registry SHALL register closed-schema `#[serde(deny_unknown_fields)]` path-taking commands `doc.import_dxf` and `doc.import_svg` (listed in `the_scoped_commands_are_the_reviewed_ones`), importing closed 2D contours from DXF or SVG 1.1 into `Profile`s and extruding them in one undoable step (`doc.undo` / `doc.redo`) while refusing open, degenerate, or disallowed-path inputs without mutating the document.

#### Scenario: Import and extrude closed DXF and SVG profiles in one undo step

- **WHEN** `doc.import_dxf` or `doc.import_svg` is invoked with an allowed file path containing closed outer (and optional hole) contours (`LINE`/`ARC`/`CIRCLE`/closed `LWPOLYLINE`/`POLYLINE` with `$INSUNITS`, or `<line>`/`<rect>`/`<circle>`/`<polyline>`/`<polygon>`/`<path>` with Y-down to Y-up flip and unit scaling) and a positive extrusion `depth`
- **THEN** the command validates and extrudes the imported `Profile`(s) into solid geometry matching exact contour area × depth, records the edit in one undo step (`doc.undo` removes it cleanly and `doc.redo` restores it), and rejects unknown fields, disallowed paths, or open/degenerate contours with zero document mutation

### Requirement: Reviewed closed-schema doc.export_gltf command

The command registry SHALL register closed-schema `#[serde(deny_unknown_fields)]` path-taking command `doc.export_gltf` (listed in `the_scoped_commands_are_the_reviewed_ones`), exporting the selected body or visible scene occurrences as valid metres-scaled glTF 2.0 (`.glb` or `.gltf`) with `POSITION`/`NORMAL` bounds, `pbrMetallicRoughness` material metadata, and TRS node transforms from `OccurrencePlacement`, refusing disallowed paths, unknown targets, or unclosed meshes without writing to disk.

#### Scenario: Export GLB or glTF 2.0 via reviewed doc.export_gltf command

- **WHEN** `doc.export_gltf` executes with an allowed `.glb` or `.gltf` output path on a valid closed document or assembly
- **THEN** the file is written cleanly with valid glTF 2.0 structure (verified by `read_glb_summary` for `.glb`), unknown fields or disallowed paths refuse cleanly, and an unclosed mesh leaves zero files on disk

### Requirement: Enriched doc.import_step diagnostics for part name, color, closure, and warnings

`doc.import_step` SHALL surface post-import STEP metadata and non-mutating sewing diagnostics from `StepImportReport` (`part_name`, `color_rgb`, `closed`, `open_edges`, and `warnings`) in its command output while preserving exact imported B-Rep geometry and zero silent tolerance inflation.

#### Scenario: Observe part_name, color_rgb, closed, open_edges, and warnings from doc.import_step

- **WHEN** `doc.import_step` imports a valid AP214/AP242 STEP file carrying `PRODUCT` metadata, CAx-IF `COLOUR_RGB`/`STYLED_ITEM` color, rational NURBS, or shell boundary openness diagnostics
- **THEN** the `doc.import_step` response reports `part_name`, `color_rgb`, `closed`, `open_edges`, and `warnings` accurately alongside the imported feature without silently inflating tolerances or hiding open edges

### Requirement: Reviewed doc.export_pdf and path-free drawing sheet commands

The registry SHALL register closed-schema `#[serde(deny_unknown_fields)]` `doc.export_pdf` (`"format": "path"`, added to the reviewed `scoped_commands` list) alongside path-free `.off_tile()` `doc.set_title_block` and read-only `observe.drawing_sheet`.

#### Scenario: Export PDF, configure title block, observe drawing sheet, and keep scoped_commands reviewed

- **WHEN** `doc.set_title_block`, `observe.drawing_sheet`, and `doc.export_pdf` execute against a valid document
- **THEN** `doc.set_title_block` updates `TitleBlock` metadata, `observe.drawing_sheet` returns deterministic drawing/annotation/title-block data without mutating `Session` or requiring `allow_paths`, `doc.export_pdf` writes a valid `%PDF-1.4` file for allowed paths and refuses disallowed/relative paths or unknown fields, and `scoped_commands` matches the reviewed list (`the_scoped_commands_are_the_reviewed_ones`)

### Requirement: Ribbon File PDF tile preserving fixed chrome and zero IconName

`MODEL_SECTIONS` `File` (`ribbon:section:File`) SHALL render `toolbar:doc.export_pdf` (`PDF`) directly beneath `toolbar:doc.export_svg` (`SVG`) using curated inline SVG `CadioIcon` (zero `IconName`) while preserving `136 px` top and `66 px` bottom chrome.

#### Scenario: Render PDF tile directly beneath SVG in Ribbon File section within fixed chrome

- **WHEN** the desktop shell renders the `Model` ribbon `File` section at `1280×720`, `1440×900`, and `3840×2160`
- **THEN** `toolbar:doc.export_pdf` publishes non-overlapping bounds directly beneath `toolbar:doc.export_svg` inside `ribbon:section:File` with zero `IconName` usage
- **AND** top chrome remains `136 px` (`viewport.y == 136 px`) and bottom chrome remains `66 px` with zero ribbon clipping

### Requirement: Interactive Mirror and Pattern task cards (ui.begin_mirror, ui.begin_pattern) with 1280x720 Ribbon triggers

The registry and desktop shell SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `ui.begin_mirror` (opening `task:mirror` with plane `XY`/`XZ`/`YZ` and `offset`, committing via `doc.mirror`) and `ui.begin_pattern` (opening `task:pattern` with `Linear`/`Circular` toggle, `count`, `spacing`/`angle`, and `axis`, committing via `doc.pattern_linear` or `doc.pattern_circular`), together with Ribbon triggers fitting cleanly within `1280×720` with zero overflow or clipping.

#### Scenario: Launch Mirror and Pattern task cards from Ribbon or commands and fit within 1280x720

- **WHEN** a user invokes `ui.begin_mirror` or `ui.begin_pattern` (or activates their Ribbon tiles at `1280×720`) and commits valid parameters or cancels with `Escape`
- **THEN** `task:mirror` submits `doc.mirror` and `task:pattern` submits `doc.pattern_linear` or `doc.pattern_circular` in one undoable step, `Escape` cancels cleanly without mutating the document, and all `Model` Ribbon sections remain accessible within `1280×720`, with overflow scrolling inside the ribbon, no vertical clipping, and invariant `136 px` / `66 px` chrome

### Requirement: Inline + Config creation and per-SKU remove controls in CONFIGURATIONS header

`panel:properties` SHALL render an inline `+ Config` (`inspector:config:add`) button and name input in the `CONFIGURATIONS` header wired to `doc.set_configuration` (snapshotting the independent inputs and explicit overrides into a new named configuration) and a per-SKU remove control (`inspector:config:remove:{name}`) wired to `doc.remove_configuration`.

#### Scenario: Create and remove SKU configurations inline in the CONFIGURATIONS inspector section

- **WHEN** a user activates `inspector:config:add` in the `CONFIGURATIONS` header, enters a configuration name, submits to snapshot active parameters, and later activates `inspector:config:remove:{name}`
- **THEN** `doc.set_configuration` persists the snapshot as a new `inspector:config:{name}` pill, `doc.remove_configuration` removes that SKU cleanly, duplicate, empty or invalid names refuse without mutating configurations, and both mutations revert cleanly in one `doc.undo` step

#### Scenario: Shared formula in a newly created row
- **WHEN** a plate width is derived from pitch, the user snapshots the inputs and later changes the common width formula
- **THEN** the plate follows the revised formula unless the user explicitly overrode width in that row

### Requirement: Unified Right Inspector Dock with segmented Inspector, Rust DSL, and Program tabs

By default (`right_dock_split == false`), the shell SHALL merge `Properties` and `Source` (`text:pane`) into one Right Inspector Dock (`panel:properties`, `split:properties`) with segmented header tabs `[ Inspector | Rust DSL | Program ]` (`inspector:tab:inspector`, `source:mode:rust`, `source:mode:program`), `Copy` (`source:copy_rust`), and `Split` (`inspector:split`), freeing viewport width while preserving existing shell contracts.

#### Scenario: Default startup renders one unified right dock with non-overlapping header tabs

- **WHEN** the desktop shell starts in its default state (`right_dock_split == false`)
- **THEN** a single right dock renders with `inspector:tab:inspector` active, alongside `source:mode:rust`, `source:mode:program`, and `inspector:split` in the dock header without overlap or clipping
- **AND** fixed chrome heights (`136 px` top token sum, `66 px` bottom) remain unchanged

#### Scenario: Switching to Rust DSL or Program inside the unified dock frees viewport width

- **WHEN** the user activates `source:mode:rust` (`ui.source_mode { "mode": "rust" }`) or `source:mode:program` (`ui.source_mode { "mode": "program" }`) while `right_dock_split == false`
- **THEN** `text:pane` renders inside the single right dock (with `source:copy_rust` and completeness badge in Rust DSL mode) rather than mounting a second side panel beside the viewport
- **AND** the 3D viewport retains wider horizontal space than when `Inspector` and `Source` are split side-by-side
- **AND** `text:pane` bounds stay clamped within the viewport height with `source:preview_status` visible during live literal scrubbing

#### Scenario: Preserved refusal card, task card, split handle, and ui.toggle_text contracts

- **WHEN** `ui.toggle_text` toggles code visibility, `split:properties` resizes the right dock, a command refusal surfaces `outcome:refusal_card` / `panel:refusal`, or a parameterized command opens `task:input:*` / `task:commit`
- **THEN** `ui.toggle_text` switches cleanly between `Inspector` and the active code tab in unified mode and `split:properties` continues resizing the right dock
- **AND** active `outcome:refusal_card` / `panel:refusal` and `task:input:*` / `task:commit` controls remain visible and interactive regardless of the active dock tab

### Requirement: Persistent collapsible Metrics strip across Unified Right Inspector Dock tabs

The Unified Right Inspector Dock SHALL display a persistent collapsible read-only `Metrics` strip (`inspector:metrics` with collapse toggle `inspector:metrics_toggle`) showing `Bodies`, `Faces`, `Edges`, `Volume`, and `Area` across all three tabs (`Inspector`, `Rust DSL`, `Program`), updating live during numeric scrubbing without repeating parameter sliders in code tabs.

#### Scenario: Metrics strip persists across tabs and updates live during literal scrubbing

- **WHEN** the user switches between `Inspector`, `Rust DSL`, and `Program` tabs and scrubs a numeric literal (`source:rust:literal:*` or `source:literal:*`)
- **THEN** `inspector:metrics` remains visible at the top of the right dock across all three tabs displaying `Bodies`, `Faces`, `Edges`, `Volume`, and `Area`
- **AND** `Volume` and `Area` inside `inspector:metrics` update live with the scrub preview while parameter sliders stay confined to the `Inspector` tab

#### Scenario: Metrics toggle collapses and expands across tab switches

- **WHEN** the user activates `inspector:metrics_toggle`
- **THEN** the `Metrics` summary body collapses (and expands on a second toggle)
- **AND** the collapsed or expanded state persists when switching between `Inspector`, `Rust DSL`, and `Program`

### Requirement: On-demand Split toggle for side-by-side Inspector and Source

The shell SHALL provide a closed-schema, `.off_tile()`, path-free `ui.right_dock_split` command and `inspector:split` header toggle allowing users to split `Inspector` (`panel:properties`) and `Source` (`text:pane`) side-by-side on demand and merge them back into the unified dock when toggled off.

#### Scenario: Toggling Split expands side-by-side Source and Properties and merges cleanly on toggle off

- **WHEN** the user activates `inspector:split` (`ui.right_dock_split`) from a code tab or `Inspector` tab and later activates `inspector:split` again
- **THEN** enabling split renders `text:pane` beside the 3D viewport alongside `panel:properties` (`split:properties`) on the right, narrowing the 3D viewport accordingly
- **AND** disabling split merges `text:pane` back into the single Unified Right Inspector Dock and restores the wider 3D viewport
- **AND** `ui.right_dock_split` declares `.off_tile()`, `#[serde(deny_unknown_fields)]`, and zero host file-path fields, preserving `the_scoped_commands_are_the_reviewed_ones`

### Requirement: Source pane dual-mode Rust DSL preview, bidirectional highlight, and live literal scrubbing

`text:pane` SHALL default to `Program` mode and provide `source:mode:program`, `source:mode:rust`, and `ui.source_mode` to switch to live `Rust DSL` view without altering fixed chrome heights or path-scoped commands. `Rust DSL` mode SHALL show the active `src/lib.rs` or lifted `cadio-design` source, completeness badge, `source:copy_rust`, bidirectional `source:rust:line:{n}` linking, and live `source:rust:literal:{line}:{nth}` scrubbing.

#### Scenario: Switch Source pane to Rust DSL and bidirectionally link with the 3D viewport

- **WHEN** a user or agent invokes `ui.source_mode { "mode": "rust" }` on a document with geometry
- **THEN** `text:pane` renders the lifted `cadio-design` Rust DSL lines (`source:rust:line:{n}`)
- **AND** selecting a 3D feature highlights its corresponding Rust DSL lines while hovering a Rust DSL line preselects that 3D entity without mutating `Session`

#### Scenario: Scrub a numeric literal in Rust DSL mode

- **WHEN** a user scrubs a mapped numeric literal (`source:rust:literal:{line}:{nth}`) in `Rust DSL` mode
- **THEN** the 3D preview updates live without mutating `Session` until committed
- **AND** committing updates the underlying `.cadio` document in 1 undo step and re-lifts the Rust DSL view immediately

### Requirement: File picker opens Rust design project directories

The shell file picker (`ui.picker`) SHALL detect typed paths pointing to a `Cadio.toml` file or a directory containing `Cadio.toml` and SHALL offer a `DESIGN PROJECT` choice invoking `design.open`.

#### Scenario: Type a Rust design project path in the file picker

- **WHEN** a user types a directory path containing `Cadio.toml` into `ui.picker`
- **THEN** the picker presents a `DESIGN PROJECT` entry that invokes `design.open` for that directory

### Requirement: Persisted construction datum planes and axes referenced by modeling commands

The session and registry SHALL provide path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.create_datum_plane` (`DATUM_PLANE`) and `doc.create_datum_axis` (`DATUM_AXIS`), persisting named non-solid datums in `.cadio` and resolving them by name in `doc.loft`, `doc.draft`, `doc.mirror`, and `doc.create_profile`.

#### Scenario: Create, persist, replay, and reference named datum planes and axes

- **WHEN** `doc.create_datum_plane` and `doc.create_datum_axis` create named construction datums referenced by `doc.loft`, `doc.draft`, `doc.mirror`, or `doc.create_profile`, and the document is saved via `doc.save` and reopened or replayed
- **THEN** the datums persist canonically in `.cadio`, contribute zero solid volume or mesh-closure edges, resolve deterministically in each referencing command, revert cleanly in one `doc.undo` step, and refuse unknown or degenerate datum parameters without mutating `Session`

### Requirement: General edge-chain fillet, chamfer, variable fillet, and observe.tangent_chain commands

The registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.chamfer`, upgraded `doc.fillet` (with `edges`/`seed_edge`/`tangent_chain` and legacy vertical fallback), `doc.fillet_variable`, and read-only `observe.tangent_chain`, preserving `the_scoped_commands_are_the_reviewed_ones`.

#### Scenario: Chamfer, edge-chain fillet, variable fillet, and observe tangent chain with 1-step undo

- **WHEN** `observe.tangent_chain` (`cadio_kernel::blend::propagate_tangent_chain`) queries a seed edge and `doc.chamfer` (`chamfer_edges`), upgraded `doc.fillet` (`fillet_edges` or legacy `fillet_vertical_edges`), or `doc.fillet_variable` (`fillet_edge_variable`) modifies a solid body
- **THEN** `observe.tangent_chain` returns ordered chain edges without mutating `Session::revision()`, `undo_depth()`, or `is_dirty()`, each mutating blend builds valid B-Rep geometry persisted in `.cadio` and reverted in one `doc.undo` step, legacy vertical `doc.fillet` records replay identically, and all commands declare `.off_tile()`, `additionalProperties: false`, and zero path parameters

### Requirement: Draft, curve sweep, loft, and general_fuse boolean fallback with atomic persistence

The registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.draft`, upgraded `doc.sweep` (`sweep_along_curve` with legacy polyline compatibility), and `doc.loft` with `.cadio` persistence and 1-step undo/redo, and SHALL fall back to `general_fuse` in `doc.boolean` on `KernelError::Unsupported`.

#### Scenario: Persist and undo draft, sweep, loft, and general_fuse boolean fallback in one step

- **WHEN** `doc.draft` (`draft_faces`), `doc.sweep` (`sweep_along_curve`), `doc.loft` (`loft_sections`), or a `doc.boolean` pair hitting `KernelError::Unsupported` on the analytic path executes, saves to `.cadio`, reloads, and runs `doc.undo` / `doc.redo`
- **THEN** each command produces valid B-Rep geometry, saves and replays deterministically in `.cadio`, commits and reverts in one atomic undoable step, and leaves the document unchanged on kernel refusal

### Requirement: Ribbon M4 stack tiles with curated CadioIcon and fixed chrome across resolutions

`MODEL_SECTIONS` SHALL pack `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` cleanly into 2-row `stack` slots backed by path-free `.off_tile()` triggers/commands and curated `CadioIcon` variants (zero `IconName`), fitting `1280×720`, `1440×900`, and `3840×2160` with fixed `136 px` / `66 px` chrome.

#### Scenario: Render Chamfer, Draft, Sweep, Loft, and Datum Ribbon tiles cleanly across resolutions

- **WHEN** the desktop shell renders the `Model` Ribbon tab at `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) in dark and light themes
- **THEN** `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` tiles render inside 2-row `stack` slots with curated 16×16 inline SVG `CadioIcon` glyphs (zero `IconName`), zero pairwise toolbar overlap, zero horizontal overflow or vertical clipping, and invariant `136 px` top (`viewport.y == 136 px`) and `66 px` bottom chrome

### Requirement: Interactive task:chamfer, task:draft, and task:loft cards in panel:properties

The registry and `panel:properties` SHALL provide path-free `.off_tile()` triggers (`ui.begin_chamfer`, `ui.begin_draft`, `ui.begin_loft`) mounting interactive `task:chamfer`, `task:draft`, and `task:loft` cards committing in one atomic undoable step, retaining state on refusal, and cancelling cleanly on `Escape`.

#### Scenario: Open, edit, refuse-retain, cancel, and commit task:chamfer, task:draft, and task:loft cards

- **WHEN** a user opens `task:chamfer`, `task:draft`, or `task:loft` from the Ribbon or command call, adjusts target/edge/face/section/datum/numeric parameters, encounters a kernel refusal vs. commits valid inputs, or presses `Escape`
- **THEN** a kernel refusal keeps the task card open with its entered parameters and visible refusal reason, committing executes `doc.chamfer` / `doc.draft` / `doc.loft` in one undoable step and closes the card, and `Escape` or cancel dismisses the card without mutating the document or fixed shell chrome

### Requirement: Path-free direct B-Rep modeling, recognition, defeaturing, and healing commands in cadio-app

The command registry SHALL register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `doc.defeature`, `doc.heal`, and read-only `observe.recognize_features` (preserving `the_scoped_commands_are_the_reviewed_ones`), with 1-step atomic undo/redo, `.cadio` persistence, and structured closure refusals.

#### Scenario: Execute direct push-pull edits, recognition, defeaturing, and healing atomically over the command surface

- **WHEN** a user or agent invokes `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `observe.recognize_features`, `doc.defeature`, or `doc.heal` on a solid body
- **THEN** `observe.recognize_features` returns deterministic `FeatureReport` data without mutating `Session`, each `doc.*` command updates the body via `cadio_kernel::{direct, recognition, heal}`, `doc.heal` reports `sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`, and `closed_after`, `doc.undo` reverts each mutation in 1 step and `doc.redo` restores it, and `.cadio` save/reload replays identical topology
- **AND** requests outside kernel closure (non-solid body, non-analytic surface, collapsing offset, inverted edge, inward replacement sense, or unhealable feature boundary such as a multi-support fillet) refuse cleanly with zero document mutation

### Requirement: Ribbon Direct trigger and interactive task:push_pull card preserving fixed chrome

The registry and desktop shell SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `ui.begin_push_pull` opening `task:push_pull` (`Offset`, `Move`, `Delete`, live preview, 1-step commit, `Escape` cancel), triggered from a Ribbon `Direct` tile (`toolbar:ui.begin_push_pull`) using curated `CadioIcon` (zero `IconName`) and fitting `1280×720`–`3840×2160` (`136 px` / `66 px` chrome).

#### Scenario: Launch Direct task:push_pull from Ribbon at 1280x720 to 3840x2160, preview, and commit or cancel

- **WHEN** the desktop shell renders at `1280×720`, `1440×900`, and `3840×2160`, and a user activates `toolbar:ui.begin_push_pull` (or `ui.begin_push_pull`), adjusts `Offset`/`Move`/`Delete` parameters, and either confirms or presses `Escape`
- **THEN** `toolbar:ui.begin_push_pull` renders using `CadioIcon` (zero `IconName`) with zero horizontal overflow, zero tile overlap, and invariant `136 px` top (`viewport.y == 136 px`) and `66 px` bottom chrome
- **AND** `task:push_pull` shows live non-mutating preview and refusal feedback, confirming commits `doc.offset_faces`/`doc.move_faces`/`doc.delete_faces` in 1 undo step, and `Escape` cancels cleanly without mutating the document

### Requirement: Inspector RECOGNIZED FEATURES section and conditional Heal action for open bodies

`panel:properties` SHALL render a `RECOGNIZED FEATURES` section (`inspector:recognized_features`) with `Detect` (`observe.recognize_features`) and per-feature `Remove` (`doc.defeature`) controls, and SHALL conditionally render a `Heal` button (`inspector:heal` -> `doc.heal`) when the active body has open edges, displaying `HealReport` counts and `closed_after`.

#### Scenario: Detect and remove recognized features and conditionally heal an open imported body in Inspector

- **WHEN** `panel:properties` inspects a solid with bores/chamfers/pockets or an imported body reporting open edges
- **THEN** activating `inspector:recognized_features:detect` runs `observe.recognize_features` and lists detected features with per-feature `inspector:recognized_features:remove:{i}` controls wired to `doc.defeature`
- **AND** `inspector:heal` appears whenever the active body has open edges (`!closed` / `open_edges > 0`), hides when the body is closed (or remains absent for closed solids before healing), and activating `inspector:heal` runs `doc.heal` in 1 undoable step and displays `HealReport` counts (`sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`) and `closed_after`

### Requirement: Closed-loop mate dragging (doc.drag_dof) and read-only observe.assembly_dof

The command registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.drag_dof` (`DRAG_DOF`, articulating an assembly occurrence or joint within active `AssemblySystem3` constraints) and read-only `observe.assembly_dof` returning free DOF count, Jacobian rank, residual, cycle presence, and `ConstraintStatus`.

#### Scenario: Drag an assembly DOF within closed-loop constraints and inspect observe.assembly_dof

- **WHEN** `observe.assembly_dof` and `doc.drag_dof` execute on an assembly with open or closed kinematic chains (such as a four-bar linkage)
- **THEN** `observe.assembly_dof` reports `dof`, `rank`, `residual`, `has_cycles`, and `status` without mutating `Session::revision()`, `undo_depth()`, or `is_dirty()`, `doc.drag_dof` moves connected occurrences consistently while maintaining loop residuals within tolerance (committing in one undoable step when committed), and unreachable or conflicting targets refuse without mutating placements
- **AND** both commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields without breaking `the_scoped_commands_are_the_reviewed_ones`

### Requirement: Reviewed path-scoped doc.import_subassembly command

The command registry SHALL register `#[serde(deny_unknown_fields)]` recorded command `doc.import_subassembly` (`IMPORT_SUBASSEMBLY`, declaring `"format": "path"` on `path`, added to `the_scoped_commands_are_the_reviewed_ones`) importing the placed leaves of an external `.cadio` Document Program or `.step`/`.stp` assembly file, enforcing channel `allow_paths` policy before reading disk.

#### Scenario: Import external .cadio or STEP sub-assembly within allow_paths and refuse out-of-scope paths

- **WHEN** `doc.import_subassembly` executes with an allowed `.cadio` or `.step`/`.stp` path (and optional placement) vs. a disallowed/relative path or unknown JSON field
- **THEN** an allowed import SHALL return `definitions` (distinct placeable leaf feature IDs), `occurrences` (placed feature IDs), and `subassembly.id` (a namespaced source metadata identifier).
- **AND** it SHALL reuse each source leaf definition and preserve the physical quantity and composed placement of each occurrence. The bill of materials SHALL reflect the import in one undoable step.
- **AND** disallowed paths, unit mismatches and invalid files SHALL be refused without reading outside scope or mutating the session. The reviewed path-command allowlist SHALL include `doc.import_subassembly`.

#### Scenario: Use a complete group again or place one leaf separately

- **WHEN** the same source path is imported again with a different parent placement
- **THEN** the result SHALL keep the same source identifier and reuse the leaf definitions, with a new occurrence for each placement. A caller SHALL use the source path with `doc.import_subassembly` to place the complete set and a leaf ID from `definitions` with `doc.occurrence` to place one part. The source identifier SHALL identify provenance only.

### Requirement: Toggleable interactive 2D engineering drawing preview view (ui.drawing_view)

The desktop shell SHALL provide a toggleable 2D drawing canvas (`ui.drawing_view` + `View` tab `Drawing` tile `toolbar:ui.drawing_view`) rendering `cadio_kernel::hlr::build_engineering_drawing` with zoom/pan controls, optional hatched section view, and one-click PDF/SVG/DXF export while preserving `136 px` / `66 px` chrome (`1280×720`–`3840×2160`), zero `IconName`, and theme-token/type-scale hygiene.

#### Scenario: Toggle Drawing view from View ribbon, zoom/pan, toggle section, and export PDF/SVG/DXF within fixed chrome

- **WHEN** a user invokes `ui.drawing_view` or activates `toolbar:ui.drawing_view` on the `View` ribbon tab at `1280×720`, `1440×900`, or `3840×2160` in dark or light theme, adjusts zoom/pan or section toggle, and triggers one-click PDF/SVG/DXF export
- **THEN** the center viewport switches cleanly between the 3D scene and the interactive 2D `EngineeringDrawing` sheet showing orthographic/iso views, optional 45° hatched section view, `Linear`/`Ø` annotations, and `TitleBlock`, zoom/pan controls update the sheet transform cleanly, export buttons route to `doc.export_pdf`/`doc.export_svg`/`doc.export_dxf`, and `just ui-tokens`, `just ui-type`, zero `IconName`, and fixed `136 px` top / `66 px` bottom chrome invariants hold without clipping or overlap

### Requirement: 2D sketch closure commands (sketch.solve, sketch.add_spline, sketch.pattern_linear, sketch.pattern_circular, sketch.project_edge)

The command registry SHALL provide path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `sketch.solve` (solving mixed lines, arcs, and circles via `cadio_kernel::constraint::SketchSystem2`), `sketch.add_spline` (adding a spline curve by control points/degree), `sketch.pattern_linear`, `sketch.pattern_circular`, and `sketch.project_edge` (projecting a 3D feature edge onto the active sketch plane as associative dashed reference geometry).

#### Scenario: Solve mixed sketch via SketchSystem2, add spline, pattern 2D entities, and project associative 3D edge

- **WHEN** an active sketch executes `sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, `sketch.project_edge`, and `sketch.solve`
- **THEN** `sketch.add_spline` appends a valid spline curve, `sketch.pattern_linear` and `sketch.pattern_circular` replicate sketch entities deterministically in `(u, v)`, `sketch.project_edge` projects the targeted 3D edge onto the active sketch plane as associative dashed reference geometry excluded from solid extrusion, `sketch.solve` solves mixed lines/arcs/circles via `SketchSystem2` reporting `dof`, `rank`, `residual`, and `status`, and invalid/non-finite parameters or unknown edge targets refuse without mutating sketch state

### Requirement: The inspector reads the kernel's structured diagnostics

The desktop shell's inspector SHALL present the diagnostics the kernel states — a heal pass's per-rule
counts and a sketch's conflicting constraints — beside the readout it already shows, keeping every
existing control name and count.

#### Scenario: Show a heal pass's rules and a sketch's conflicts

- **WHEN** `doc.heal` succeeds on the selected body, or the active sketch's constraint system is
  inconsistent
- **THEN** the heal report block adds a line stating how many rules ran, how much they fixed and how much
  they left behind (naming the rules that left something), the sketch status line reads the conflicting
  constraint indices beside its own status word, `inspector:heal:report` keeps its name and its existing
  counts, and the fixed `136 px` / `66 px` chrome and the theme-token and type-scale rules still hold

### Requirement: Boolean, fillet-law and heal-preset controls reach the new kernel routes

The window's command surface SHALL reach the kernel routes its own records already declare: a boolean's
fuzzy tolerance and tool bodies, a variable-radius fillet's law, and a heal pass's preset.

#### Scenario: Drive a fuzzy tool-body boolean, a smooth fillet and an industrial heal from the shell

- **WHEN** a person or an agent runs `doc.boolean` with a fuzzy tolerance and tool bodies, `doc.fillet_variable`
  with a `smooth` or `table` law, and `doc.heal` with `preset: "industrial"` in the desktop shell
- **THEN** each call reaches the kernel route the record names, the result carries the diagnostics above,
  the inspector shows the heal rules it ran, and each is one undoable step whose refusal leaves the
  document and the undo history untouched

### Requirement: Cellular partition Ribbon action and parameter task card

The desktop shell SHALL expose `doc.partition` from the Ribbon `Boolean ▾` menu without adding Ribbon overflow at `1280×720` or altering the `.off_tile()` registry contract (`255` commands), and SHALL open a `PARTITION` task card in the property panel with multi-body selection (`bodies`), keep-mode selection (`keep`), `split_cells` toggle, and live before/after diff preview.

#### Scenario: Launch and commit cellular partition from the Boolean menu

- **WHEN** a user opens the `Boolean ▾` menu on the `Model` Ribbon and activates `doc.partition`
- **THEN** the `Model` Ribbon preserves its 5 sections without horizontal overflow at `1280×720`
- **AND** the property panel opens the `PARTITION` task card seeded from selected bodies, allowing `keep` and `split_cells` edits and committing once via `ui.task_commit`

### Requirement: L5 fillet and variable-fillet task cards with G1/G2 continuity

The `FILLET` and `FILLET_VARIABLE` task cards SHALL provide a `G1` / `G2` continuity toggle (`continuity: "g1" | "g2"`), and `FILLET_VARIABLE` SHALL support multi-edge selection (`edges`/`edge_ids`), radius law selection (`Linear`, `Smooth`, `Table`), and `chordal_width` input.

#### Scenario: Toggle G2 continuity and variable-fillet law in the task card

- **WHEN** a user edits a `FILLET` or `FILLET_VARIABLE` task card and toggles continuity to `G2`
- **THEN** `ui.task_param` updates `continuity` to `"g2"`, commits a curvature-continuous blend on `ui.task_commit`, and keeps the task card open with the refusal reason if the kernel or validation rejects an incompatible combination

### Requirement: Interactive read-only kinematic sweep scrubber and GPU clash highlights

The Inspector SHALL provide an interactive kinematic sweep scrubber backed by read-only `observe.kinematic_sweep`, allowing waypoint scrubbing, stepping, playback, `min_clearance` / `has_clash` inspection, temporary viewport placement overrides, and 3D red GPU clash highlights without mutating the document, clearing all overrides on `Esc` or close.

#### Scenario: Scrub kinematic sweep waypoints and highlight clashes without mutating the document

- **WHEN** a user runs a kinematic sweep and scrubs to a colliding waypoint
- **THEN** the viewport displays the waypoint placements and highlights `colliding_pairs` in 3D red GPU interference highlight while document revision and undo depth remain unchanged
- **AND** pressing `Esc` (`ui.escape`) or closing the scrubber restores nominal placements and clears clash highlights

### Requirement: Inspector TNP rebind diagnostic badges

The Inspector `PROVENANCE` section SHALL display `observe.brep_scope` topological naming rebind records (`lineage`, `signature_fallback`, `unresolved`) with theme-tokenized status badges and click-to-select navigation to `consumer_feature`.

#### Scenario: Inspect and navigate to a rebind consumer feature

- **WHEN** `observe.brep_scope` reports one or more TNP rebinds for the document or selected feature
- **THEN** the Inspector renders compact rebind badges colored via theme tokens (`lineage`, `signature_fallback`, `unresolved`) at both `1280×720` and `3840×2160` in dark and light themes
- **AND** clicking a rebind row selects `consumer_feature` and highlights it in the viewport

### Requirement: Embedded native CAD viewport

The desktop SHALL render the interactive scene into the Native Shell GPU frame using normal RGB channels, the negotiated format and premultiplied sRGB. On the macOS IOSurface path, Cadio SHALL neither read back the interactive colour image nor upload it through a CPU image cache.

#### Scenario: An operator picks a face through a native viewport

- **WHEN** a plate with a through-hole is shown and the camera moves or the viewport changes display scale
- **THEN** the hole remains open, picking names the visible face at the pointer, and pressing a HUD control does not select the model behind it

#### Scenario: A translucent coloured edge covers part of a pixel

- **WHEN** multisample coverage, model alpha or shadow partially covers the target
- **THEN** red and blue remain distinct and the resolved pixel composites with the intended colour and coverage over light and dark backgrounds

#### Scenario: A headless client requests a capture

- **WHEN** a client invokes view.capture without opening the desktop
- **THEN** the PNG depicts the requested scene and camera without any window overlays

### Requirement: Verifiable installation and updates

A macOS install SHALL provide one Cadio.app and a CLI entry to its executable. Stable and beta updates SHALL validate the artifact before replacing an installation. Public macOS packages SHALL be signed and notarized. A Linux installation SHALL register the GTK app and its document type for the installing user, preserve existing default handlers, and expose the installed binary through the CLI link.

#### Scenario: An update is rejected

- **WHEN** a checksum, identity or public package verification fails
- **THEN** the current app and CLI remain usable and user documents are unchanged

#### Scenario: A Linux desktop opens an installed document

- **WHEN** the operator opens a Cadio document with the registered application, including a path containing spaces
- **THEN** the native window loads that document from the installed package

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

### Requirement: The Rust editor preserves unsupported operations

The desktop SHALL allow inspection of partial Rust output and SHALL refuse editing or applying that output as a replacement for the current document.

#### Scenario: A document contains an unsupported drawing
- **WHEN** the model contains a drawing command without a Rust constructor
- **THEN** the source pane can show and copy the lift, editing explains the unsupported command and Program remains available
- **AND** revision and undo depth are unchanged

#### Scenario: A drawing is added to a document with an open draft
- **WHEN** an operator applies the earlier draft by button or shortcut
- **THEN** the operation is refused and the drawing remains in the document

### Requirement: Background refresh without a document edit

Rebuilding an unchanged document SHALL preserve its dirty state, revision, undo, redo and Rust source ownership. A changed program or changed linked geometry SHALL still be applied in a single undoable step.

#### Scenario: Rebuild after saving
- **WHEN** the current program is rebuilt, either implicitly or by supplying the saved text
- **THEN** the clean document stays clean, prior undo and redo entries remain usable and the authored Rust source is retained

#### Scenario: A linked file changes
- **WHEN** a linked motor changes width and the original assembly program is rebuilt
- **THEN** the assembly shows the changed width and undo restores the original motor geometry

### Requirement: Whole-entity picks have no implicit face or edge

A whole-entity pick SHALL identify the object without supplying a subentity index to commands, measurement or direct manipulation.

#### Scenario: An object is selected before opening push and pull
- **WHEN** a designer selects a body in the browser and attempts to apply an offset without a face
- **THEN** the task has no preview and cannot change the document or undo history
- **AND** explicitly picking face zero permits a preview and one undoable edit

#### Scenario: A task follows a different object
- **WHEN** the designer cycles to another body during a face task
- **THEN** the new target has no selected face until one is explicitly picked

### Requirement: Choose and commit a mate in the native wizard
The native wizard SHALL show the selected face pair and the mate kind. A user selection SHALL take precedence over geometry-based suggestions. The displayed scalar SHALL be committed with the chosen kind.

#### Scenario: Choose distance on planar faces
- **WHEN** the user picks two faces, chooses Distance, enters a partial number and clicks Apply
- **THEN** no mate or undo record is created
- **WHEN** the number is completed and Apply is clicked
- **THEN** the new mate has the entered distance and contributes one undo step

#### Scenario: Override a concentric suggestion
- **WHEN** two cylindrical faces suggest Concentric and the user selects Coincident
- **THEN** confirmation applies Coincident

### Requirement: Applying a typed task uses its displayed values

A typed task SHALL evaluate the current input without requiring Return. Incomplete input SHALL prevent the previous value from being applied.

#### Scenario: Edit a distance and apply directly
- **WHEN** a designer changes a face offset and clicks Apply without pressing Return
- **THEN** the preview and committed shape use the displayed distance and one undo restores the original body

#### Scenario: Apply with an incomplete distance
- **WHEN** the distance consists of a minus sign
- **THEN** the preview clears and Apply leaves the document and undo history unchanged
- **AND** completing the negative distance permits a new preview and commit

#### Scenario: Switch the active dimensions
- **WHEN** a designer switches from a two-sided chamfer to an equal chamfer or from a face translation to an offset
- **THEN** inactive dimensions no longer block a valid preview or commit
- **AND** editing a translation component updates the vector and replacing the vector updates all three components

#### Scenario: Remove an optional task value
- **WHEN** a designer clears either loft tangent or an optional feature name
- **THEN** preview and Apply omit the cleared value and keep the remaining inputs

#### Scenario: Type the pattern mode
- **WHEN** a designer replaces linear with circular one character at a time
- **THEN** the input remains mounted through each incomplete prefix and no stale preview is shown
- **AND** Apply records one circular pattern in one undo step

#### Scenario: Submit the current mode without toggling it
- **WHEN** a designer changes the pattern mode and presses Return before Apply
- **THEN** the assigned mode remains selected and the toggle action is never rendered as an editable value

#### Scenario: Retarget a task to another body
- **WHEN** a designer changes the target of an open task
- **THEN** face and edge references from the previous body disappear from both the inputs and the preview
- **AND** independent dimensional inputs retain their values and unfinished dimensions still block Apply

### Requirement: Apply the currently displayed preview parameters
The standalone construction and mate preview panels SHALL update from changes to their text inputs. Neither panel SHALL commit a prior value while a visible field is invalid.

#### Scenario: Change width without Return
- **WHEN** a 20 by 30 by 10 preview receives width 27 and the user clicks Apply
- **THEN** the committed width is 27 and the body has volume 8100
- **AND** invalid or out-of-range text prevents commit even after another field changes

#### Scenario: Adjust the distance of a mate
- **WHEN** a user changes a mate from 2.5 to 6.5 and clicks Apply
- **THEN** the mate has value 6.5 and one undo returns to 2.5

### Requirement: Closing edge inference
The workbench SHALL infer an axis constraint for a closing edge only when finishing an open outline with automatic constraints enabled. Continuing the outline SHALL preserve the actual picked geometry.

#### Scenario: Extend an apparent rectangle
- **WHEN** the user draws three aligned sides and continues with a diagonal
- **THEN** the next segment remains diagonal after Finish, save and reopen

#### Scenario: Close the aligned profile
- **WHEN** the user undoes the extension and clicks the starting vertex
- **THEN** the closing axis constraint persists with the other three sides

### Requirement: Studio material response

The GPU viewport and captures SHALL shade the display finishes with a common local radiance map, linear base colour, roughness and metallic fraction. Reflections SHALL use the view ray. Lighting SHALL leave the engineering model and pick identities unchanged.

#### Scenario: Compare metal and dielectric panels
- **WHEN** a user views a planar aluminum or slate panel with parallel rays and no occluders
- **THEN** reflected lighting is uniform across the interior
- **AND** perspective permits a gradient across that panel

#### Scenario: Inspect a curved part
- **WHEN** a user switches between aluminum and clay on a filleted part
- **THEN** aluminum has higher highlight contrast
- **AND** the curved wall shades continuously

### Requirement: Incremental display during editing
The desktop SHALL reuse unchanged placed geometry from an available unexploded scene during task previews and SHALL rebuild geometry when a body or its placement changes.

#### Scenario: Resize a plate in multiple positions
- **WHEN** a plate is edited in an assembly containing another occurrence and unrelated fasteners
- **THEN** both plate positions reflect the edit while the fasteners retain their geometry
- **AND** one undo after commit restores the initial scene

### Requirement: Reflection rays follow projection

Native and captured shading SHALL use the viewer's eye direction for an orthographic camera and its eye point for a perspective camera.

#### Scenario: Inspect a flat untextured face
- **WHEN** a designer looks at a planar panel with a directional studio light and no occluders in orthographic projection
- **THEN** the specular response is uniform across the interior
- **AND** switching to perspective permits the response to vary with the view ray

#### Scenario: Section a shaded part
- **WHEN** a section clips a portion of a shaded part
- **THEN** surviving exterior faces SHALL use the same finish and camera response as in the solid view
- **AND** the section retains its cut and cap styling

### Requirement: Preview geometry in the active view
The desktop SHALL display a model edit preview with the same isolation and radial explode settings as the committed scene, and SHALL update an open editing card when those settings change.

#### Scenario: Edit an isolated plate in an assembly
- **WHEN** the user opens a face edit on the isolated plate or drags its rotation handle
- **THEN** its neighbours stay invisible throughout the preview

#### Scenario: Change the display while a card is active
- **WHEN** the user ends isolation and explodes the assembly before committing an edit
- **THEN** the preview displays each visible part at its resulting exploded position
- **AND** applying the edit adds only one model undo step

#### Scenario: Change the display during an incomplete mate adjustment
- **WHEN** the user enters an incomplete distance and changes isolation or explode
- **THEN** the previous placement stays hidden and the incomplete value still blocks Apply
- **AND** correcting the distance restores the preview in the current view

### Requirement: Local depth occlusion in studio views

Native and captured studio views SHALL shade nearby recesses using screen-space depth in both projections, while retaining background coverage and the separate picking pass.

#### Scenario: Inspect a step on a plate

- **WHEN** an opaque shaded plate has a raised step with studio shadows enabled
- **THEN** the lower surface near the step darkens relative to a coplanar surface
- **AND** a distant part in front of the plate does not cast a contact halo

#### Scenario: Inspect a section or a ghost

- **WHEN** the operator switches to a section, ghost or lines-only view
- **THEN** the studio occlusion effect is disabled

### Requirement: Display assembled geometry at its composed placement

The viewport SHALL hide the definition on first placement and render each occurrence at the composed transform of its part. The tree SHALL retain access to hidden definitions. Explicitly showing a definition SHALL remain effective on additional placements.

#### Scenario: Place a part
- **WHEN** a user places a definition directly or through a pattern
- **THEN** the source leaves the view in the same undo step and the bill counts its placements

#### Scenario: Nest a placed part
- **WHEN** a rotated placement references a translated instance
- **THEN** the window draws the underlying part in the outer frame after replay and the bill multiplies quantities

#### Scenario: Change the source
- **WHEN** an occurrence is redirected to another part
- **THEN** a refused cycle leaves visibility intact and undo restores the previous geometry and visibility

#### Scenario: Measure or project a nested part
- **WHEN** a sheet or sketch refers to the visible outer occurrence of a placed part
- **THEN** the drawing and projection use the leaf geometry in the composed frame, retaining the outer occurrence as their target
- **AND** a leaf dimension change and undo update the measured and projected geometry

### Requirement: OpenPBR Transparent Presets, Studio RT Transmission, and Interactive 2-Pass Transmission

Cadio SHALL provide OpenPBR dielectric presets (`glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, `frosted_acrylic`, `acrylic`), render refraction, microfacet transmission, Beer-Lambert absorption, nested media, and transparent shadows in Studio RT, and render interactive 2-pass screen-space transmission with blurred mip LOD and zero overhead on opaque scenes.

#### Scenario: Transparent presets parse and render cleanly in Studio RT
- **WHEN** a body is assigned `glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, or `frosted_acrylic` (including hyphenated aliases) and rendered in Studio RT
- **THEN** the preset resolves with physical dielectric parameters (`ior`, `transmission`, `attenuation_color`, `attenuation_distance`, `thin_walled`, `coat`, `coat_roughness`) and produces a finite, artifact-free render

#### Scenario: Clear glass transmits light onto interior geometry behind it
- **WHEN** an opaque coloured body is positioned behind a `glass` panel and rendered in Studio RT
- **THEN** primary rays refract through the panel and direct softbox lighting transmits through the panel onto the interior body so its colour is clearly visible compared to an opaque barrier

#### Scenario: Tinted glass applies Beer-Lambert volumetric absorption
- **WHEN** an interior body is viewed through a `tinted_glass` panel versus a clear `glass` panel in Studio RT
- **THEN** volumetric Beer-Lambert absorption shifts the transmitted chromatic balance toward the preset's attenuation colour

#### Scenario: Interactive viewport renders 2-pass screen-space transmission with zero-overhead opaque fast path
- **WHEN** a scene contains transmissive bodies in interactive raster mode
- **THEN** opaque entities render first, a lazy 5-level blurred mip chain is generated (and refreshed across overlapping back-to-front transmissive layers), and transmissive bodies sample refracted, roughness-blurred background pixels with Beer-Lambert tinting and Fresnel reflections
- **AND** when no transmissive entities are present, the interactive renderer skips the extra transmission resources and passes with zero overhead

### Requirement: On-canvas direct manipulation gizmos edit faces and edges with parametric write-back

Selecting a planar face SHALL present an on-canvas push/pull drag gizmo with live dimension readout and a compact context bar (`Extrude`, `Offset`, `Sketch on Face`, `Ask Agent`). Selecting an edge SHALL present a single-handle fillet/chamfer drag gizmo. Releasing a drag SHALL commit one atomic undo step and rewrite the owning `.rs` literal when writable, or report locked provenance without corrupting hand-authored control flow.

#### Scenario: Dragging a face push/pull handle updates geometry and writes back the Rust literal

- **WHEN** a user selects the top face of a box authored as `p.box_("plate", 40.0.mm(), 30.0.mm(), 0.0.mm(), 5.0.mm())` and drags the push/pull arrow by `+3.0 mm`
- **THEN** the solid updates live during drag, releasing commits one undo step with final height `8.0 mm`, and the `.rs` source literal is updated in place to `8.0`

#### Scenario: Dragging a formula-locked face preserves source integrity

- **WHEN** a user drags a face whose driving dimension is `FormulaLocked` or `LoopLocked`
- **THEN** the shell SHALL NOT overwrite the formula or loop in the `.rs` source and SHALL either apply an explicit downstream feature or report read-only provenance

### Requirement: Progressive Focus and Pro workspace modes share one live document

The desktop shell SHALL provide a one-click toggle between `Focus` (maker-friendly full-bleed canvas, ranged parameter sliders, on-canvas context gizmos, and floating Agent bar) and `Pro` (full Model tree, Rust DSL code editor, B-Rep diagnostics, and engineering drawings). Switching workspace modes SHALL preserve active document revision, camera state, selection, and undo history without reloading the document.

#### Scenario: Switching between Focus and Pro modes preserves live session state

- **WHEN** a user switches from `Focus` mode to `Pro` mode and back while an assembly face is selected at a custom camera orbit
- **THEN** the selection, camera orientation, revision counter, and undo stack remain identical with zero document rebuild

### Requirement: Desktop Share popover produces shareable visual media without blocking UI

The desktop shell SHALL provide a `Share` popover dedicated to visual showcase outputs—turntable GIFs, parameter/motion sweep GIFs (with optional section cutaway), and Studio RT PNG stills—using background execution so the UI remains responsive and cancellable without mutating the active document. CAD and fabrication exchange formats (`STEP`, `3MF`, `STL`, `DXF`) SHALL remain under the standard `Export` action.

#### Scenario: Sharing a motion sweep GIF leaves the live document unchanged

- **WHEN** a user generates a 360-degree `crank_deg` section-cutaway GIF from the `Share` popover
- **THEN** a valid GIF89a file is written to the chosen path while the live document revision, active `crank_deg` value, and undo history remain unchanged after rendering completes

### Requirement: Viewport pin annotations bind user comments to persistent topology and source locations

The desktop shell SHALL provide a Pin annotation action that resolves a 3D viewport pick via the GPU ID buffer to a persistent `(entity_id, face_id)` pair, joins it with the owning feature's `SourceLocation` when authored in a Rust design source, and delivers a structured annotation payload to the active Agent channel. Clicking empty viewport background SHALL NOT fabricate a topology target and SHALL report an explicit miss.

#### Scenario: Pinning a face on an assembly occurrence resolves topology and source line

- **WHEN** a user activates Pin mode and clicks a face on an occurrence in a 477-body assembly authored in Rust DSL
- **THEN** the GPU ID buffer resolves the exact `(entity_id, face_id)` without running CPU full-scene projection, attaches the owning `.rs` file and line number, and populates the Agent request with the user's comment

#### Scenario: Pinning empty background is refused cleanly

- **WHEN** a user clicks empty background space in Pin mode
- **THEN** no annotation payload is dispatched to the Agent and the shell reports that no geometry was hit

### Requirement: Ranged design parameters render as live bidirectional sliders

Any numeric parameter declared with `#[param(range = lo..hi)]` SHALL surface as an interactive slider in the desktop shell bounded to `[lo, hi]`. Dragging the slider SHALL update the 3D viewport through the zero-rebuild fast path without pushing intermediate undo checkpoints or rebuilding the sidebar tree; releasing the slider SHALL commit a single undo step and write back the updated literal to the owning `.rs` source when AST ownership permits.

#### Scenario: Dragging and releasing a ranged parameter updates geometry and writes back source

- **WHEN** a user drags `#[param(range = 0.0..360.0)] const crank_deg: f64 = 0.0;` to `90.0` and releases the slider
- **THEN** the viewport updates smoothly via the placement/kinematic fast path during drag, exactly one undo step is recorded on release, and the `.rs` declaration is rewritten in place to `90.0`

#### Scenario: Formula-locked parameter refuses silent source overwrite

- **WHEN** a parameter or binding is classified as `FormulaLocked` or `LoopLocked`
- **THEN** the slider indicates read-only / non-rewritable provenance and SHALL NOT corrupt hand-authored control flow in the `.rs` file

### Requirement: Driven kinematic joints can be dragged directly in the 3D viewport

The desktop shell SHALL allow users to drag a driven `Revolute` or `Slider` joint handle directly in the 3D viewport. Dragging SHALL project pointer motion onto the joint's active degree of freedom, update the closed-loop mechanism through the zero-rebuild motion fast path without stalling input events, and commit a single undo step on mouse release.

#### Scenario: Dragging a crank revolute handle drives the closed-loop pistons smoothly

- **WHEN** a user grabs the `crank_drive` revolute handle in the 3D viewport and drags across 90 degrees before releasing
- **THEN** the crankshaft, master rod, link rods, and pistons update continuously via `try_set_motion_parameter` and `viewport_event`, and releasing the mouse commits exactly one undo checkpoint

### Requirement: Interactive 2D drawing workbench displays synchronized BOM balloons and orthographic break views

The native 2D drawing workbench (`cadio-app`) SHALL render resolved drawing sheets containing associative BOM callout balloons and orthographic Break Views using the same kernel-resolved projection as SVG, PDF, and DXF exports. Upstream parameter or assembly edits SHALL refresh balloon item numbers, leader anchors, break-line strokes, and true unshortened dimension text automatically.

#### Scenario: Interactive 2D drawing view updates break-view dimensions and BOM balloons live after a model edit

- **WHEN** a user opens an assembly drawing sheet containing associative BOM balloons and a broken shaft orthographic view in the 2D drawing workbench and then increases the shaft length parameter from `600.0 mm` to `750.0 mm`
- **THEN** the rendered 2D drawing displays the numbered BOM balloons, `Zigzag`/`SCurve` break boundaries, and the updated true unshortened B-Rep length `"750.00"` matching the exported SVG sheet

#### Scenario: Stale BOM balloon association surfaces an explicit refusal diagnostic in the drawing workbench

- **WHEN** an occurrence targeted by a persisted BOM balloon is removed from the document while the drawing sheet is open
- **THEN** the drawing workbench displays a clear refusal banner naming the missing occurrence rather than rendering a stale or misnumbered balloon

### Requirement: Viewport provides real-time wgpu Zebra reflection-stripe and Curvature Comb surface quality diagnostics

The desktop viewport and command surface (`view.zebra`, `view.curvature_comb`) SHALL provide display-only real-time `wgpu` Zebra reflection-stripe shading (adjustable stripe count, orientation, and view/world axis) and exact `SurfaceEval`-backed 3D Curvature Comb overlays (Gaussian, mean, principal, or edge curvature). Toggling or tuning either mode SHALL NOT mutate document revision or undo history, and comb buffers SHALL invalidate automatically on revision changes.

#### Scenario: Enabling Zebra reflection stripes shades curved surfaces with adjustable reflection bands and zero revision change

- **WHEN** a caller invokes `view.zebra` with `enabled: true`, `stripe_count: 16`, `orientation_deg: 0.0`, and `axis: "view"` on a filleted solid in the `wgpu` viewport
- **THEN** the rendered GPU frame displays alternating light/dark reflection stripes across the curved fillet and cylinder surfaces (verifiable by multiple luminance polarity crossings across the curved wall), changing `stripe_count` or `orientation_deg` updates the rendered bands on the next frame, and `session.revision()` and the undo stack remain unchanged

#### Scenario: Enabling Curvature Comb renders exact SurfaceEval quills and refreshes when geometry changes

- **WHEN** a caller invokes `view.curvature_comb` with `enabled: true`, `metric: "mean"`, `scale: 10.0`, and `samples: 24` on a document containing a cylindrical face and a planar face
- **THEN** the GPU overlay uploads non-zero comb line vertices on the cylindrical face whose quill lengths match `|1 / (2R)| * scale` while emitting zero-length quills on the planar face, `session.revision()` remains unchanged, and editing the cylinder radius invalidates and updates the uploaded comb vertices automatically

#### Scenario: Out-of-range Zebra or Curvature Comb parameters refuse cleanly without mutating viewport or document state

- **WHEN** a caller invokes `view.zebra` with `stripe_count: 0`, `stripe_count: 256`, or non-finite `orientation_deg`, OR invokes `view.curvature_comb` with `scale <= 0.0`, `samples < 2`, an unknown metric name, or a nonexistent entity ID
- **THEN** the command returns `CommandError::Refused` naming the offending parameter while preserving the previous viewport diagnostic settings and document revision

### Requirement: Viewport renders assemblies via shared DefinitionId GPU instancing, screen-size LOD tiers, and virtualized assembly tree state

`cadio-viewer::instancing` and `cadio-app/src/gpu/instanced.rs` SHALL share one local-space mesh per `(DefinitionId, LodTier)` across repeated occurrences with deterministic screen-size LOD bucketing and exact per-pixel `(occurrence_id, face_owner)` GPU picking. `tree_virtual.rs` SHALL virtualize assembly trees to visible viewport slices.

#### Scenario: 1,000-occurrence assembly reduces GPU vertex memory by at least 85% while preserving exact GPU picking

- **WHEN** the GPU renderer uploads a 1,000-occurrence assembly instantiating `<= 25` unique part definitions across mixed camera distances
- **THEN** total uploaded shared vertex buffer bytes are `<= 15%` of uninstanced per-occurrence vertex bytes (`>= 6.5x` memory reduction), distant small fasteners select `LodTier::Coarse` while foreground parts select `LodTier::Fine`, and GPU ID-buffer picking over sampled instanced faces returns the exact `(occurrence_id, face_owner)` matching non-instanced picking

#### Scenario: Virtualized assembly tree windows a 2,000-occurrence hierarchy in O(viewport_rows)

- **WHEN** `tree_virtual` holds a 2,000-occurrence nested assembly with a viewport height of `30` rows and scrolls across top, middle, and bottom offsets while expanding and collapsing sub-assemblies
- **THEN** `visible_window(scroll_row, 30)` returns at most `38` rows (`viewport_rows + overscan`) in deterministic pre-order, preserves exact indentation depth and selection state, and clamps out-of-range scroll offsets cleanly without panicking

#### Scenario: Deterministic 500–2,000+ occurrence mid-scale assembly benchmark suite gates build, rebuild, memory, and parity budgets

- **WHEN** `crates/cadio-app/tests/benchmarks/mid_scale_assembly.rs` runs its 500-occurrence CI tier and 2,000-occurrence scale tier benchmarks
- **THEN** both tiers pass deterministically, verifying incremental parameter rebuild evaluation reduction (`>= 3.0x` fewer definitions built), shared instanced GPU vertex memory ratio (`<= 0.15`), virtualized tree window size bound, and bit-identical BOM, world AABB, and clash parity against full replay

### Requirement: Desktop shell and typed command surface expose and render constrained 3D sketches with full agent parity

The desktop shell, `gpu/sketch3d_overlay.rs`, and command registry (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, `observe.sketch_3d`) SHALL expose identical closed-schema 3D Sketch operations across UI, CLI, socket agent, and MCP using theme-token overlays with read-only observation.

#### Scenario: 3D Sketch commands register in command_contract_matrix and render in the 3D viewport

- **WHEN** a session creates and constrains a `Sketch3D` containing `Line3D`, `Arc3D`, and `Spline3D` entities via the command registry
- **THEN** all six commands (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, `observe.sketch_3d`) pass 1-to-1 `command_contract_matrix` schema/dispatch verification, the 3D viewport overlay uploads finite wireframe vertices for every solved 3D curve using theme-token colors (`just ui-tokens`), and `observe.sketch_3d` leaves `session.revision()` unchanged

### Requirement: Windows native desktop host runs Cadio on nsh-platform-windows with full lifecycle and Windows-safe test parity

`cadio-app` SHALL wire `nsh-platform-windows = "=0.10.1"` under `[target.'cfg(target_os = "windows")'.dependencies]` and implement `shell_nsh/windows.rs` with full window lifecycle, dark-mode sync, recovery, UTF-8 path open, and `--new-instance` support. Unix-only symlink test helpers SHALL gate under `#[cfg(unix)]` alongside native Windows security tests.

#### Scenario: Windows production build compiles cleanly and matches the verified NSH dependency graph

- **WHEN** `windows-latest` CI runs `cargo tree --locked --offline -p cadio-app --no-default-features --features nsh` and builds `cadio-app` + workspace test suites
- **THEN** the dependency graph contains `nsh-core v0.10.1` and `nsh-platform-windows v0.10.1`, contains zero `gpui` entries, matches default and `--all-features` graphs, and all core crate unit tests plus `cadio-app` unit and agent IPC tests compile and pass

#### Scenario: Unix symlink tests remain active on Unix while Windows exercises native path confinement

- **WHEN** `cargo test --offline --locked -p cadio-app --test agent` runs on both Unix (`ubuntu-24.04` / `macos-latest`) and Windows (`windows-latest`)
- **THEN** Unix continues running all `std::os::unix::fs::symlink` escape tests, and Windows passes native loopback IPC, token authentication, `..` traversal, and outside-root path confinement tests with zero skipped security contracts

### Requirement: Windows native distribution follows native-distribution v1 with zero end-user interpreter dependencies

`scripts/package-windows.py`, `tools/cadio-installer/src/windows.rs`, and `scripts/install.ps1` SHALL package, install, update, and roll back `x86_64-pc-windows-msvc` `.zip` releases with SHA-256 `checksums.txt` and `schema_version: 1` `latest.json`/`beta.json` per `docs/native-distribution.md` v1. End-user machines SHALL NEVER probe Python, Node.js, jq, Cargo, or package managers.

#### Scenario: Windows package and disposable-home install/upgrade/rollback succeed under interpreter traps

- **WHEN** `scripts/tests/test_windows_installer.py` builds a Windows bundle via `scripts/package-windows.py`, prepends failing trap shims (`python.cmd`, `python3.cmd`, `node.cmd`, `jq.cmd`, `cargo.cmd`) onto `PATH` in a disposable `USERPROFILE`/`LOCALAPPDATA`, and runs `scripts/install.ps1` for fresh install, upgrade, channel switch (`stable` -> `beta`), and injected-failure rollback
- **THEN** fresh install places `cadio.exe` and `cadio-installer.exe` with `cadio.exe --version` matching the release manifest, zero interpreter traps fire, user documents remain untouched, a corrupted archive SHA-256 is refused before activation, and an injected upgrade failure rolls back cleanly leaving the prior version runnable

#### Scenario: windows-latest CI qualifies native desktop build, agent IPC, and Windows installer contract

- **WHEN** a pull request or release workflow executes the `windows-latest` CI job in `.github/workflows/`
- **THEN** CI verifies the `nsh-platform-windows = "=0.10.1"` production graph, runs workspace/app tests including Windows local IPC, packages the `x86_64-pc-windows-msvc` zip + `latest.json` + `checksums.txt`, and passes the disposable-home `install.ps1` verification test

### Requirement: Command registry and inspection surface expose Wave 4A surfacing and Wave 4B vertical workbench operations with full agent parity

The desktop shell and command registry SHALL register every Track 4A surfacing command (`doc.fair_*`, `doc.match_surface`, `doc.subd_to_nurbs`, `doc.nurbs_to_subd`, `observe.surface_continuity`) and Track 4B vertical workbench command (`doc.mold_*`, `observe.draft_analysis`, `doc.create_*`, `doc.add_routing_fitting`, `observe.routing_bom`) with 1-to-1 `command_contract_matrix` parity across UI, CLI, local IPC agent, and MCP.

#### Scenario: All Wave 4A and 4B commands pass command_contract_matrix schema and read-only dispatch checks

- **WHEN** `crates/cadio-app/tests/agent/command_contract_matrix` executes against the live command registry after Tracks 4A and 4B land
- **THEN** every new Track 4A and Track 4B command is discovered once with valid JSON Schema, mutating commands record undoable document entries, and read-only observations (`observe.surface_continuity`, `observe.draft_analysis`, `observe.routing_bom`) leave `session.revision()` unchanged

#### Scenario: Curvature Comb and draft-angle diagnostics remain display-only and adhere to theme tokens

- **WHEN** a session inspects faired surfaces with `view.curvature_comb` or evaluates `observe.draft_analysis` for viewport presentation
- **THEN** all display overlays use theme-token colors (`just ui-tokens` green), never mutate persisted B-Rep geometry or document revision, and fail cleanly on invalid body or face references

### Requirement: Out-of-core streaming mesh cache and hierarchical spatial BVH LOD scale assemblies to 10,000+ occurrences within bounded resident RAM and exact BOM/bounds parity

`cadio-viewer::streaming` and `cadio-app/src/session/streaming_cache.rs` SHALL cache `(DefinitionId, LodTier)` meshes on disk by content digest in pure safe Rust (zero `unsafe`, zero `mmap`) under a `BTreeMap` LRU resident budget, cull invisible subtrees via a 6-plane frustum `StreamingBvh`, and gate a 10,000-occurrence benchmark at `<= 25%` eager RAM with bit-identical BOM and world-bounds parity.

#### Scenario: 10,000-occurrence streaming benchmark stays at or below 25% of eager RAM with zero false-negative culling and exact BOM/bounds parity

- **WHEN** `crates/cadio-app/tests/benchmarks/large_scale_streaming.rs` evaluates a deterministic 10,000-occurrence hierarchical assembly (`>= 40` unique definitions) across multiple camera viewpoints under an LRU resident byte budget
- **THEN** peak resident definition mesh RAM is `<= 25%` of uninstanced eager expansion memory, BVH frustum culling drops out-of-frustum subtrees with zero false negatives against a brute-force AABB-frustum oracle, evicted meshes reload cleanly from disk on camera pan, and `observe.bom` (`10,000` occurrences, per-definition counts/volumes/areas) plus global world AABB match eager evaluation bit-for-bit

#### Scenario: Corrupt or truncated on-disk cache entries are detected via checksum and regenerated safely

- **WHEN** a cached definition mesh file on disk is truncated or has flipped payload bytes prior to reload
- **THEN** `DiskMeshCache` detects the checksum/format mismatch without panicking, invalidates the corrupt file, regenerates the exact mesh from its definition, and reproduces bit-identical geometry

### Requirement: Command registry exposes all Wave 4C–4D PMI, 2D drawing import, CAM, and modal CAE commands with full agent parity

The desktop shell and command registry SHALL register `doc.add_datum_feature`, `doc.add_fcf`, `doc.import_drawing`, `observe.pmi_validate`, `doc.generate_toolpath`, `doc.export_gcode`, `observe.cam_verify`, and `observe.modal_estimate` with 1-to-1 `command_contract_matrix` schema/dispatch parity across UI, CLI, local IPC agent, and MCP, keeping all read-only observations free of document-revision mutation.

#### Scenario: All Wave 4C–4D commands pass command_contract_matrix schema and read-only dispatch checks

- **WHEN** `crates/cadio-app/tests/agent/command_contract_matrix` executes after Tracks 4C and 4D land
- **THEN** every new Track 4C and Track 4D command registers once with a valid closed JSON Schema, read-only verbs (`observe.pmi_validate`, `observe.cam_verify`, `observe.modal_estimate`) leave `session.revision()` unchanged, and `observe.modal_estimate` unconditionally emits `early_warning_only: true` and `EARLY_WARNING_DISCLAIMER`

### Requirement: Studio RT temporally reprojects and denoises interactive frames via SVGF

During interactive camera motion in `RenderMode::StudioRt`, the path tracer SHALL compute screen-space motion vectors from previous-frame projection, validate 2×2 reprojected history taps against normal alignment (`dot >= 0.90`), relative depth, surface/material/body ID, and viewport bounds, integrate radiance and luminance moments via responsive exponential moving average, and run variance-guided A-Trous denoising with 3×3 spatial variance bootstrapping for short history (`history_len < 4`).

#### Scenario: Interactive camera orbit rejects disocclusions without sky or silhouette ghosting

- **WHEN** a camera orbits across an assembly with adjacent metal bodies and a studio ground shadow-catcher
- **THEN** newly disoccluded pixels reject mismatched history taps, pure sky pixels bypass temporal blending, and every frame remains finite with lower variance than raw 1-spp output

#### Scenario: Settled views preserve unbiased progressive convergence and headless determinism

- **WHEN** camera motion stops or headless `view.capture` runs in `RenderMode::StudioRt`
- **THEN** the tracer accumulates unbiased `1/N` progressive samples up to the target sample count and produces deterministic captures matching identical inputs

### Requirement: Hardware Studio RT stays active during interactive camera orbit without rasterizer fallback

When `RenderMode::StudioRt` runs on a hardware ray-query backend without an active section clipping plane or CPU software adapter (and unless `CADIO_RT_INTERACTIVE_RASTER=1` is set), the desktop viewport SHALL remain in Studio RT throughout interactive orbit, pan, and zoom at an adaptive interactive resolution budget with latest-pose superseding, then step up seamlessly to settled full-resolution convergence without flashing back to the rasterizer.

#### Scenario: Dragging or orbiting on hardware ray-query never flashes the rasterizer

- **WHEN** a user orbits or zooms a multi-body assembly in `RenderMode::StudioRt` on a hardware ray-query GPU
- **THEN** the viewport presents live SVGF Studio RT frames continuously during motion and retains the latest RT frame on screen while stepping up to settled `64/64 spp` convergence

#### Scenario: CPU software adapters and explicit opt-out keep rasterizer interaction

- **WHEN** `RenderMode::StudioRt` runs on a CPU software adapter, with an active section plane, or with `CADIO_RT_INTERACTIVE_RASTER=1`
- **THEN** interactive camera drags fall back safely to the interactive rasterizer while idle views still converge progressively in Studio RT

### Requirement: Full Cadio WebAssembly host runs Focus UI and `wgpu` 3D viewport on `nsh-platform-web`

`cadio-app` SHALL provide an `nsh-web` Cargo feature targeting `wasm32-unknown-unknown` backed by `nsh-platform-web = "=0.11.0"` and `nsh-gpu = "=0.11.0"`, mounting the full Focus UI (`shell_nsh`) and real `wgpu` 3D viewport (`ModelRenderer`) in `crates/cadio-app/src/shell_nsh/web.rs` while keeping all five core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) free of windowing, GPU, and browser/JS dependencies.

#### Scenario: `cadio-app` compiles cleanly to `wasm32-unknown-unknown` with zero warnings

- **WHEN** `just web-check` runs `RUSTFLAGS="-D warnings" cargo check --offline --locked --target wasm32-unknown-unknown -p cadio-app --no-default-features --features nsh-web`
- **THEN** the build succeeds with zero errors and zero compiler warnings
- **AND** `just arch-check` and `just ui-layering` confirm that `nsh-platform-web`, `wasm-bindgen`, `web-sys`, `js-sys`, and `web-time` remain strictly confined to `cadio-app`

#### Scenario: Web workbench mounts Focus UI with embedded example documents and in-browser export/download hooks

- **WHEN** `shell_nsh::web` initializes the browser `WorkbenchRoot` or handles NSH host events (`cadio.open_example`, `cadio.open_text`, `cadio.export`, `cadio.theme`)
- **THEN** embedded example documents including `Motor plate` (`.cadio`) and `Two plates` (`.step` assembly) load directly from memory with zero host filesystem reads
- **AND** saving or exporting (`.cadio`, `.step`, `.stl`, `.3mf`, `.glb`, `.svg`) serializes the artifact in memory and emits a `cadio.download` host message carrying filename, MIME type, encoding, and payload data without attempting OS modal file dialogs

### Requirement: Native-only host capabilities are explicitly gated on `wasm32-unknown-unknown`

On `wasm32-unknown-unknown`, `cadio-app` SHALL gate native-only IPC, CLI, threading, hardware ray-query, disk-backed streaming cache, and OS modal panel modules behind `#[cfg(not(target_arch = "wasm32"))]`, route `Instant`/`SystemTime` through `web-time`, and use CPU ray-picking without blocking GPU readbacks.

#### Scenario: Browser build avoids `std::time` panics, OS thread spawns, and synchronous GPU readbacks

- **WHEN** the `wasm32-unknown-unknown` `nsh-web` build evaluates documents, ticks animations/timers, handles pointer hover/click picking, or renders `wgpu` viewport frames
- **THEN** monotonic and wall-clock timestamps resolve through `web-time` rather than panicking `std::time` stubs
- **AND** document rebuilds execute synchronously in-place without spawning OS threads, viewport picking routes through CPU ray-picking without blocking `device.poll`, and native-only IPC/LSP/MCP/hardware ray-query/disk-cache paths stay explicitly excluded on `wasm32`

### Requirement: Focus Create and Adaptive Context Rail expose unified custom feature packages

The Focus Create popover (`focus:create_popover`) SHALL list registered standalone custom features (both open-source `.rs` DSL packages and optional `.wasm` compute modules) under a `Custom features` section for one-click insertion, and the Adaptive Context Rail (`focus:adaptive_rail`) SHALL expose `Edit Feature` (`focus:rail:custom_params`) when a custom-feature solid is selected.

#### Scenario: Mouse-only user inserts a custom feature package from Focus Create with one click

- **WHEN** a user opens `focus:create_popover` via `focus:create_trigger` and clicks a registered `.rs` DSL package (`focus:create:cf:cadio.dsl/mounting_gusset`) or `.wasm` compute module (`focus:create:cf:cadio.wasm/finned_heatsink`)
- **THEN** the feature evaluates through its backend with its default parameters, builds a validated B-Rep solid via `cadio-kernel`, closes `focus:create_popover`, selects the primary created solid, and opens `focus:parameters_drawer` on the `Params` tab
- **AND** selecting a custom-feature solid surfaces `focus:rail:custom_params` in `focus:adaptive_rail` without regressing popover height clamping or non-custom-feature rail actions

### Requirement: Focus Inspector renders custom feature typed parameter schemas with live validation and undo/redo

When the active Focus Inspector target belongs to a `CustomFeatureInstance`, `focus_feature_params` SHALL render the feature's typed parameter schema with runtime badge, units, steppers, live numeric inputs, bounds validation, and a suppress toggle, committing valid edits via `doc.edit_custom_feature` as single `doc.undo`/`doc.redo` steps and falling back to read-only display when the authoring package is not loaded.

#### Scenario: Editing custom feature parameters in Focus Inspector validates bounds and supports undo/redo

- **WHEN** a `.rs` DSL or `.wasm` custom feature is inspected in `focus:parameters_drawer` and the user enters an out-of-range value, then edits valid length, angle, count, and boolean parameters, and then invokes `doc.undo` and `doc.redo`
- **THEN** out-of-range or non-numeric input is rejected with an inline validation message without mutating the document or revision
- **AND** each valid edit re-evaluates the package, rebuilds the B-Rep solid with updated geometry while keeping the custom feature selected, and reverts/reapplies cleanly in one `doc.undo`/`doc.redo` step

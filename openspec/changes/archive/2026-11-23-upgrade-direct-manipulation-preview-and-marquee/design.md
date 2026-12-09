# Design

## Layering & Boundary Discipline

- **Viewer Geometric Closure (`crates/cadio-viewer/`):**
  - `MarqueeMode::{Window, Crossing}`, `Pick::in_rect`, and `Selection::apply_box` operate purely on `SceneEntity`, `CameraState`, `Viewport`, `Point2`, `PickFilter`, and `Pick` with zero GPUI/wgpu dependencies (`just ui-layering`).
  - `Window` (`from.x <= to.x`) matches geometry whose projected outline lies wholly inside the normalized rectangle (all pieces of a face owner must project and lie inside).
  - `Crossing` (`from.x > to.x`) uses exact 2D Liang-Barsky segment-rect clipping plus even-odd corner containment so even a box wholly inside a large projected face selects that face cleanly.
  - `PickFilter::Both` resolves matching faces first and falls back to matching edges when no faces matched inside the box.
- **Session Contract (`crates/cadio-app/src/session/`):**
  - `Session::pick_rect` and `Session::box_select` wrap `cadio_viewer::Pick::in_rect` + `Selection::apply_box` without touching GPU types.
  - Closed-schema `#[serde(deny_unknown_fields)]` commands registered in `builtin.rs`:
    - `select.box` (`off_tile`): applies `Window` / `Crossing` box selection (`mode` optional, inferred from `x1 >= x0` vs `x1 < x0`).
    - `select.box_mode` (`on_tile`, shortcut `w`): toggles or sets viewport box-select drag mode (UI state owned by `Shell`).
    - `ui.gizmo_mode` (`off_tile`, shortcut `g`): sets or cycles `Dimension -> Move` (or explicit `Dimension | Move | Off`).
    - `ui.gizmo_drag` (`off_tile`): drags a named active `gizmo:*` handle by `delta` world units (optional grid `snap`).
    - `ui.task_preview` (`off_tile`): enables/disables or toggles live pre-commit task preview.
    - `ui.task_slot` (`off_tile`): activates or clears a named selection slot (`id`, `a`, `b`, `edges`, etc.) on the open task.
- **Live Pre-Commit Task Preview (`shell/task_preview.rs`):**
  - `Shell::refresh_task_preview` hashes `(revision, rollback, command, params, task_preview_enabled)` into `TaskPreviewCache`. When stale and applicable (`preview_tone` returns `Some`), it clones `session.clone_document()` into a scratch `Session`, executes the task command against `self.registry` using an ephemeral `UiSnapshot`, compares before/after features, and produces:
    - `Ready(TaskPreviewData)`: `hidden_sources` (suppressed or replaced features hidden from `Shell::scene()`), `task_preview:{idx}` entities marked `Emphasis::Preselected`, preview `PreviewTone::{Additive, Modify, Subtractive}`, and `tool_wireframes` (source tool edges for subtractive booleans/cuts).
    - `Refused { reason, conflicts }`: early pre-commit refusal reason and conflict entity IDs rendered in `t.axis_x` before the user clicks `Run`.
  - **Picking Separation:** `has_active_task_preview()` routes viewport click/hover picking through `self.session.pick_at(x, y)` (committed geometry only), preventing synthetic `task_preview:*` IDs from corrupting picks.
- **Task Selection Slots (`TaskState`):**
  - Opening a task saves the active `PickFilter` once if `task_recommended_filter` suggests `Edges` (`doc.fillet`) or `Faces` (`doc.shell`, `doc.boolean`, `doc.combine*`, `doc.cut`, `doc.fit`, `doc.place`, etc.), restores it on task cancel/commit, and drops auto-restore if the user explicitly overrides `select.filter`.
  - Floating `task:banner` at top-center (`max_w = 460 px`) keeps top-left HUD stack and top-right `ViewCube` unobstructed while surfacing contextual slot hints, live refusal status, preview toggle, `Run`, and `×`.
- **3D Direct Manipulation Gizmos (`shell/gizmo.rs`):**
  - Priority order: active `Pending` build > active `TaskState` > selected committed `Feature` (disabled while Sketching, Picker open, empty doc, or `GizmoMode::Off`).
  - Handles anchor on outer faces/edges along transformed world axes (via `Placement::apply` / local cardinal planes) and project to screen-constant `44 px` stems with `18 × 18 px` tip hitboxes clear of body interiors.
  - Dragging solves closest parameter along the 3D ray-axis line (`axis_param_under_screen`) with pixel projection fallback when the axis is near screen-parallel, supports `Shift` `1.0` snapping, groups committed edits into one `begin_edit()` / `end_edit()` undo step, and paints `gizmo:badge` with value + delta.
- **Visual Tokens (`just ui-tokens`, `just ui-type`):**
  - Zero color or font-size literals outside `theme.rs`; all gizmos, marquees, preview tones, slot dots, and banners derive from `Tokens` (`accent`, `ok`, `warning`, `axis_x`, `axis_y`, `axis_z`, `card`, `card_border`, `ink`, `muted`, `text_micro`, `text_caption`, `text_body`).

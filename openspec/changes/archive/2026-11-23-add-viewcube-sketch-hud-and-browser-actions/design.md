# Design

## Dependency boundaries and architectural invariants

Per `docs/architecture.md` and `just ui-layering`, `crates/cadio-app/src/session/`
stays strictly free of `gpui`, `winit`, and `wgpu`; `crates/cadio-app/src/gpu.rs`
remains the sole module in the workspace naming `wgpu` and is untouched; and
`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, and
`cadio-design` remain unchanged.

Every colour painted in the ViewCube, Sketch HUD, browser rows, and context
menu derives from `theme::Tokens` in `crates/cadio-app/src/theme.rs`
(`just ui-tokens`), and every typography size uses `Tokens::text_*`
(`just ui-type`). Existing published handle names (`viewport`, `sketch:add`,
`sketch:bar`, `sketch:arc`, `sketch:depth`, `sketch:close`, `sketch:cancel`,
`viewport:compass`, `compass:x`, `compass:y`, `compass:z`, `tree:feature:{id}`,
`tree:detail:{id}`) retain their semantics and unobstructed click regions so all
prior Wave 0–Wave 2 test suites remain intact.

## Session feature actions, `ui.task` pre-fill, and command stubs (`crates/cadio-app/src/session/`)

### Feature visibility and rename methods (`session/mod.rs`)

- `pub fn set_feature_hidden(&mut self, id: &str, hidden: bool) -> Result<Feature, String>`:
  1. Look up the feature index matching `id`; return `Err(format!("no feature `{id}`"))`
     if absent.
  2. If `self.document.features[index].hidden == hidden`, return
     `Ok(self.document.features[index].clone())` without creating a redundant
     undo checkpoint.
  3. Otherwise call `self.checkpoint()`, set
     `self.document.features[index].hidden = hidden`, and when `hidden` is
     `true`, call `self.view.selection_mut().forget(&cadio_viewer::EntityId::new(id))`
     so hidden geometry never retains stale selection picks or hover preselection.
  4. Return `Ok(self.document.features[index].clone())`.
  5. Note: `Session::scene()`, `Session::scene_key()`, `Session::scene_bounds()`,
     and `Shell::gpu_scene_key()` already filter on `!feature.suppressed && !feature.hidden`,
     and `Shell::call` triggers scene sync/fit on `doc.*` mutations.
- `pub fn rename_feature(&mut self, id: &str, name: &str) -> Result<Feature, String>`:
  1. Trim `let trimmed = name.trim();`. If `trimmed.is_empty()`, return
     `Err("feature name cannot be empty".to_owned())` before checkpointing or
     mutating state.
  2. Look up the feature index matching `id`; return `Err(format!("no feature `{id}`"))`
     if absent.
  3. If `self.document.features[index].name == trimmed`, return
     `Ok(self.document.features[index].clone())` without checkpointing.
  4. Otherwise call `self.checkpoint()`, set
     `self.document.features[index].name = trimmed.to_owned()`, and return
     `Ok(self.document.features[index].clone())`.
  5. Persistent `feature.id` is never modified: occurrences, recipes, design
     identities, selection picks, and authored `Record` targets remain valid.

### Command registrations and `TaskBeginParams` (`session/builtin.rs`)

- Extend `TaskBeginParams` while preserving `#[serde(deny_unknown_fields)]`:
  ```rust
  #[derive(Debug, Deserialize, JsonSchema)]
  #[serde(deny_unknown_fields)]
  pub struct TaskBeginParams {
      pub command: String,
      #[serde(default)]
      pub params: Option<AnyJson>,
  }
  ```
  - Existing calls omitting `params` (`{ "command": "doc.shell" }`) continue to
    deserialize identically.
  - Inside `ui.task`, validate that `command` is registered (`UnknownCommand` if
    not) and that any supplied `params` value is a JSON object (`InvalidParams`
    if non-object), while remaining side-effect-free on `Session`.
- Register four closed-schema (`#[serde(deny_unknown_fields)]`) `.off_tile()`
  commands:
  1. **`doc.set_hidden`** (`HiddenParams { id: String, hidden: bool }` -> `FeatureInfo`,
     label `"Visibility"`, `Group::Modify`, `.recorded().on_selection("id").off_tile()`):
     calls `ctx.session.set_feature_hidden(&params.id, params.hidden)`. Because it
     is `.recorded()`, `doc.save` and `program::replay` restore hidden state
     without changing `cadio-model` document syntax.
  2. **`doc.rename_feature`** (`RenameParams { id: String, name: String }` -> `FeatureInfo`,
     label `"Rename"`, `Group::Modify`, `.recorded().on_selection("id").off_tile()`):
     calls `ctx.session.rename_feature(&params.id, &params.name)`. `task_fields`
     derives an `Entity` target slot for `id` and a `Text` input field for
     `name` from its schema automatically.
  3. **`sketch.toggle_snap`** (`NoParams` -> `SketchSnapInfo { toggle: bool }`,
     label `"Toggle snap"`, `Group::Document`, `.off_tile()`):
     side-effect-free on `Session`; returns `Ok(SketchSnapInfo { toggle: true })`
     for `Shell` to toggle active sketch 1 mm grid snap.
  4. **`ui.tree_menu`** (`TreeMenuParams { id: String }` -> `TreeMenuInfo { open: bool, id: String }`,
     label `"Tree menu"`, `Group::System`, `.off_tile()`):
     validates that `params.id` exists in `ctx.session.features()`, returning
     `CommandError::Refused(format!("no feature `{}`", params.id))` when missing,
     and otherwise returning `Ok(TreeMenuInfo { open: true, id: params.id })`
     without mutating `Session`.

## Interactive 3D ViewCube & Axis Triad (`crates/cadio-app/src/shell/mod.rs`)

- `Shell::compass` renders inside `named("viewport:compass", ...)`:
  - **Camera-aligned projection basis:** compute `(forward, right, up)` from the
    camera's `(yaw, pitch)` matching `CameraState`'s orbit convention so the
    projection remains non-singular even at `Top` view (`PITCH_LIMIT`) and agrees
    with the main viewport orientation.
  - **3D wireframe cube & colored axis triad:**
    - Project the 8 unit-cube corners `[-1, 1]^3` and 12 edges onto an ~84×84
      widget `canvas`.
    - Classify each edge by its midpoint depth relative to `forward`: back-facing
      edges paint in subdued `Tokens::rule` / `Tokens::muted`; front-facing edges
      paint in higher-contrast `Tokens::dim` / `Tokens::ink` so 3D orientation
      reads cleanly at any orbit angle.
    - Draw the 3 positive world axis spokes `(0,0,0) -> (1,0,0)` (`Tokens::axis_x`),
      `(0,1,0)` (`Tokens::axis_y`), and `(0,0,1)` (`Tokens::axis_z`), attenuating
      spokes pointing away (`axis.dot(forward) > 0.05`) consistently with the
      hollow chip treatment.
  - **Clickable axis chips (`compass:x`, `compass:y`, `compass:z`):**
    Remain positioned at the projected axis tips inside the compass box as
    `named_command(..., "view.named", ...)` targeting `"right"`, `"top"`, and
    `"front"`, preserving all existing `tests/view.rs` and `tests/press.rs`
    contracts.
  - **1-click canonical view strip:**
    Positioned directly beneath the cube canvas inside `viewport:compass`,
    containing four `named_command` pills:
    - `compass:front` -> `view.named { "name": "front" }`
    - `compass:top` -> `view.named { "name": "top" }`
    - `compass:right` -> `view.named { "name": "right" }`
    - `compass:iso` -> `view.named { "name": "iso" }`
    When the current camera `(yaw, pitch)` matches a `NamedView` within `1e-3`
    rad, that pill renders active styling (`Tokens::accent_soft` / `Tokens::accent_ink`),
    otherwise `Tokens::chip` / `Tokens::ink`. Mouse-down handlers on compass
    buttons stop propagation so clicking the ViewCube or view strip never orbits
    or clears viewport selection underneath.

## Interactive Sketch HUD & Snap Resolution (`crates/cadio-app/src/shell/mod.rs`)

### Sketch state & live `(u, v)` cursor tracking

- Extend `Shell` and `Sketch`:
  - `Shell::sketch_grid_snap: bool` initialized to `false` (default off; toggled
    by `Shell::call("sketch.toggle_snap", ...)`; reset to `false` on `doc.new`).
  - `Sketch` adds `cursor: Option<cadio_model::Point2>` (resolved snapped plane
    `(u, v)` point) and `snap: Option<SketchSnapKind>` where:
    ```rust
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SketchSnapKind {
        CloseLoop,
        Origin,
        Horizontal,
        Vertical,
        Grid,
    }
    ```
  - On pointer hover/move over `sketch:add` (`drag_to` when `self.drag.is_none()`
    and `self.sketch.is_some()`), intersect the ray with `sketch.plane` via
    `camera.on_plane(...)`, compute local `(u, v)` via `plane.to_2d(world)`,
    resolve the snapped target via `resolve_sketch_snap`, store `(cursor, snap)`,
    and trigger `cx.notify()`. If the ray misses the plane (edge-on), clear
    `cursor` and `snap` to `None`.

### Deterministic snap resolution (`resolve_sketch_snap`)

Given `raw_uv`, optional `screen_px: (f32, f32)`, `camera`, `viewport`,
`sketch.plane`, `sketch.points`, `sketch.arc_armed`, `shift_held: bool`, and
`grid_snap: bool`:

1. **`CloseLoop` (`<= 12.0 px` screen threshold):**
   Active when `!sketch.arc_armed && sketch.points.len() >= 3` and the screen
   distance between `screen_px` and projected `sketch.points[0]` is `<= 12.0`.
   Resolves to `(sketch.points[0], Some(SketchSnapKind::CloseLoop))`.
2. **`Origin` (`<= 0.15 mm` plane distance):**
   Active when `raw_uv.x.hypot(raw_uv.y) <= 0.15`.
   Resolves to `(Point2::new(0.0, 0.0), Some(SketchSnapKind::Origin))`.
3. **`Horizontal` / `Vertical` (`<= 0.08 mm` soft threshold or `Shift` forced):**
   Active when `!sketch.arc_armed` and `let Some(prev) = sketch.points.last()`.
   Let `du = raw_uv.x - prev.x`, `dv = raw_uv.y - prev.y`, and let
   `quantize = |v: f64| if grid_snap { v.round() } else { (v * 10.0).round() / 10.0 }`:
   - If `shift_held`: always force the closer axis (`dv.abs() <= du.abs()` ->
     `Horizontal` locking `v = prev.y` with `u = quantize(raw_uv.x)`; else
     `Vertical` locking `u = prev.x` with `v = quantize(raw_uv.y)`).
   - Else if `dv.abs() <= 0.08 || du.abs() <= 0.08`: pick the tighter axis
     (`dv.abs() <= du.abs()` -> `Horizontal`, else `Vertical`), locking that
     coordinate to `prev` and quantizing the free axis.
4. **`Grid` (opt-in `1.0 mm` grid when `grid_snap == true`):**
   Resolves to `(Point2::new(raw_uv.x.round(), raw_uv.y.round()), Some(SketchSnapKind::Grid))`.
5. **Fallback (`None`):**
   Quantizes both axes to `0.1 mm` (`(raw_uv.x * 10.0).round() / 10.0`,
   `(raw_uv.y * 10.0).round() / 10.0`), normalizing `-0.0` to `0.0`.

Both live hover preview (`drag_to`) and point commitment (`end_drag` /
`sketch_add`) call `resolve_sketch_snap`, guaranteeing WYSIWYG parity between the
HUD rubber-band and the committed point. Note that `sketch.arc_armed` disables
`CloseLoop` and `Horizontal`/`Vertical` during arc through-point placement so
existing arc workflows remain unaffected, while `sketch_close` continues to
refuse fewer than 3 points with the existing refusal text.

### HUD controls (`sketch:bar`, `sketch:snap`, `sketch:readout`) & canvas overlays (`sheet()`)

- **`sketch:bar`** keeps `sketch:arc`, `sketch:depth`, `sketch:close`, and
  `sketch:cancel`, and adds:
  - **`sketch:snap`**: `named_command("sketch:snap", "sketch.toggle_snap", json!({}), ...)`
    displaying `"Grid 1mm ●"` (`Tokens::accent_soft`/`Tokens::accent_ink`) when
    enabled and `"Grid 1mm"` (`Tokens::chip`/`Tokens::ink`) when disabled.
  - **`sketch:readout`**: `named("sketch:readout", ...)` formatted in tabular
    monospace (`Tokens::text_caption`), displaying live plane coordinates `(u, v)`
    in the document unit (`self.session.unit().as_str()`), segment length and
    polar angle relative to `points.last()` when at least 1 point is placed, and
    the active snap badge (`Close`, `Origin`, `H`, `V`, `Grid`) in `Tokens::ok`
    when snapped (or a waiting-on-plane prompt before first pointer move).
- **Canvas overlays in `sheet()`** (active across both GPU and CPU viewport
  paths):
  - Committed profile polyline/arcs in `Tokens::accent`.
  - Vertex markers at every committed point (`points[0]` emphasized in
    `Tokens::ok` when `CloseLoop` snap is active).
  - Live rubber-band line from `points.last()` to `sketch.cursor`, painted in
    `Tokens::ok` whenever `sketch.snap.is_some()` and `Tokens::accent` otherwise.
  - Snap marker (ring/crosshair at `sketch.cursor` in `Tokens::ok`) and faint
    alignment guide when snapped to `Horizontal`, `Vertical`, `Origin`, or
    `CloseLoop`.

## Browser Inline Visibility, Right-Click Context Menu & Task Pre-fill (`crates/cadio-app/src/shell/mod.rs`)

### `ui.task` optional `params` pre-fill

- In `Shell::call("ui.task", ...)`, after `seed_task_params(...)`:
  1. Inspect `params.get("params")`: if present and non-null, require a JSON
     object (`InvalidParams` otherwise), and merge each `(key, val)` via
     `params::set_task_param(&self.registry, &target, &mut seeded, key, val.clone())`.
  2. Derive `fields = params::task_fields(&self.registry, &target, &seeded)` after
     pre-fill so `first_task_number_row(&fields)` and `focused_text` match the
     pre-filled state (e.g., opening `doc.rename_feature` pre-fills `id` and
     `name` and focuses `task:input:name` immediately for typing/Enter commit).

### Inline `tree:vis:{id}` row control

- Each `tree:feature:{id}` row in `Shell::browser` preserves its `named_command`
  binding (`"select.entity"`, `{ "entity": feature.id, "additive": false }`) and
  left-click / shift-click selection behavior at the row centre:
  - Leading region (`flex_1().min_w_0().overflow_hidden()`): box icon +
    `feature.name` (with placement / rolled-back / hidden status styling in
    `Tokens::muted` when `feature.hidden` or rolled back).
  - Trailing region (`flex().items_center().gap_1().flex_none()`): `feature.id`
    chip and inline `tree:vis:{id}` eye button (`named_command(format!("tree:vis:{}", feature.id), "doc.set_hidden", json!({ "id": feature.id, "hidden": !feature.hidden }), ...)`).
  - Because `tree:vis:{id}` sits at the trailing edge of the row, the row centre
    `(row.x + row.width / 2, row.y + row.height / 2)` remains completely
    unobstructed for selection and shift-selection.
  - Mouse-down (`MouseButton::Left`) and click on `tree:vis:{id}` call
    `cx.stop_propagation()` so toggling visibility never fires parent row
    selection.

### Floating `tree:menu` context menu and dismissal rules

- `Shell` holds `tree_menu: Option<TreeMenuState>` storing `id: String` and
  optional pointer anchor `Point<Pixels>`.
- Right-clicking `tree:feature:{id}` (`on_mouse_down(MouseButton::Right, ...)`)
  records the pointer position and calls `this.call("ui.tree_menu", json!({ "id": id }), cx)`.
- `Shell::call("ui.tree_menu", ...)` dispatches through `Registry::call` to
  validate that `id` exists; on `Ok`, it sets `self.tree_menu` and clears
  `self.switcher = false`.
- `Shell::render` renders `self.tree_menu(&t, tree_anchor.as_ref(), cx)` at root
  overlay level (above the scrollable browser pane so it is never clipped),
  anchoring at the stored pointer coordinate or falling back to last frame's
  `tree:feature:{id}` handle bounds when invoked programmatically without pointer
  coordinates.
- The `named_div("tree:menu", ...)` menu contains 5 `named_command` rows:
  1. `tree:menu:visibility` -> `doc.set_hidden` (`{ "id": id, "hidden": !feature.hidden }`)
  2. `tree:menu:suppress` -> `doc.set_suppressed` (`{ "id": id, "suppressed": !feature.suppressed }`)
  3. `tree:menu:rollback` -> `doc.rollback` (`{ "index": target_index }` where
     `target_index = index + 1`, or `total` if `computed == index + 1 && computed < total`)
  4. `tree:menu:rename` -> `ui.task` (`{ "command": "doc.rename_feature", "params": { "id": id, "name": feature.name } }`)
  5. `tree:menu:delete` -> `doc.delete_feature` (`{ "id": id }`)
- Deterministic dismissal occurs on all four triggers:
  1. **`ui.escape`:** closes `self.tree_menu = None` first (returning
     `json!({ "escaped": "tree_menu" })` when no confirm/switcher/picker/pending
     is above it) without clearing selection or dismissing findings.
  2. **Outside viewport drag / pointer down:** `begin_drag` in the viewport (or
     non-menu root mouse down) closes `self.tree_menu = None`.
  3. **Document change:** any succeeding `doc.*`, `edit.undo`, or `design.*`
     command (or missing feature id at render time) clears `self.tree_menu = None`.
  4. **Menu action execution:** clicking any `tree:menu:*` row or executing one
     via `system.press` closes `self.tree_menu = None` before/after dispatching
     the row's command.

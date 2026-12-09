# Cad desktop shell

## Purpose

Define observable Wave 10 sketch editing, high-frequency sketch tools, lightweight
2D constraints, browser/history UX upgrades, 3D interference visualization, and
assembly explode inspection across `crates/cadio-app/` and `crates/cadio-viewer/`
while leaving `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design`,
`theme.rs`, and fixed chrome heights unchanged.

## ADDED Requirements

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

Within the `cadio-app` sketch layer (without modifying `cadio-model`,
`cadio-kernel`, or `cadio-exchange`), the sketch HUD and `sketch.constrain`
SHALL support `Horizontal`, `Vertical`, `Equal`, `Concentric`, and
`Distance(f64)` constraints enforced by an iterative projection solver during
vertex drags and edits, displaying on-canvas constraint glyphs (`H`, `V`, `=`,
`◉`, distance value) and an under-/fully-/over-constrained status badge in
`sketch:bar`.

#### Scenario: Assigning 2D constraints enforces invariants during vertex drags and updates glyphs and DOF badge

- **WHEN** constraints (`Horizontal`, `Vertical`, `Equal`, `Concentric`, `Distance(f64)`) are assigned via `sketch:bar` controls or `sketch.constrain` and a vertex is subsequently dragged or moved via `sketch.move_vertex`
- **THEN** the iterative projection solver converges constrained vertices/arcs within `1e-6` tolerance (or surfaces `"Over-constrained"` cleanly without `NaN` when contradictory), on-canvas constraint glyphs (`sketch:constraint:{idx}` rendering `H`, `V`, `=`, `◉`, or the distance value) track the updated geometry anchors, and `sketch:constraint_status` updates deterministically between `"Under-constrained"`, `"Fully constrained"`, and `"Over-constrained"` based on constraint Jacobian rank (`2 * V - rank(J)`)

#### Scenario: Invalid constraint assignments refuse clearly without altering sketch geometry

- **WHEN** `sketch.constrain` specifies an out-of-range segment/point index, non-positive or non-finite `Distance`, `Equal` across mismatched straight/arc geometry or identical segments, or `Concentric` on non-arc segments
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

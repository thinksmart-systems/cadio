# Design

## Architectural & Layering Boundaries

- **Crate & Module Ownership (`docs/architecture.md`, `just ui-layering`):**
  - `cadio-model`, `cadio-kernel`, `cadio-exchange`, and `cadio-design` are untouched in Wave 10.
  - `crates/cadio-viewer/src/frame.rs` remains free of `gpui`, `winit`, `wgpu`, and `raw_window`, adding only pure geometric `SceneEntity::bounds(&self) -> Option<Bounds>` so `Session::scene_bounds`, `Session::entity_bounds`, and display explode centroids share one bounds implementation.
  - `crates/cadio-app/src/session/` remains free of `gpui`, `winit`, `wgpu`, and `raw_window`, owning display-only `ViewState::{isolated, explode}`, cached pairwise/fit interference evaluation via existing `cadio_model::OccurrencePlacement::apply` and `cadio_kernel::interference::interference`, and closed-schema Wave 10 command registrations (`sketch.edit`, `sketch.move_vertex`, `sketch.construction`, `sketch.offset`, `sketch.project_edges`, `sketch.constrain`, `ui.isolate`, `ui.unisolate`, `view.zoom_feature`, `view.explode`, `observe.clash`).
  - `crates/cadio-app/src/shell/` owns interactive sketch re-edit state, `CenterRect`/`Slot` tools, construction/projected reference geometry, the 2D constraint model + iterative projection solver, Browser/History double-click dispatch, `tree:menu` extensions, `explode:bar` HUD, and 3D red interference highlighting across GPU and CPU paths.
- **Design Tokens & Fixed Chrome (`just ui-tokens`, `just ui-type`):**
  - Zero color or font-size literals outside `crates/cadio-app/src/theme.rs`. Red interference highlights and over-constrained alerts reuse `Tokens::axis_x` (`rgb(0xd9534f)`); satisfied constraints/snaps reuse `Tokens::ok`; amber warnings reuse `Tokens::warning`; active controls reuse `Tokens::accent` / `Tokens::accent_soft` / `Tokens::accent_ink`.
  - Fixed shell chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) remain untouched. New Wave 10 commands remain `.off_tile()` or fit within existing viewport HUD / `sketch:bar` / `tree:menu` / `viewport:nav` surfaces without triggering duplicate overflow sections in `shell/ribbon.rs`.

## 1. Sketch Re-Edit (Edit Sketch) & In-Place Commit (`session/`, `shell/sketch.rs`, `shell/canvas.rs`)

- **Command Surface (`sketch.edit` & `sketch.move_vertex`):**
  - `sketch.edit` (`Group::Document`, `.off_tile()`, `SketchEditParams { id: String }`) validates that `id` exists in `Session::features()` and its `recipe` uses `cadio_model::commands::CREATE_PROFILE`. Non-profile features (`doc.create_body`, `doc.create_cylinder`, `doc.fillet`, `doc.occurrence`, fixture geometry) refuse cleanly with an explanatory error naming the feature ID and command; unknown IDs refuse with `"no feature `{id}`"`.
  - `sketch.edit` leaves `Session` revision, `undo_depth`, and `dirty` unchanged and returns `SketchEditInfo { open: true, id, plane, at, depth, points, arcs }`.
  - `sketch.move_vertex` (`Group::Document`, `.off_tile()`, `SketchMoveVertexParams { index: usize, x: f64, y: f64 }`) validates finite `(x, y)` and moves vertex `index` on the active sketch (running the 2D constraint solver afterwards) so both pointer drags and headless/agent tests share one deterministic path.
- **Loading Existing Profile State (`Shell::enter_sketch_edit`):**
  - Extracts `plane` (default `"xy"`), `at` (default `0.0`), `below` (default `1.0`), `above` (default `1.0`), `points`, `arcs`, `holes`, and `dimensions` from `feature.recipe`.
  - Resolves `sketch.plane = canonical_plane(&plane_name, at)` so sketches originally created on an offset planar face (`at != 0.0`) re-open directly on that exact host plane, framing `Normal-To` in `Orthographic` projection while saving `previous_camera`.
  - If `recipe.params` had scaled `width` / `height` differing from `Session::span_of(&points)`, loads the effective scaled vertices/arcs produced by `Session::profile_from_recipe` so the editable contour matches the current 3D solid exactly.
  - Records `edit_target: Option<SketchEditTarget>` (`id`, `original_below`, `original_above`, `original_at`, `holes`) on `Sketch` and restores any session-cached 2D constraints for `id` (`Shell::sketch_constraints: BTreeMap<String, Vec<SketchConstraint>>`).
- **Vertex Dragging & Dimension Editing in `canvas.rs`:**
  - When `self.sketch.is_some()`, `begin_drag` checks whether a left-mouse press falls within `10 px` screen distance of an existing `hud.vertices[i]` (and not in `CloseLoop` click mode while adding new polyline points). If hit, initiates `SketchVertexDrag { index }` instead of viewport orbit; `drag_to` projects the pointer onto `sketch.plane` (`camera.on_plane`) with active snap resolution, updates `points[index]`, and invokes `solve_constraints(Some(index))`; `end_drag` finishes the vertex move cleanly.
  - Clicking `sketch:dim` or a `Distance` constraint pill (`sketch:constraint:{idx}`) opens numeric entry (`sketch.typed` / inline value edit) or `sketch.constrain` updates the target distance and re-solves the contour.
- **In-Place Commit via `doc.set_params` (`Shell::sketch_close`):**
  - When `sketch.edit_target` is `Some(target)`:
    - Filters out construction lines and projected reference edges (extruding only the solid contour `points` + `arcs`).
    - Recomputes `natural_width` and `natural_height` from the edited `points` span (`Session::span_of`) and sends them in `doc.set_params` alongside `points`, `arcs`, `below`, `above`, and `dimensions`. Sending updated `width`/`height` prevents `Session::profile_from_recipe` from rescaling edited coordinates back to the prior bounding box or rejecting unevenly edited arc contours.
    - Preserves `(original_below, original_above)` if `sketch.depth` was unchanged within `1e-6`, otherwise sets `below = depth * 0.5, above = depth * 0.5`.
    - Executes `self.call("doc.set_params", json!({ "id": target.id, "params": ... }), cx)`:
      - Records **one** undo checkpoint (`Session::set_feature_params`).
      - Preserves `feature.id`, `feature.name`, `feature.placement`, attached fillets (`fillet`, `top_fillet`, `four_edge`), and downstream features in `document.features`, while `Session::refresh_occurrences()` updates dependent `doc.occurrence` instances.
      - Updates `Shell::sketch_constraints` cache for `target.id`, exits sketch mode (`self.sketch = None`), and restores `previous_camera`.
    - If `doc.set_params` is refused (for example, dragging a vertex into a self-intersecting polygon), `self.sketch` remains open with the refusal displayed (`Outcome::Refused`), zero undo step is recorded, and `sketch.cancel` / `Escape` aborts cleanly without mutating the document.

## 2. High-Frequency Sketch Tools, Construction Mode, Parallel Offset & Scene Edge Projection

- **`SketchTool` Extensions (`shell/sketch.rs`, `session/builtin.rs`):**
  - Extend `SketchTool` enum and `canonical_sketch_tool`:
    - `Line` (`"line"`), `Rectangle` (`"rect"`), `Circle` (`"circle"`), `CenterRect` (`"center_rect"`, label `"CenterRect"`, handle `sketch:tool:center_rect`), `Slot` (`"slot"`, label `"Slot"`, handle `sketch:tool:slot`).
  - **`CenterRect` Geometry:**
    - Step 1 sets center `C = (cx, cy)`. Step 2 (pointer corner `P` or numeric `"W x H"` / `"S"` via `sketch.input`) computes half-extents `hx = |P.x - C.x|` (or `W * 0.5`), `hy = |P.y - C.y|` (or `H * 0.5`), refusing `< 0.05` half-extents (`< 0.1` total width/height or non-finite values).
    - Generates 4 CCW corners `[C - (hx, hy), C + (hx, -hy), C + (hx, hy), C + (-hx, hy)]` into `sketch.points` (or dashed construction segments when `construction_mode` is `true`) and updates live `W × H` preview loop and `sketch:dim`.
  - **`Slot` Stadium Geometry (2 Arcs + 2 Segments):**
    - Step 1 sets centerline start `A`; Step 2 sets centerline end `B` (`A.distance(B) >= 0.05`); Step 3 (pointer width point or numeric `"W"` / `"L x W"` after Step 1) sets half-width radius `r >= 0.05`.
    - With unit centerline `u = (B - A) / |B - A|` and left normal `n = (-u.y, u.x)`:
      - `points = [A - n*r, B - n*r, B + n*r, A + n*r]` (4 points)
      - `arcs = [(1, B + u*r), (3, A - u*r)]` (2 CCW semicircle arcs matching `cadio_model::Profile::slot` exact topology).
  - Unlike Wave 7 `Rect`/`Circle` (which preserve immediate 2-step close when `construction_mode == false`), `CenterRect` and `Slot` populate the active sketch contour and keep the sketch open (`tool = Line`) so users can attach constraints, run `sketch.offset`, or drag vertices prior to `sketch.close` / `Enter`.
- **Construction Geometry (`sketch.construction`):**
  - `sketch.construction` (`Group::Document`, `.off_tile()`, `SketchConstructionParams { enabled: Option<bool> }`) toggles `Sketch::construction_mode` (or sets it when `enabled` is provided) and publishes handle `sketch:construction` on `sketch:bar`.
  - When `construction_mode` is `true`, drawn segments/rectangles are appended to `Sketch::construction_lines: Vec<ConstructionSegment>` instead of solid `points`/`arcs`, and `sketch_add` never triggers solid `sketch_close`.
  - `sheet()` renders `construction_lines` as dashed strokes (`Tokens::warning` / muted dash pattern).
  - `resolve_sketch_snap` snaps to construction endpoints and midpoints (`SketchSnapKind::Endpoint` / `Midpoint`), and `sketch.constrain` allows referencing construction segments (`segment` or prefixed construction index). `sketch.close` strictly excludes `construction_lines` from `doc.create_profile` / `doc.set_params` (and refuses cleanly if no solid contour loop of `>= 3` segments or closed circle arcs exists).
- **Closed-Loop Parallel Offset (`sketch.offset { distance }`):**
  - `sketch.offset` (`Group::Document`, `.off_tile()`, `SketchOffsetParams { distance: f64 }`) refuses non-finite `distance`, `distance.abs() < 1e-6`, or sketches without a closed loop (`points.len() < 3 && arcs.len() < 2`).
  - Determines loop signed orientation (`area > 0.0` CCW) so positive `distance` shifts segments outward along right-hand outward normals and negative `distance` shifts inward:
    - Straight segments translate by `distance * outward_normal` and intersect adjacent offset lines (`miter_intersection`, clamping sharp miters gracefully or failing cleanly on degenerate parallel reversals).
    - Arcs offset radius by `distance` (`r_next = r + distance`, refusing `r_next < 0.05`) and recompute endpoint/through-point geometry while preserving circle centers (`Circle`) or tangent straight-arc joins (`Slot`).
  - Validates the resulting loop with `cadio_model::Profile::from_segments(...).check()`, refusing self-crossing or collapsed loops without mutating the active sketch, and pushes the pre-offset `(points, arcs)` onto `Sketch::undo_snapshots` so `sketch.undo_point` can revert it.
- **Scene Edge Projection (`sketch.project_edges`):**
  - `sketch.project_edges` (`Group::Document`, `.off_tile()`, `SketchProjectParams { entity: Option<String> }`, HUD handle `sketch:project_edges`) iterates visible `SceneEntity` entries in `Session::scene()` (skipping `sketch.edit_target` when re-editing self unless explicitly named, or refusing unknown/hidden explicit `entity`).
  - Samples each `SceneCurve` via `sampled_between()` and orthogonally projects 3D points via `sketch.plane.to_2d(world_pt)` into `Sketch::projected_edges: Vec<ProjectedEdgeRef>` (storing projected 2D polylines plus optional projected arc center `(Point2, f64)` when `SceneCurve::Arc` normal is parallel to `sketch.plane.normal`).
  - Deduplicates degenerate (`< 1e-4 mm`) or identical projected segments, renders them as dashed reference lines (`Tokens::dim`) excluded from solid extrusion, and registers their endpoints, midpoints, and circle centers as snap/constraint targets.

## 3. Lightweight 2D Geometric Constraints & Iterative Solver (`cadio-app`)

- **Constraint Model & Command (`sketch.constrain`):**
  - Stored purely in `cadio-app` (`Sketch::constraints: Vec<SketchConstraint>` and optional session-local `Shell::sketch_constraints` cache; zero changes to `cadio-model` / `cadio-kernel` / `cadio-exchange`).
  - Supported variants (`ConstraintKind`):
    - `Horizontal { segment: usize }` — enforces `p[from].y == p[to].y` (`"H"`).
    - `Vertical { segment: usize }` — enforces `p[from].x == p[to].x` (`"V"`).
    - `Equal { a: usize, b: usize }` — enforces equal lengths on two straight segments or equal radii on two arc segments (`"="`).
    - `Concentric { a: usize, b: ArcTarget }` — enforces shared circle center `(cx, cy)` between two sketch arcs or a sketch arc and a projected circle center (`"◉"`).
    - `Distance { a: usize, b: usize, value: f64 }` (vertex pair or segment `from -> to`) — enforces Euclidean distance `|p[b] - p[a]| == value` (`"{value:.1}"`).
  - `sketch.constrain` (`Group::Document`, `.off_tile()`, `SketchConstrainParams` with `kind`, `segment`, `other_segment`, `points`, `projected_index`, `value`) validates indices, geometry compatibility (e.g., refuses `Concentric` on straight segments, refuses `Distance` `<= 0.0` or non-finite, refuses `Equal` mixing arc and straight segment, refuses `a == b`), appends/replaces matching constraint, runs the iterative solver immediately, and returns `SketchConstrainInfo { count, status, dof, residual }`.
  - Sketch HUD (`sketch:bar`) adds compact constraint pills (`sketch:constrain:h`, `sketch:constrain:v`, `sketch:constrain:eq`, `sketch:constrain:concentric`, `sketch:constrain:dist`) acting on the selected segment(s)/arc(s) (`sketch.select_segment`) plus a live status badge `sketch:constraint_status`.
- **Iterative Projection Solver (`solve_constraints`):**
  - Runs up to `64` Gauss-Seidel position-projection iterations per vertex drag or constraint edit, stopping early once max constraint violation `< 1e-6 mm`:
    - `Horizontal(i, j)`: pulls `y_i` and `y_j` to common `y` (giving lower weight to pinned/dragged vertex `pinned` when consistent, or symmetric average).
    - `Vertical(i, j)`: pulls `x_i` and `x_j` to common `x`.
    - `Distance(i, j, d)`: projects `p_j - p_i` onto length `d` along unit chord vector `(p_j - p_i) / |p_j - p_i|` (fallback `(1, 0)`).
    - `Equal(seg_a, seg_b)`: computes target length `L = 0.5 * (len_a + len_b)` (or radius `0.5 * (r_a + r_b)`) and adjusts endpoints along segment directions; coupled `Distance` projections in the same loop pull both segments to any driven `Distance` value.
    - `Concentric(arc_a, target)`: solves circumcenters of `(from, through, to)` and translates arc endpoints + through-point to match target center `(cx, cy)`.
  - Clamps non-finite states and records `solver_residual` after the final pass: if `solver_residual > 1e-3 mm`, flags `OverConstrained` cleanly without diverging.
- **DOF Status Badge & On-Canvas Constraint Glyphs:**
  - Constructs the numerical constraint Jacobian `J` (`rows × 2V`, finite analytical partials for each active constraint + anchored/origin-snapped vertices) and computes `rank(J)` via Gaussian elimination with partial pivoting (`pivot > 1e-6`).
  - Remaining DOF = `(2 * V).saturating_sub(rank)`:
    - If `solver_residual > 1e-3`: `"Over-constrained"` (`Tokens::axis_x`).
    - Else if `V > 0 && dof == 0`: `"Fully constrained"` (`Tokens::ok`).
    - Else: `"Under-constrained ({dof} DOF)"` (`Tokens::warning` / `Tokens::dim`).
  - `sketch_canvas_overlays` projects each constraint anchor (segment midpoint or shared arc center) to screen coordinates and emits clickable badge handles `sketch:constraint:{idx}` displaying `"H"`, `"V"`, `"="`, `"◉"`, or `"{value:.1}"`.

## 4. Browser, History & Assembly UX Upgrades (`cadio-viewer`, `session/`, `shell/`)

- **Browser Context Menu `Isolate` & `Zoom to Feature` (`browser.rs`, `session/`):**
  - `ViewState` (`session/mod.rs`) adds `isolated: Option<String>` (default `None`), hashed inside `Session::scene_key()` and `Shell::gpu_scene_key()`.
  - `Session::build_scene()` sets entity visibility as:
    - When `isolated == Some(target)`: `visible = !feature.suppressed && (feature.id == *target)` (leaves `Document`, `feature.hidden`, `undo`, `redo`, `revision`, and `dirty` completely untouched).
    - When `isolated == None`: `visible = !feature.suppressed && !feature.hidden` (exact original visibility restored automatically).
  - Register `ui.isolate` (`Group::View`, `.off_tile()`, `FeatureIdParams { id: String }`) and `ui.unisolate` (`Group::View`, `.off_tile()`, `NoParams`). `ui.isolate` refuses unknown or non-geometry features (`geometry == false`). `doc.new` / `doc.open` reset `isolated` to `None`.
  - Register `view.zoom_feature` (`Group::Orient`, `.off_tile()`, `OptionalFeatureIdParams { id: Option<String> }` with `.on_selection("id")`): looks up `Session::entity_bounds(&id)` (reusing `SceneEntity::bounds` in `cadio-viewer/src/frame.rs`), refuses unknown, suppressed, hidden, or empty features, and frames `camera.fit(bounds, viewport)` without mutating document state.
  - `tree:menu` in `shell/browser.rs` retains all 5 Wave 3 handles (`tree:menu:visibility`, `tree:menu:suppress`, `tree:menu:rollback`, `tree:menu:rename`, `tree:menu:delete`) and adds `tree:menu:isolate` (`"Isolate"` -> `ui.isolate` or `"Exit Isolate"` -> `ui.unisolate` when `id` is currently isolated), `tree:menu:zoom` (`"Zoom to Feature"` -> `view.zoom_feature`), and `tree:menu:edit` (`"Edit Sketch…"` -> `sketch.edit` when `feature.recipe.command == "doc.create_profile"`).
- **Double-Click Feature Row in Browser & History (`browser.rs`, `timeline.rs`, `properties.rs`):**
  - Both Browser feature rows (`tree:feature:{id}`) and History chips (`history:{id}`) detect double-click via `event.click_count() >= 2` OR a `Shell::last_row_click` `(id, Instant)` window (`<= 400 ms`) so both native window events and GPUI headless double-click tests work reliably.
  - On double-click for `feature.id`:
    - If `recipe.command == "doc.create_profile"`: dispatches `sketch.edit { "id": feature.id }`.
    - Otherwise (parametric features like `doc.create_body`, `doc.create_cylinder`, `doc.create_slot`, `doc.revolve`, `doc.fillet`, `doc.shell`, `doc.occurrence`, etc.): selects `feature.id` (`select.entity`), loads `self.focused_param` with the feature's first editable `ParamRow`, and focuses `self.param_focus` (`window.focus(&self.param_focus, cx)`) so numeric typing or parameter editing starts immediately.
- **3D Red Interference Highlight Visualization (`session/`, `shell/canvas.rs`):**
  - `Session::interfering_entities(&self) -> Vec<String>` computes interfering body IDs (cached against `scene_key` so stationary frames pay zero kernel overhead) from:
    1. Every unsuppressed `doc.fit` feature in `computed_features()` (resolving `fit.a` and `fit.b` to visible geometry features or active `doc.occurrence` instances referencing them), placing each `Body` with `cadio_model::OccurrencePlacement::apply` and calling `cadio_kernel::interference::interference(&placed_a, &placed_b, Tolerance::default())`. Any pair returning `Some(hit)` with `hit.overlap > 0.0` marks both `a` and `b` entities as interfering.
    2. Explicit clash inspection via `observe.clash` (`Group::Observe`, `.off_tile()`, `ClashParams { a?: String, b?: String, highlight?: bool }`) which evaluates specified or all visible body pairs and enables/refreshes active clash highlighting when `highlight != Some(false)`.
    3. Any active `design.findings` entry with `finding.subject == "interference" && finding.outcome != "ok"` (when `!findings_dismissed`), resolved via `resolve_diagnostic_entities(&finding.entity)`.
  - In `Shell::viewport_highlights` (GPU) and `cpu_diagnostic_overlays` (CPU fallback), interfering entities are highlighted in **3D red** (`Tokens::axis_x`, `rgb(0xd9534f)`, GPU alpha `0.45`, CPU wash `0.38` + solid `Tokens::axis_x` outline) ahead of neutral/selection washes, clearing deterministically once bodies separate, `doc.fit` / clash inspection clears, or `ui.escape` dismisses active findings.
- **Display-Only `Explode Factor` (`0%..100%`, `view.explode { factor }`):**
  - `ViewState::explode: f32` (`0.0..=100.0`, default `0.0`) is stored on `ViewState` and reported on `UiInfo::explode` (`observe.ui`).
  - `view.explode` (`Group::Display`, `ExplodeParams { factor: Option<f32>, open: Option<bool> }`):
    - When `factor` is provided, rejects non-finite values or values outside `0.0..=100.0` (`CommandError::InvalidParams`), updates `ViewState::explode`, and returns `ExplodeResult { factor, open }` without mutating `feature.placement`, `Document`, `Program`, `undo`, `redo`, `revision`, or `dirty`.
    - When `factor` is omitted, toggles the `explode:bar` HUD open state.
  - When `explode > 0.0`, `Session::build_scene()` computes each visible geometry entity's local bounds center via `SceneEntity::bounds`, derives the assembly centroid `C` and characteristic radius `R`, and offsets each body radially away from `C` proportional to `t = explode / 100.0`:
    - `delta = dir * (t * (0.5 * dist_from_C + 0.35 * R))` (using a deterministic golden-angle unit vector fallback if `>= 2` bodies share centroid `C`, and zero offset when `<= 1` visible body exists).
  - `explode:bar` in `shell/viewport_hud.rs` exposes `explode:minus`, `explode:slider`, `explode:value` (`"{factor:.0}%"`), `explode:plus`, `explode:reset`, and `explode:close`, triggered from `viewport:nav` (`nav:explode`) / Ribbon without growing chrome heights.

## 5. Error & Unsupported Boundaries

- Editing non-`doc.create_profile` features with `sketch.edit` refuses with explicit command name; fixture features refuse as non-editable.
- Invalid `sketch.offset` (unclosed loop, zero/non-finite distance, collapsing radius `< 0.05`, self-intersection) refuses via `cadio_model::Profile::check()` without losing existing sketch geometry.
- Conflicting 2D constraints (`Horizontal` + `Vertical` + `Distance > 0` on one segment) never produce `NaN`; the solver halts cleanly and `sketch:constraint_status` surfaces `"Over-constrained"`.
- `view.zoom_feature` on hidden/suppressed/non-geometry features and `ui.isolate` on non-geometry/missing features refuse clearly without camera jumps or document edits.
- `view.explode` outside `0.0..=100.0` or non-finite refuses cleanly without mutating `ViewState::explode`.

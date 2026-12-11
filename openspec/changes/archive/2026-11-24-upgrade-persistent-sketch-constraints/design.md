# Design

## Architectural & Layering Boundaries

- **Crate & Module Ownership (`docs/architecture.md`, `just ui-layering`):**
  - `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, and `cadio-design` remain completely untouched in Wave 13.
  - `crates/cadio-app/src/session/sketch_constraints.rs` (`session::sketch_constraints`) uses only `std` + `cadio_model` + `serde` + `schemars`, with **zero** `gpui`, `winit`, `wgpu`, or `raw_window` imports (`just ui-layering`).
  - `crates/cadio-app/src/shell/sketch_constraints.rs` is retained during transition as a thin re-export (`pub use crate::session::sketch_constraints::*;`) so existing shell imports remain clean and zero solver/geometry logic is duplicated.
- **Closed-Schema & Scoped-Command Invariance (`agent-surface`):**
  - `doc.set_constraints` declares `.recorded()`, `.on_selection("id")`, `.off_tile()`, `Group::Modify`, closed `params_schema` and `result_schema` (`#[serde(deny_unknown_fields)]`), and **zero** file-path fields, keeping `agent::policy::scoped_commands` (`the_scoped_commands_are_the_reviewed_ones`) unchanged.
  - Because `cadio_model::Point2` does not implement `schemars::JsonSchema` (and `cadio-model` is untouched), `ArcTarget::ProjectedCircle::center` uses a local `#[schemars(with = "Point2Schema")]` wrapper (`Point2Schema { x: f64, y: f64 }` with `#[serde(deny_unknown_fields)]`) so `SketchConstraint`, `SetConstraintsParams`, `Feature`, and `FeatureInfo` derive `JsonSchema` cleanly.
- **Design Tokens & Fixed Chrome (`just ui-tokens`, `just ui-type`):**
  - `crates/cadio-app/src/theme.rs` remains untouched. Zero raw colour or font-size literals outside `theme.rs`.
  - Fixed shell chrome heights remain invariant (`32 + 24 + 56 = 112 px` top token heights / `122 px` viewport top offset; `38 + 28 = 66 px` bottom chrome across `history` and `status_bar`).

## 1. Pure-Rust 9-Constraint 2D Solver (`session::sketch_constraints`)

### Data Model & Tagged JSON Schema

- **Local Schema Proxy for `Point2`:**
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
  #[serde(deny_unknown_fields)]
  struct Point2Schema {
      pub x: f64,
      pub y: f64,
  }
  ```
- **Target Arc (`ArcTarget`):**
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
  #[serde(rename_all = "snake_case")]
  pub enum ArcTarget {
      SketchArc(usize),
      ProjectedCircle {
          index: usize,
          #[schemars(with = "Point2Schema")]
          center: Point2,
      },
  }
  ```
- **9 Constraint Kinds (`ConstraintKind` & `SketchConstraint`):**
  - `ConstraintKind` uses `#[serde(tag = "kind", rename_all = "snake_case")]` and `SketchConstraint { pub kind: ConstraintKind }` uses `#[serde(transparent)]`:
    - `Horizontal { segment: usize }` -> `{"kind":"horizontal","segment":0}` (glyph `"H"`)
    - `Vertical { segment: usize }` -> `{"kind":"vertical","segment":1}` (glyph `"V"`)
    - `Equal { a: usize, b: usize }` -> `{"kind":"equal","a":0,"b":2}` (glyph `"="`)
    - `Concentric { a: usize, b: ArcTarget }` -> `{"kind":"concentric","a":1,"b":{"sketch_arc":3}}` or `{"kind":"concentric","a":1,"b":{"projected_circle":{"index":0,"center":{"x":5.0,"y":-3.0}}}}` (glyph `"◉"`)
    - `Distance { a: usize, b: usize, value: f64 }` -> `{"kind":"distance","a":0,"b":1,"value":40.0}` (glyph `"{value:.1}"`)
    - `Parallel { a: usize, b: usize }` -> `{"kind":"parallel","a":0,"b":2}` (glyph `"∥"`)
    - `Perpendicular { a: usize, b: usize }` -> `{"kind":"perpendicular","a":0,"b":1}` (glyph `"⊥"`)
    - `Fixed { vertex: usize, x: f64, y: f64 }` -> `{"kind":"fixed","vertex":0,"x":0.0,"y":0.0}` (glyph `"Fix"`)
    - `Tangent { line: usize, arc: usize }` -> `{"kind":"tangent","line":0,"arc":1}` (glyph `"T"`)
  - Keeping `SketchConstraint { pub kind: ConstraintKind }` with `#[serde(transparent)]` preserves every existing Rust call site (`SketchConstraint::new(kind)`, `c.kind`) while producing flat, diffable, numeric-scrubbable JSON objects in `.cadio` records.

### Validation Rules (`validate_constraint` & `validate_persisted_constraint`)

- **Shared Structural Checks (`validate_constraint_with_projected`):**
  - Existing `validate_constraint(kind, points, arcs, projected_circles)` delegates to `validate_constraint_with_projected(kind, points, arcs, Some(projected_circles))`.
  - Persisted validation `validate_persisted_constraint(kind, points, arcs)` calls `validate_constraint_with_projected(kind, points, arcs, None)`: when `projected_circles` is `None` (during `doc.set_constraints` / `program::replay`, where transient sketch projection references are not mounted), `ArcTarget::ProjectedCircle { center, .. }` checks `point_is_finite(center)` rather than failing an absent UI projection buffer; when `Some(proj)` is passed (active sketch HUD), `index < proj.len()` is also enforced.
- **Per-Variant Checks:**
  - `Horizontal` / `Vertical` / `Equal` / `Concentric` / `Distance`: preserve exact Wave 10 bounds, distinctness, arc-vs-straight compatibility, and finite positive distance (`> 0.0`) checks.
  - `Parallel { a, b }` and `Perpendicular { a, b }`: require `a < count`, `b < count`, `a != b`, `!is_arc_segment(a, arcs)`, `!is_arc_segment(b, arcs)`, and finite segment endpoints.
  - `Fixed { vertex, x, y }`: requires `vertex < points.len()`, `x.is_finite()`, `y.is_finite()`, and `point_is_finite(points[vertex])`.
  - `Tangent { line, arc }`: requires `line < count`, `arc < count`, `line != arc`, `!is_arc_segment(line, arcs)`, `is_arc_segment(arc, arcs)`, finite non-degenerate `line` endpoints (`l0.distance(l1) > 1e-12`), and non-collinear `arc` (`arc_circle(arc, points, arcs).is_some()`).

### Projection, Residuals, Anchors, and Jacobian-Rank DOF

- **Explicit `Fixed` Pinning vs. Wave 10 `anchored_vertices` Invariant:**
  - `solve_constraints(points, arcs, constraints, anchored_vertices, pinned)` assigns `weights[v] = 0.0` for every vertex in `anchored_vertices` AND every vertex constrained by `ConstraintKind::Fixed` (overriding `PINNED_VERTEX_WEIGHT` when dragged).
  - Wave 10 unit tests passing `anchored_vertices = &[0]` continue to reach `FullyConstrained (0 DOF)` for `H+V+H+V+Distance(w)+Distance(h)`, while passing `anchored_vertices = &[]` without `Fixed` leaves the 2 rigid-body translational DOF (`dof = 2`, `ConstraintStatus::UnderConstrained(2)`).
  - Adding `Fixed { vertex, x, y }` pins `points[vertex]` to `(clean_zero(x), clean_zero(y))` and contributes 2 independent Jacobian rows (`rx[2*v] = 1.0`, `ry[2*v+1] = 1.0`), reducing an unpinned rectangle from `UnderConstrained(2)` to `FullyConstrained (0 DOF)`.
  - In `shell/sketch.rs`, `Sketch::re_solve` stops implicitly auto-anchoring vertices near `(0, 0)` and passes `&[]` as `anchored_vertices` so interactive sketch DOF reporting reflects real `Fixed` constraints honestly while preserving all assertions in `tests/shell_ux_wave10.rs`.
- **Projection & Residuals for the 4 New Constraints:**
  - `Parallel { a, b }`: computes unit chord directions `ua`, `ub`, aligns sign (`ub_signed = if dot(ua, ub) >= 0.0 { ub } else { -ub }`), forms weighted target unit direction `u_target = normalized(wb * ua + wa * ub_signed)`, rotates each movable segment about its weighted endpoint centroid preserving segment length, and refreshes arcs via `snapshot_arc_frames` / `refresh_other_arcs`. Residual: `|cross(ua, ub)|` (`|sin θ|`). Jacobian row: exact directional gradient `g_a = ((-ub.y, ub.x) - cross(ua, ub) * ua) / la`, `g_b = ((ua.y, -ua.x) + cross(ua, ub) * ub) / lb`.
  - `Perpendicular { a, b }`: chooses ±90° rotation `ub_perp` of `ub` with `dot(ua, ub_perp) >= 0.0`, forms weighted target direction `u_target_a`, chooses closest perpendicular `u_target_b` for `b`, updates movable segment endpoints preserving lengths and weighted centroids, and refreshes arcs. Residual: `|dot(ua, ub)|` (`|cos θ|`). Jacobian row: exact directional gradient `g_a = (ub - ua * dot(ua, ub)) / la`, `g_b = (ua - ub * dot(ua, ub)) / lb`.
  - `Fixed { vertex, x, y }`: projects `points[vertex] = Point2::new(clean_zero(x), clean_zero(y))` (when finite) and refreshes adjacent arcs. Residual: `points[vertex].distance(Point2::new(x, y))` (so conflicting `Fixed` constraints or conflicts against fixed distances report `OverConstrained`). Jacobian rows: `rx[2*vertex] = 1.0`, `ry[2*vertex+1] = 1.0` (deduplicated against `anchored_vertices`).
  - `Tangent { line, arc }`: evaluates scalar signed clearance `f(pts) = point_to_line_distance(centre(arc), l0, l1) - radius(arc)` across the unique vertices `verts` of `line` and `arc`. Projects via weighted Kaczmarz/Newton step `points[v] -= weights[v] * (f / sum_u(weights[u] * |∇_u f|^2)) * ∇_v f` using central differences (`central_diff_arc_rows`), guarding finite non-collinear `arc_circle` and `l0.distance(l1) > 1e-12` (halving step on collinear fallback). Residual: `|point_to_line_distance(centre, l0, l1) - radius|`. Jacobian row: `central_diff_arc_rows` on `f` across `verts`.
- **Canvas Badge Anchors (`SketchConstraint::anchor_point`):**
  - `Parallel { a, .. }`: midpoint of segment `a`.
  - `Perpendicular { a, b }`: shared endpoint vertex if `a` and `b` are adjacent, otherwise midpoint of segment `a`.
  - `Fixed { vertex, .. }`: `points.get(vertex)`.
  - `Tangent { line, arc }`: shared endpoint vertex if `line` and `arc` are adjacent, otherwise closest point on infinite line `line` to `centre(arc)` (falling back to midpoint of `line`).

## 2. First-Class Document Program Persistence (`doc.set_constraints`)

### `Feature` & `Session` API (`crates/cadio-app/src/session/mod.rs`)

- **On `Feature`:**
  ```rust
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub sketch_constraints: Vec<SketchConstraint>,
  ```
  All existing `Feature` initializers default `sketch_constraints: Vec::new()`. `Session::set_feature_params` and `Session::apply_evaluated` preserve `sketch_constraints` across parameter edits and background rebuilds (`EvaluatedDocument` already carries `Vec<Feature>`).
- **On `Session`:**
  - `pub fn sketch_constraints(&self, id: &str) -> &[SketchConstraint]` — returns stored constraints for `id`, or `&[]` if absent.
  - `pub fn coalesce_last_undo_step(&mut self) -> bool` — when `self.undo.len() >= 2`, pops the most recent intermediate snapshot from `self.undo` so two consecutive recorded commands (e.g. `doc.create_profile` + `doc.set_constraints`, or `doc.set_params` + `doc.set_constraints`) collapse into a single `doc.undo` / `doc.redo` step while keeping `self.revision` strictly monotonic (`self.program` retains both records).
  - `pub fn set_constraints(&mut self, id: &str, constraints: Vec<SketchConstraint>) -> Result<Feature, String>`:
    1. Locate feature `id` (`no feature \`{id}\`` if missing) and verify `recipe.command == cadio_model::commands::CREATE_PROFILE` (refuse non-profile / fixture features cleanly).
    2. Extract `(points, arcs)` from `recipe.params` using a shared helper with `Self::profile_from_recipe`.
    3. If `constraints.is_empty()`:
       - If `feature.sketch_constraints.is_empty()`, return `Ok(feature.clone())` cleanly with no extra checkpoint.
       - Otherwise `self.checkpoint()`, clear `feature.sketch_constraints.clear()`, bump `self.revision += 1`, `self.dirty = true`, invalidate `scene_cache`/`clash_cache`/`clash_eval`, and return `Ok(feature.clone())`.
    4. If `!constraints.is_empty()`:
       - Validate every constraint with `sketch_constraints::validate_persisted_constraint(c.kind, &points, &arcs)`.
       - Solve `let report = sketch_constraints::solve_constraints(&mut solved_points, &mut solved_arcs, &constraints, &[], None)`.
       - Refuse `ConstraintStatus::OverConstrained` (`"sketch constraints on \`{id}\` are over-constrained..."`) without mutating `self.document` or `self.undo`.
       - Build updated `next_recipe` (`points`, `arcs`, and recomputed `width`/`height` span when present, preserving `below`, `above`, `plane`, `at`, `holes`, `dimensions`) and rebuild `body = Self::with_four_edge(Self::with_top_fillet(Self::build(&next_recipe), fillet, top), &next_recipe, four)?` BEFORE `self.checkpoint()` so any invalid/self-crossing geometry refuses atomically with zero mutation.
       - Commit: `self.checkpoint()`, store `feature.recipe = Some(next_recipe)`, `feature.body = Some(Arc::new(body))`, `feature.sketch_constraints = constraints`, call `self.refresh_occurrences()`, invalidate caches, bump `self.revision += 1`, `self.dirty = true`, and return `Ok(feature.clone())`.

### Command Registration & Ecosystem Integration (`crates/cadio-app/src/session/builtin.rs`)

- **Command `doc.set_constraints`:**
  - `.recorded()`, `.on_selection("id")`, `.off_tile()`, `Group::Modify`.
  - ```rust
    #[derive(Debug, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct SetConstraintsParams {
        /// Target `doc.create_profile` feature ID.
        pub id: String,
        /// Complete replacement list of 2D sketch constraints (`[]` clears stored constraints).
        pub constraints: Vec<super::sketch_constraints::SketchConstraint>,
    }
    ```
  - Calls `ctx.session.set_constraints(&params.id, params.constraints)` and returns `FeatureInfo::of(&feature)`.
  - `FeatureInfo` adds:
    ```rust
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<super::sketch_constraints::SketchConstraint>,
    ```
    omitting `"constraints"` cleanly when empty and exposing stored constraints in `observe.document` and `doc.set_constraints` results when non-empty.
- **Canonical Text, Replay, `doc.compare`, and `doc.patch`:**
  - Recorded `doc.set_constraints` entries serialize through `cadio_model::Document::to_text()` as `+ h2 doc.set_constraints {"constraints":[...],"id":"f1"} -> {"target":["f1"]}` (`cadio-model` untouched).
  - Replays identically across `doc.save` → `doc.open` / `doc.load_text` / `program::replay` / `ui.rebuild_async` (through shared `program::replay_record`).
  - `compare_features` (`doc.compare`) compares `old.sketch_constraints != new.sketch_constraints`, emitting a `CompareChange { parameter: "constraints", ... }` row whenever constraints are added, altered, or cleared alongside any resulting parameter and `volume_changes` deltas.
  - `doc.patch` (`review_patch_inner` + `build_pending_patch_review` + `doc.apply_patch`) replays `doc.set_constraints`, solving updated constraints into the candidate 3D solid so `ΔV`, face/edge deltas, 3D modified overlays, and `Accept` reflect constraint-driven 3D geometry changes.

## 3. Shell Sketch Persistence, `sketch:bar` Controls, & Source Scrub Linkage

### Eliminating Ephemeral `Shell::sketch_constraints` & 1-Step Undo

- Remove `Shell::sketch_constraints` from `crates/cadio-app/src/shell/mod.rs` (and its `.clear()` calls on `doc.new` / `doc.open`).
- **`sketch.edit` (`enter_sketch_edit` in `crates/cadio-app/src/shell/sketch.rs`):**
  - Reads `self.session.sketch_constraints(id)` directly, filters/validates with `validate_persisted_constraint`, runs `sketch.re_solve(None)`, and opens the host sketch without mutating document state.
- **`sketch.close` (`crates/cadio-app/src/shell/sketch.rs`):**
  - Before calling `doc.create_profile` or `doc.set_params`, checks that `!sketch.constraints.is_empty()` is not `ConstraintStatus::OverConstrained` (refusing cleanly and keeping the sketch open if over-constrained).
  - For new sketches: runs `doc.create_profile`, and when `!sketch.constraints.is_empty()`, calls `doc.set_constraints { id: created_id, constraints }` followed by `self.session.coalesce_last_undo_step()`.
  - For `edit_target` re-edits: checks `had_constraints = !self.session.sketch_constraints(&target.id).is_empty()`, runs `doc.set_params`, and when `!sketch.constraints.is_empty() || had_constraints`, calls `doc.set_constraints { id: target.id, constraints }` (which persists new/edited constraints or clears them with `[]`) followed by `self.session.coalesce_last_undo_step()`.
  - `doc.undo` undoes the entire sketch commit or edit in **one step** (removing both the geometry change and persisted constraints), and `doc.redo` restores both geometry and persisted constraints.

### Extended `sketch.constrain`, `sketch:bar`, and On-Canvas Glyphs

- **`SketchConstraintKind` & `SketchConstrainParams` (`crates/cadio-app/src/session/builtin.rs`):**
  - Extend `SketchConstraintKind` with `Parallel`, `Perpendicular`, `Fixed`, `Tangent`.
  - Add optional fields `vertex: Option<usize>`, `x: Option<f64>`, `y: Option<f64>`, `line: Option<usize>`, `arc: Option<usize>` to `SketchConstrainParams` (`#[serde(deny_unknown_fields)]`), keeping full compatibility with Wave 10's `segment` / `other_segment` / `points` / `projected_index` / `value` parameters:
    - `parallel` / `perpendicular`: accepts `segment` & `other_segment` (or two selected segments in `sketch.selected_segments`), distinct segments, refuses `value`/`points`/`projected_index`/`vertex`/`x`/`y`/`line`/`arc`.
    - `fixed`: accepts `vertex` (or selected segment start vertex / vertex `0`) and optional pair `(x, y)` (defaulting to current vertex coordinates when both omitted; refusing when only one of `x` or `y` is given or non-finite), refuses segment/distance fields.
    - `tangent`: accepts `line` & `arc` OR `segment` & `other_segment` (or selected straight + arc pair in `sketch.selected_segments` in either order), refuses `points`/`value`/`vertex`/`x`/`y`/`projected_index`.
- **`sketch:bar` & Canvas Glyphs (`crates/cadio-app/src/shell/sketch.rs`):**
  - Preserve `sketch:bar` width (`316 px`) and zero overlap with `viewport:compass` and `viewport:nav` at `1280×720` (`818×532` viewport) and `3840×2160` (`2×`), and keep top (`112 px` token sum) and bottom (`66 px`) chrome invariant.
  - Place `sketch:construction`, `sketch:project_edges`, `sketch:offset` on a tools/reference row and expose all 9 constraint buttons on a dedicated constraint row (or split cleanly within `316 px` width):
    - Wave 10 handles preserved: `sketch:constrain:h` (`"H"`), `sketch:constrain:v` (`"V"`), `sketch:constrain:eq` (`"="`), `sketch:constrain:concentric` (`"◉"`), `sketch:constrain:dist` (`"Dist"`).
    - New Wave 13 handles: `sketch:constrain:parallel` (`"∥"`), `sketch:constrain:perpendicular` (`"⊥"`), `sketch:constrain:fixed` (`"Fix"`), `sketch:constrain:tangent` (`"T"`).
  - `sketch_canvas_overlays` renders crisp `"∥"`, `"⊥"`, `"Fix"`, `"T"` badges in `sketch:constraint:{idx}` alongside `"H"`, `"V"`, `"="`, `"◉"`, `"{value:.1}"`, and clicking a badge selects its target segment(s)/vertex or arms `Distance` inline edit.
  - `offset_sketch_loop` updates any `Fixed { vertex, x, y }` anchor coordinates to the offset loop's updated vertex coordinates before re-solving.

### Bidirectional `text_pane` Linking & Constraint Literal Scrub (`crates/cadio-app/src/shell/panes.rs`)

- Store `command: Option<String>` on `SourceLineMeta` in `parse_source_lines`.
- **Viewport → Source (`linked_text_lines`):**
  - For each resolved selected entity `eid`, collect lines where `meta.created.contains(eid)` or `meta.record_id == Some(eid)` FIRST (preserving scroll target priority on the owning creation record), AND append any `doc.set_constraints` lines where `meta.target.contains(eid)` so selecting `f1` highlights both its `doc.create_profile` line and its `doc.set_constraints` line(s) in `text_pane`.
- **Source → Viewport (`source_line_entities` / `ui.source_hover`):**
  - Hovering a `doc.set_constraints` `source:line:{n}` resolves `meta.target` (`["f1"]`) and highlights the owning 3D body non-mutatingly without touching selection, revision, or undo depth.
- **Constraint Literal Scrubbing (`scan_json_numbers` + `ui.source_scrub`):**
  - When `command == "doc.set_constraints"`, `parse_source_lines` filters `SourceLiteralToken`s so ONLY geometric scalar literals (`Distance` `"value"` and `Fixed` `"x"` / `"y"` directly inside a constraint entry, excluding topology indices `"a"`, `"b"`, `"segment"`, `"vertex"`, `"line"`, `"arc"`, `"sketch_arc"`, `"index"` and `ProjectedCircle::center`) become `source:literal:{line}:{nth}` pills (re-indexed sequentially `0..`).
  - Dragging or invoking `ui.source_scrub { line, nth, value, commit: false }` updates `text_buffer` and runs `TaskPreviewCache::refresh_source_preview` (`program::replay`), driving the 3D preview solid live as `Distance` or `Fixed` numbers change without mutating `Session` revision or undo history; `OverConstrained` or negative values surface `source:preview_status` + `Tokens::axis_x` highlights; `commit: true` commits in one undoable step; `Escape` / `ui.source_scrub_cancel` reverts cleanly.

## 4. Error & Unsupported Boundaries

- Applying `doc.set_constraints` to an unknown feature ID, a non-profile feature (`doc.create_body`, `doc.create_cylinder`, fixture), or with out-of-range/incompatible/non-finite constraint fields refuses atomically without mutating `Session`.
- Submitting `OverConstrained` constraints or constraints whose solved loop fails `Profile::check()` / kernel extrusion refuses via `doc.set_constraints` and `sketch.close` without mutating document state or recording partial undo entries.
- `sketch.constrain` with incompatible arguments (e.g. `parallel`/`perpendicular` on identical or arc segments, `tangent` on two lines or two arcs, `fixed` with only one coordinate or out-of-range vertex) refuses cleanly while preserving open sketch points, arcs, and existing constraints.
- Non-numeric or `OverConstrained` literal scrubs in `doc.set_constraints` lines enter `TaskPreviewState::Refused` cleanly without corrupting `Session` or leaving partial edits.

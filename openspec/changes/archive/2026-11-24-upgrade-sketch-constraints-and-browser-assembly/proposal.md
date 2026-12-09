# Proposal

## Why

Waves 1–9 built Cadio's desktop command surface, GPU studio shading and hatched section capping, true 3D wgpu manipulation gizmos, ViewCube, Browser/Properties/History/Status chrome, precision camera navigation, exact B-Rep measurement, marquee selection, and planar-face sketch creation. Attempting everyday parametric part editing and multi-part assembly inspection reveals four remaining workflow gaps across `cadio-app` and `cadio-viewer`:

1. **One-Shot Sketch Creation Without Re-Edit:** `doc.create_profile` bodies record their sketch `points`, `arcs`, `plane`, `at`, `below`, and `above` in their feature recipe, yet users cannot double-click a profile feature in Browser/History or invoke `sketch.edit { id }` to re-enter its host sketch plane, drag vertices, revise depth/dimensions, and commit in-place via `doc.set_params` while keeping the feature's identity and downstream features intact.
2. **Missing High-Frequency Sketch Primitives, Reference Geometry & Offset:** `SketchTool` (`shell/sketch.rs`) offers only `Line`, corner-to-corner `Rect`, and `Circle`, lacking centered rectangles (`center_rect`), stadium slots (`slot`), construction-line toggling (`sketch.construction`), closed-loop parallel offsetting (`sketch.offset`), and projecting visible scene body edges onto the active sketch plane (`sketch.project_edges`).
3. **Unconstrained 2D Sketch Geometry:** Active sketches provide transient snaps during clicks but retain no persistent 2D geometric constraints (`Horizontal`, `Vertical`, `Equal`, `Concentric`, `Distance(f64)`), iterative constraint enforcement during vertex drags/edits, on-canvas constraint glyphs, or under-/fully-constrained solver feedback in the Sketch HUD.
4. **Incomplete Browser, History & Assembly Inspection UX:** The Browser context menu (`tree:menu`) lacks non-mutating `Isolate` (`ui.isolate` / `ui.unisolate`) and `Zoom to Feature` (`view.zoom_feature`); double-clicking Browser or History feature rows does not enter edit mode; `doc.fit` and clash inspection lack unmistakable 3D red interference highlight visualization; and assemblies lack a display-only radial `Explode Factor` (`0%..100%`, `view.explode`) for inspecting nested or tight parts without altering `Placement` or undo history.

## What Changes

Scope is strictly confined to `crates/cadio-app/` and `crates/cadio-viewer/` (`openspec/changes/upgrade-sketch-constraints-and-browser-assembly/`). Core modeling, kernel, exchange, and design crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design`), `theme.rs`, `just ui-layering` boundaries, and fixed shell chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) remain untouched:

- **Sketch Re-Edit (`sketch.edit`, Browser/History Double-Click, In-Place `doc.set_params` Commit):**
  - Register `sketch.edit { id }` (`Group::Document`) and support double-clicking any `doc.create_profile` row in Browser (`tree:feature:{id}`) or History (`history:{id}`) to re-enter its host sketch plane (`plane` + `at` offset, `Normal-To` + `Orthographic` framing, saved pre-sketch camera) with existing vertices, arcs, and depth (`below + above`) preloaded.
  - Support dragging sketch vertices on-canvas (and via `sketch.move_vertex`) or revising dimensions/depth, then committing in-place via `doc.set_params` (recomputing `width`/`height` span so `profile_from_recipe` does not rescale edited vertices) in one undo step while preserving `feature.id`, `feature.placement`, fillets, and downstream features (refreshing dependent occurrences).
- **High-Frequency Sketch Tools, Construction Mode, Parallel Offset & Scene Edge Projection:**
  - Extend `SketchTool` with `CenterRect` (`center_rect`) and `Slot` (`slot` stadium loop of 2 semicircle arcs + 2 straight segments), keeping existing `Rect` and `Circle` Wave 7 behavior intact.
  - Add construction-line mode (`sketch.construction`) rendered dashed and excluded from solid profile extrusion while acting as snap/constraint references; closed-loop parallel offset (`sketch.offset { distance }`) validated through `cadio_model::Profile::check()`; and visible scene edge projection (`sketch.project_edges`) creating dashed 2D snap/center references on the active sketch plane.
- **Lightweight 2D Geometric Constraints (`cadio-app` Sketch Layer):**
  - Add `Horizontal`, `Vertical`, `Equal`, `Concentric`, and `Distance(f64)` constraints assignable from `sketch:bar` HUD or `sketch.constrain` in `cadio-app` (zero edits to `cadio-model` / `cadio-kernel` / `cadio-exchange`).
  - Enforce constraints with an iterative Gauss-Seidel/position-projection solver during vertex drags and edits, draw on-canvas constraint glyphs (`H`, `V`, `=`, `◉`, distance values), and show live Jacobian-rank constraint status (`Under-constrained`, `Fully constrained`, `Over-constrained`) in `sketch:bar`.
- **Browser, History & Assembly UX Upgrades (`cadio-viewer` + `cadio-app`):**
  - Add `SceneEntity::bounds` in `cadio-viewer/src/frame.rs` to power single-feature framing (`view.zoom_feature { id }`) and radial assembly explode bounds.
  - Extend `tree:menu` with `Isolate` (`ui.isolate { id }` / `ui.unisolate`, stored on `ViewState::isolated` so prior `feature.hidden` visibility restores without document or undo mutation) and `Zoom to Feature` (`view.zoom_feature { id }`).
  - Handle double-click on Browser and History rows (`sketch.edit` for `doc.create_profile`; select + focus first editable parameter in Properties for other parametric features).
  - Add 3D red (`Tokens::axis_x`) interference highlight visualization on both GPU and CPU fallback paths driven by `doc.fit` / `observe.clash` (`cadio_model::OccurrencePlacement::apply` + `cadio_kernel::interference::interference`) and `design` `"interference"` findings.
  - Add display-only `Explode Factor` (`0%..100%`, `view.explode { factor }`, `explode:bar` HUD) stored on `ViewState::explode` that radially offsets visible assembly bodies/occurrences in `Session::build_scene()` without mutating `feature.placement`, `Document`, or undo history.

### Long-Term Boundary vs. Wave 10 Deliverable

Cadio's long-term modeling roadmap includes persistent constraint graphs stored inside `cadio-model` document programs, full Newton-Raphson non-linear variational solving across arbitrary splines/tangencies, associative feature history replay through dependent booleans/fillets, and authored multi-stage assembly exploded-view sequences with leader callouts. Wave 10 delivers a bounded, self-contained `cadio-app` / `cadio-viewer` UX upgrade: session-layer re-editing of `doc.create_profile` features committed via existing `doc.set_params`, five high-frequency 2D tools/operations in `shell/sketch.rs`, a lightweight 5-constraint iterative projection solver in `cadio-app` (not persisted in `.cadio` records), non-mutating `Isolate` / `Zoom to Feature` / radial `Explode Factor` (`0%..100%`) view states, and 3D red interference highlighting using existing `cadio-kernel` clash checks.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: Sketch re-edit (`sketch.edit`, Browser/History double-click, in-place `doc.set_params` commit), extended `SketchTool` (`center_rect`, `slot`), `sketch.construction`, `sketch.offset`, `sketch.project_edges`, lightweight 2D geometric constraints (`Horizontal`, `Vertical`, `Equal`, `Concentric`, `Distance`) with iterative projection solver + glyphs + HUD status badge, Browser `Isolate` (`ui.isolate`/`ui.unisolate`) and `Zoom to Feature` (`view.zoom_feature`), Browser/History parametric double-click edit focus, 3D red interference highlighting (`doc.fit` / `observe.clash` / `design` findings), and display-only `Explode Factor` (`view.explode { factor }`).

## Impact

- Confined to `crates/cadio-viewer/` (`src/frame.rs`), `crates/cadio-app/` (`src/session/`, `src/shell/`, `tests/shell_ux_wave10.rs`), `openspec/changes/upgrade-sketch-constraints-and-browser-assembly/`.
- Preserves `docs/architecture.md` dependency direction (`just ui-layering`), token/type-scale hygiene (`just ui-tokens`, `just ui-type`), document program replay compatibility (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design` untouched), fixed chrome heights (`112 px` top, `66 px` bottom), and all existing Wave 1–9 commands and handles.

# Tasks

Scope is strictly `crates/cadio-viewer/` (`src/frame.rs`), `crates/cadio-app/` (`src/session/`, `src/shell/`, `tests/shell_ux_wave10.rs`), `openspec/changes/upgrade-sketch-constraints-and-browser-assembly/`, leaving `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design`, `theme.rs`, and fixed chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) untouched.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-sketch-constraints-and-browser-assembly/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cad-desktop-shell/spec.md`).
- [x] 1.2 Author the change tasks (`README.md`, `map.md`, `spec.md`, `issues/01..04`) and validate with `just spec-check`.

## 2. Viewer Bounds & Session Contracts (`crates/cadio-viewer/`, `crates/cadio-app/src/session/`)

- [x] 2.1 Add `SceneEntity::bounds(&self) -> Option<Bounds>` in `crates/cadio-viewer/src/frame.rs` (keeping `cadio-viewer` free of UI/GPU imports) and reuse it in `Session::scene_bounds` and `Session::entity_bounds` (`session/mod.rs`).
- [x] 2.2 Add display-only `ViewState::{isolated, explode}` (`session/mod.rs`) hashed in `scene_key()`, radial assembly explode offset computation in `Session::build_scene()`, and `explode: f32` / `isolated: Option<String>` on `UiInfo` (`observe.ui`).
- [x] 2.3 Add cached pairwise/fit interference evaluation (`Session::interfering_entities` reusing `cadio_model::OccurrencePlacement::apply` + `cadio_kernel::interference::interference`) and register closed-schema `ui.isolate`, `ui.unisolate`, `view.zoom_feature`, `view.explode`, and `observe.clash` in `session/builtin.rs`.
- [x] 2.4 Register closed-schema Wave 10 sketch commands (`sketch.edit`, `sketch.move_vertex`, `sketch.construction`, `sketch.offset`, `sketch.project_edges`, `sketch.constrain`, extended `sketch.tool` for `center_rect`/`slot`, and constraint telemetry in `observe.sketch`) in `session/builtin.rs` with negative-control unit tests in `session/command/tests.rs`.

## 3. Sketch Re-Edit, Tools, Offset, Edge Projection & 2D Constraints (`crates/cadio-app/src/shell/`)

- [x] 3.1 Implement `sketch.edit` host-plane loading (`plane`, `at`, `points`, `arcs`, `depth`), interactive vertex pointer dragging (`canvas.rs` + `sketch.move_vertex`), and in-place `doc.set_params` commit (updating `width`/`height` span, preserving feature ID and downstream features in one undo step).
- [x] 3.2 Extend `SketchTool` (`shell/sketch.rs`) with `CenterRect` (`center_rect`) and stadium `Slot` (`slot` via 2 arcs + 2 segments), plus dashed construction-line mode (`sketch.construction`), closed-loop parallel offset (`sketch.offset { distance }` validated with `Profile::check()`), and dashed scene edge projection (`sketch.project_edges`).
- [x] 3.3 Implement `cadio-app` 2D constraints (`Horizontal`, `Vertical`, `Equal`, `Concentric`, `Distance(f64)`), iterative projection solver invoked during vertex drags/edits, Jacobian-rank DOF status badge (`sketch:constraint_status`), constraint HUD controls (`sketch:constrain:*`), and on-canvas glyphs (`sketch:constraint:{idx}`).

## 4. Browser, History, Interference Highlight & Explode UX (`crates/cadio-app/src/shell/`)

- [x] 4.1 Extend Browser `tree:menu` (`shell/browser.rs`) with `tree:menu:isolate` (`ui.isolate`/`ui.unisolate`), `tree:menu:zoom` (`view.zoom_feature`), and `tree:menu:edit` (`sketch.edit` for `doc.create_profile`) while keeping all 5 existing `tree:menu:*` controls intact.
- [x] 4.2 Add double-click handling on Browser (`tree:feature:{id}`) and History (`history:{id}`) rows (`shell/browser.rs`, `shell/timeline.rs`) to open `sketch.edit` for `doc.create_profile` or focus editable `param:*` controls in Properties (`shell/properties.rs`) for parametric features.
- [x] 4.3 Wire 3D red interference highlights (`Tokens::axis_x`) on both GPU `viewport_highlights` and CPU `cpu_diagnostic_overlays` (`shell/canvas.rs`) for `doc.fit`, `observe.clash`, and `design` `"interference"` findings, and mount `explode:bar` (`0%..100%`, `view.explode`) in `shell/viewport_hud.rs` / `shell/ribbon.rs`.

## 5. Integration Tests & Static Gates (`crates/cadio-app/tests/shell_ux_wave10.rs`)

- [x] 5.1 Add GPUI integration tests covering sketch re-edit via Browser/History double-click + `sketch.edit` + vertex drag + in-place `doc.set_params` single-step undo + downstream occurrence refresh + invalid-target refusal, `CenterRect` & `Slot` extrusions, `sketch.construction` exclusion, `sketch.offset` outward/inward + collapsing negative control, `sketch.project_edges` snapping, 2D constraint solving + glyphs + DOF status badge + conflict refusal, `ui.isolate`/`ui.unisolate` zero-mutation visibility restore, `view.zoom_feature`, 3D red interference highlight + clear on separation, and `view.explode` `0%..100%` zero-`Placement`/undo mutation.
- [x] 5.2 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy -p cadio-viewer -p cadio-app --all-targets --no-deps --offline --locked -- -D warnings`, and `cargo test -p cadio-viewer -p cadio-app --offline --locked -- --test-threads=1`.

## 6. Live Visual QA

- [x] 6.1 Build debug `cadio`, launch `CADIO_AGENT=1`, and capture live Wave 10 desktop screenshots across sketch re-edit, `center_rect` + `slot` + dashed construction/projected edges, 2D constraint glyphs + HUD status badge, `Isolate` + `Zoom to Feature`, 3D red interference highlight, and assembly `Explode Factor` (`0%` vs `100%`) in dark and light themes.
- [x] 6.2 Visually inspect every Wave 10 screenshot, resolve any layout or visual defects, and record sign-off in the change tasks and test suites.

# Tasks

## 1. cadio-model

- [x] 1.1 Add `DRAG_DOF` (`"doc.drag_dof"`), `IMPORT_SUBASSEMBLY` (`"doc.import_subassembly"`), `DragDofParams`, and `ImportSubassemblyParams` (with `#[serde(deny_unknown_fields)]`, `JsonSchema`, and `#[schemars(extend("format" = "path"))]` on `path`) in `crates/cadio-model/src/commands.rs`, keeping `ASSEMBLY` updated.
- [x] 1.2 Add pure-model sub-assembly provenance/reference types (`SubassemblyRef`) and sketch spline/associative-edge reference descriptors (`SketchSpline`, `ProjectedEdgeLink`) in `crates/cadio-model/src/` without adding any workspace dependencies.
- [x] 1.3 Add unit tests in `crates/cadio-model/tests/` verifying round-trip serialization, `deny_unknown_fields` rejection, and validation of the new model contracts.

## 2. New modules mate_solver & drawing_view

- [x] 2.1 Implement `crates/cadio-app/src/session/mate_solver.rs` (zero windowing imports per `just ui-layering`) bridging `cadio_model::mate` and `cadio_kernel::constraint::AssemblySystem3` to solve both acyclic mate trees and closed kinematic loops (four-bar, triangular, multi-parent) with `SO(3)` rotation conversions, residual/rank/DOF diagnostics, and `drag_dof` constrained articulation.
- [x] 2.2 Implement `crates/cadio-app/src/shell/drawing_view.rs` rendering `cadio_kernel::hlr::build_engineering_drawing` (orthographic `Front`/`Top`/`Right` + `Iso` views, optional hatched `SectionPlane` view, `Linear` and `Ø` `Diameter` dimensions, centerlines, and bordered `TitleBlock`) with zoom/pan controls and one-click PDF/SVG/DXF export buttons using strictly `Tokens`, type-scale helpers, and inline SVG `CadioIcon` (zero `IconName`).

## 3. cadio-app session/commands

- [x] 3.1 Wire `Session` mate resolution (`resolve_mates`, `add_mate`, `remove_mate`, `set_mate_value`, `preview_mate_value`, `drag_dof`) through `session::mate_solver` and register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.drag_dof` and read-only `observe.assembly_dof`.
- [x] 3.2 Register reviewed path-scoped `doc.import_subassembly` (`IMPORT_SUBASSEMBLY`, `"format": "path"` on `path`, `#[serde(deny_unknown_fields)]`) importing `.cadio` and `.step`/`.stp` sub-assemblies as reusable definition + placed `Occurrence`, enforcing `allow_paths` policy and updating `the_scoped_commands_are_the_reviewed_ones` in `crates/cadio-app/tests/agent_channel.rs` and `crates/cadio-app/src/session/command/tests.rs`.
- [x] 3.3 Upgrade `session::sketch_constraints` and register `sketch.solve` to solve mixed lines, arcs, and circles via `cadio_kernel::constraint::SketchSystem2`, reporting DOF, rank, residual, and `ConstraintStatus`.
- [x] 3.4 Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, and `sketch.project_edge` (associative 3D edge projection onto the active sketch plane).

## 4. cadio-app UI/tests

- [x] 4.1 Register `ui.drawing_view` and mount the `Drawing` tile (`toolbar:ui.drawing_view`) on the `View` ribbon tab in `crates/cadio-app/src/shell/ribbon.rs` with curated inline SVG `CadioIcon` (`crates/cadio-app/src/shell/icons.rs`, zero `IconName`), wiring center-pane toggle, zoom/pan, section toggle, and one-click PDF/SVG/DXF export in `crates/cadio-app/src/shell/mod.rs`.
- [x] 4.2 Wire interactive 2D spline rendering, sketch pattern duplication, associative edge reference display, and `SketchSystem2` solver status/DOF updates into `crates/cadio-app/src/shell/sketch.rs` and `crates/cadio-app/src/shell/canvas.rs`.
- [x] 4.3 Add integration tests in `crates/cadio-app/tests/` covering closed-loop four-bar/triangular mate solving, `doc.drag_dof`, `observe.assembly_dof`, `doc.import_subassembly` (`.cadio` + STEP, `allow_paths` refusal, `the_scoped_commands_are_the_reviewed_ones`), `ui.drawing_view` rendering/zoom/pan/export and `1280×720`–`3840×2160` layout invariants (`112 px` / `66 px` chrome), `sketch.solve` via `SketchSystem2`, `sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, and `sketch.project_edge`.

## 5. Verification

- [x] 5.1 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `! rg -n "IconName" crates/cadio-app/src/`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and `CADIO_DATA_HOME=$(mktemp -d) cargo test --workspace --offline --locked -- --test-threads=1` and record all pass counts.

# Tasks

Scope is strictly
`crates/cadio-app/` (`src/session/`, `src/shell/`, `tests/`), OpenSpec, and
the change tasks, preserving chrome heights (`32+24+56 = 112 px` top,
`38+28 = 66 px` bottom) and leaving `cadio-model`, `cadio-kernel`, `cadio-exchange`,
`cadio-design`, and `cadio-viewer` untouched.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-sketch-workflow-and-tools/`.
- [x] 1.2 Author the change tasks and validate with `just spec-check`.

## 2. Planar Face Hosting, `at`-Offset Extrusion & Sketch Commands (`crates/cadio-app/src/session/`)

- [x] 2.1 Add `SketchFaceTarget` & `selected_planar_face_target` (`measure.rs` / `session/mod.rs`), apply `at` offset in `Session::build` (`CREATE_PROFILE`) and `Placement::default()` in `push_feature`, and add unit tests.
- [x] 2.2 Extend `sketch.begin` (`on_face`, `tool`, rich `SketchInfo`), add closed-schema `sketch.tool`, `sketch.plane`, `sketch.undo_point`, and `sketch.input` (`commit` optional), and cover with `session/command/tests.rs`.

## 3. Modular Sketch Engine, Tools, Camera Auto-Align, On-Canvas Dimensions & Keyboard Entry (`crates/cadio-app/src/shell/`)

- [x] 3.1 Extract `crates/cadio-app/src/shell/sketch.rs` with `Line`/`Rect`/`Circle` CCW builders, numeric parser/applicator, step undo, auto Normal-To + Orthographic entry & exit camera restore.
- [x] 3.2 Upgrade compact 3-row `sketch:bar`, paint closed `Rect`/`Circle` preview loops in `sheet()`, mount `sketch:dim` + `sketch:typed` canvas overlays, wire keyboard & action handling in `shell/mod.rs`, and add `viewport:menu:sketch` (`"Sketch on face"`) in `shell/viewport_hud.rs`.

## 4. Integration Tests (`crates/cadio-app/tests/shell_ux_wave7.rs`)

- [x] 4.1 Add GPUI integration tests covering on-face sketching + flush `at`-extrusion + camera restore, `Rect`/`Circle` numeric creation, `sketch.plane`, `sketch.undo_point`/`Backspace`/`Escape` hierarchy, `sketch:dim`, `sketch:typed`, and `sketch:bar` non-overlap with ViewCube.

## 5. Verification & Local Commit

- [x] 5.1 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `just clippy`, full `cadio-app` suite, and rebuild debug `cadio`.

## 6. Live Visual QA

- [x] 6.2 Relaunch `CADIO_AGENT=1 ./target/debug/cadio`, capture all 6 Wave 7 live screenshots (`wave7_01_on_face_rect_preview_dark.png`..`wave7_06_sketch_hud_light.png`), visually inspect every PNG, and record sign-off.

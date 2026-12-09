# Tasks

Scope is strictly `crates/cadio-viewer/src/{pick.rs, select.rs, lib.rs}`, `crates/cadio-app/src/{session/, shell/}`, `crates/cadio-app/tests/shell_ux_wave8.rs`, OpenSpec, leaving core crates, `gpu.rs`, `theme.rs`, and `crates/cadio-kernel/src/assemble.rs` untouched, and keeping fixed chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) unchanged.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-direct-manipulation-preview-and-marquee/`.
- [x] 1.2 Author the change tasks and validate with `just spec-check`.

## 2. `cadio-viewer` Marquee Geometry & Session Commands

- [x] 2.1 Implement `MarqueeMode`, `Pick::in_rect`, and `Selection::apply_box` with unit tests in `cadio-viewer/src/{pick.rs, select.rs, lib.rs}`.
- [x] 2.2 Add `Session::pick_rect` / `Session::box_select` (`session/mod.rs`), register closed-schema `select.box`, `select.box_mode`, `ui.gizmo_mode`, `ui.gizmo_drag`, `ui.task_preview`, and `ui.task_slot` (`session/builtin.rs`), and add unit tests in `session/command/tests.rs`.

## 3. Live Pre-Commit Task Preview & Selection Slot UX (`crates/cadio-app/src/shell/`)

- [x] 3.1 Implement `shell/task_preview.rs` scratch evaluation, tone/refusal highlighting, tool wireframes, picking separation (`session.pick_at` when previewing), auto pick-filter save/restore, `task:edges` / `task:slot_clear:<key>`, and floating `task:banner`.

## 4. 3D Direct Manipulation Gizmos & Marquee Interaction (`crates/cadio-app/src/shell/`)

- [x] 4.1 Implement `shell/gizmo.rs` (`Dimension` & `Move` triad, screen-constant `44 px` arrows, `18 × 18 px` tip hitboxes, ray-axis drag projection, single-step undo, `gizmo:badge`, `ui.gizmo_mode`/`ui.gizmo_drag`).
- [x] 4.2 Wire viewport marquee drag (`Shift`/`Alt`/box mode, solid Window / dashed Crossing overlays, `viewport:marquee` pill), `nav:box_select` + `nav:gizmo` HUD buttons (`viewport_hud.rs`), `Selection` ribbon tile (`ribbon.rs`), and `Escape` hierarchy (`shell/mod.rs`).

## 5. Integration Tests, Static Gates & Local Commit (`crates/cadio-app/tests/shell_ux_wave8.rs`)

- [x] 5.1 Add GPUI integration tests covering 3D Dimension/Move gizmo drags + single undo, live task preview + early refusal + auto pick-filter restore + slot controls, and `Window` vs `Crossing` box selection + 4-edge fillet seeding.
- [x] 5.2 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `just clippy`, `cadio-viewer` & `cadio-app` test suites, and commit locally.

## 6. Live Visual QA

- [x] 6.1 Build debug `cadio`, launch `CADIO_AGENT=1`, and capture all 6 Wave 8 live desktop screenshots (`wave8_01_gizmo_dimension_dark.png`..`wave8_06_light_theme_shell_preview_and_nav.png`).
- [x] 6.2 Visually inspect every Wave 8 PNG, resolve any layout/visual issues, and record sign-off in `wave8_visual_qa.md`.

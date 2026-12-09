# Tasks

Scope is strictly
`crates/cadio-viewer/` and `crates/cadio-app/`, preserving chrome heights
(`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) and leaving `cadio-model`,
`cadio-kernel`, `cadio-exchange`, and `cadio-design` untouched.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-viewport-navigation-section-and-measure/`.
- [x] 1.2 Author the change tasks and validate with `just spec-check`.

## 2. Camera Precision (`crates/cadio-viewer/`)

- [x] 2.1 Add `Projection::{Perspective, Orthographic}` to `CameraState` (`camera.rs`, `lib.rs`) with synchronized `project`, `view_projection`, `ray`, `on_plane`, `fit`, and `view_from`, and update `frame.rs` outline/cull calls to use `view_from`.
- [x] 2.2 Add `CameraState::dolly_at` (Zoom-to-Cursor) and `CameraState::look_normal_to`, plus unit/integration tests in `crates/cadio-viewer/tests/camera.rs`.

## 3. Exact B-Rep Measure, Section State & Session Commands (`crates/cadio-app/src/session/`)

- [x] 3.1 Implement `crates/cadio-app/src/session/measure.rs` (`selected_planar_face` and `measure_selection` over placed exact B-Rep `CurveDef`/`SurfaceDef`) with unit tests covering placed bodies.
- [x] 3.2 Add `SectionAxis` / `SectionPlane` to `ViewState` (`session/mod.rs`), `measure_open` to `UiSnapshot`, cursor-aware `view.zoom`, `view.projection`, `view.normal_to`, `view.section`, `observe.measure`, `ui.toggle_measure`, and `ui.viewport_menu` in `session/builtin.rs` plus command tests in `session/command/tests.rs`.

## 4. GPU Live Section Plane (`crates/cadio-app/src/gpu.rs` & `tests/gpu_viewport_wave6.rs`)

- [x] 4.1 Extend `Uniforms` (`clip_plane: [f32; 4]`, `2192` bytes), invalidate `PickCache` on clip-plane changes, discard clipped fragments in all shaders, add double-sided `surface_section` (`fs_surface_section` with distinct `!front_facing` interior shading) and `picking_section`, and add GPU tests in `crates/cadio-app/tests/gpu_viewport_wave6.rs`.

## 5. Shell HUD, Ribbon, 3D Measure Overlay & Viewport Context Menu (`crates/cadio-app/src/shell/`)

- [x] 5.1 Wire Zoom-to-Cursor in `Shell::wheel`, sync section plane into `gpu.renderer`, upgrade `View`/`Inspect` Ribbon sections (`shell/ribbon.rs`), add `viewport_hud.rs` (`viewport:nav` upgrades, `section:bar` with drag/stepOffset, `measure:bar`, and right-click `viewport:menu` overlay), draw 3D measure leaders inside `sheet()`, and cover with `crates/cadio-app/tests/shell_ux_wave6.rs`.

## 6. Verification & Live Visual QA

- [x] 6.1 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `just clippy`, full `cadio-viewer` & `cadio-app` suites, and rebuild debug `cadio`.
- [x] 6.2 Relaunch `CADIO_AGENT=1 ./target/debug/cadio`, capture all 6 Wave 6 live screenshots (`wave6_01_section_dark.png`..`wave6_06_section_light.png`), visually inspect every PNG, and record sign-off.

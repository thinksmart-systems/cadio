# Tasks

Scope is strictly `crates/cadio-app/` (`src/gpu.rs`, `src/session/`, `src/shell/`, `tests/gpu_wave9.rs`, `tests/shell_ux_wave9.rs`), `openspec/changes/upgrade-studio-shading-and-3d-gizmos/`, leaving core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`), `theme.rs`, and fixed chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) untouched.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-studio-shading-and-3d-gizmos/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cad-desktop-shell/spec.md`).
- [x] 1.2 Author the change tasks (`README.md`, `map.md`, `spec.md`, `issues/01..04`) and validate with `just spec-check`.

## 2. GPU Studio Shading, Hatched Section Cap & 3D Gizmos (`crates/cadio-app/src/gpu.rs`)

- [x] 2.1 Implement `MaterialPreset::{Clay, Aluminum, Slate, Acrylic}`, extended 16-byte-aligned `Uniforms` (`camera_pos`, `material_albedo`, `material_params`), 3-point key/fill/Fresnel-rim + `+Y` bounce studio lighting (`fs_surface`, `fs_surface_section`), and `Renderer::set_ground_shadow` contact shadow quad while preserving `.bgr` swizzle and `wall_coverage` luminance invariants.
- [x] 2.2 Switch main depth attachment (`DEPTH`) to `Depth24PlusStencil8` (preserving `pick_depth` on `Depth32Float`) and add two-sided `section_stencil` + world-space 45° `section_cap` anti-aliased hatched capping.
- [x] 2.3 Add `GizmoMeshKind::{Arrow, Hub, Ring}`, `GizmoPrimitive`, `Renderer::set_gizmos`, outward-wound 3D tessellation, and two-pass depth/X-ray + sweep pipelines (`gizmo_xray`, `gizmo_solid`, `gizmo_sweep`).
- [x] 2.4 Add `crates/cadio-app/tests/gpu_wave9.rs` (4 material luminance/contrast profiles, hatched section cap on closed solid + negative control on hollow/through-hole tube, Red X `.bgr` color dominance, 3D arrow perspective foreshortening, X-ray occlusion behind wall) and verify `gpu_shading`, `wall_coverage`, and full `cadio-app` tests pass.

## 3. Session State & Closed-Schema Commands (`crates/cadio-app/src/session/`)

- [x] 3.1 Add `MaterialPreset` (`clay`, `aluminum`, `slate`, `acrylic`) and `ViewState::material` / `set_material` in `session/mod.rs`, and expose `material` on `UiInfo` (`observe.ui`).
- [x] 3.2 Register `view.material` (`Group::Display`, 4 presets; `.off_tile()` until task `4.1` mounts it in `VIEW_SECTIONS`), extend `GizmoModeName` for `ui.gizmo_mode` with `Rotate` (`"rotate"`), and register closed-schema `ui.gizmo_set` (`Group::System`, `.off_tile()`) in `session/builtin.rs`.
- [x] 3.3 Add unit/schema tests in `session/command/tests.rs` covering all 4 `view.material` presets (`changed` flag, zero document/undo mutation), `ui.gizmo_mode` `"rotate"`, and `ui.gizmo_set` parameter validation.

## 4. Shell Integration: Display Ribbon, 3D Gizmos, Rotate Mode & Inline Input (`crates/cadio-app/src/shell/`)

- [x] 4.1 Expose `view.material` preset tiles (`toolbar:view.material:*`) under `View > Display` (`shell/ribbon.rs`) and synchronize material preset, camera eye, ground shadow, and 3D `GizmoPrimitive` list (`Dimension`, `Move`, `Rotate` + active `sweep`) from `Shell` to `Renderer` (`shell/canvas.rs`, `shell/mod.rs`).
- [x] 4.2 Extend `GizmoMode` in `shell/gizmo.rs` to cycle all 4 modes (`Dimension -> Move -> Rotate -> Off`) via `g` / `nav:gizmo` / `ui.gizmo_mode`, add `Rotate` mode orthogonal RGB rings (`gizmo:rotate:tilt`, `gizmo:rotate:roll`, `gizmo:rotate:spin`) with ray-plane angular drag, `Shift` 15° snap, live degree readout, and single-step undo grouping.
- [x] 4.3 Add click-to-edit (`<= 3 px` drag travel or `gizmo:badge` click) inline numeric input (`gizmo:inline_input`) near the handle tip with keyboard isolation (`Enter` commits via `ui.gizmo_set` in one undo step, `Escape` cancels), and retain 2D `paint_gizmos` strictly as non-GPU fallback (`shell/gizmo.rs`, `shell/canvas.rs`).

## 5. Integration Tests & Static Gates (`crates/cadio-app/tests/shell_ux_wave9.rs`)

- [x] 5.1 Add GPUI integration tests covering `View > Display` material switching without history mutation, 4-mode `g` cycling, `Rotate` angular manipulation + 15° snap + single undo, `gizmo:inline_input` click-to-edit + `Enter`/`Escape` + `ui.gizmo_set` round-trips, and GPU/CPU fallback parity.
- [x] 5.2 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy -p cadio-viewer -p cadio-app --all-targets --no-deps --offline --locked -- -D warnings`, and `cargo test -p cadio-app --offline --locked -- --test-threads=1`.

## 6. Live Visual QA

- [x] 6.1 Build debug `cadio`, launch `CADIO_AGENT=1`, and capture live Wave 9 desktop screenshots across studio materials (`Clay`, `Aluminum`, `Slate`, `Acrylic`), ground shadow, solid hatched section cut through a holed solid, 3D Dimension/Move/Rotate gizmos, and inline numeric input in dark and light themes.
- [x] 6.2 Visually inspect every Wave 9 screenshot, resolve any layout or shader artifacts, and record sign-off in the change tasks and test suites.

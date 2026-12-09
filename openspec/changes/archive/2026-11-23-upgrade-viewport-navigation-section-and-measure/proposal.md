# Proposal

## Why

Waves 1–5 unlocked the command catalogue, GPU multi-highlighting and picking cache,
the interactive 3D ViewCube + Sketch HUD + Browser tree actions, the Silicon Valley
typographic `C Λ D I O` wordmark + workflow-ordered Ribbon, and polished Browser /
Properties / History / Status Bar chrome. Four core CAD **viewport navigation &
engineering inspection** capabilities still separate daily CAD ergonomics from
production expectations:

1. **Centre-only zoom, Perspective-only camera, and no Normal-To (`cadio-viewer`, `session/`, `shell/`).**
   - `view.zoom` zooms only toward the screen centre instead of pinning the 3D point
     under the cursor (`Zoom-to-Cursor`), causing engineers to repeatedly zoom-and-pan
     when inspecting small holes or fillets.
   - `CameraState` renders exclusively in `35°` perspective with no true parallel
     **Orthographic** projection mode for distortion-free inspection and alignment.
   - Selecting a planar face offers no **Normal-To** command to orient the camera
     head-on along that face's outward normal.
2. **No live 3D Section Plane (`session/`, `gpu.rs`, `shell/`).**
   - Inspecting internal bores, shells, or pockets currently relies on fixed `0.35`
     see-through transparency without an axis-aligned GPU clipping plane (`X`/`Y`/`Z`,
     offset slider, flip, and distinct cut-interior shading).
3. **No exact B-Rep Measure tool (`session/measure.rs`, `shell/`).**
   - Selecting 1 or 2 faces/edges shows only single-body summary mass properties; it
     does not compute exact B-Rep line lengths, circular diameters/arcs, planar areas,
     dihedral angles, parallel face/axis distances, or 3D dimension leaders directly in
     the viewport.
4. **No Right-Click Viewport Context Menu (`shell/`, `session/builtin.rs`).**
   - Right-clicking empty viewport space or geometry does nothing instead of surfacing
     context-aware quick actions (`Normal-To`, `Measure`, `Section`, `Fillet`, `Hide`,
     `Fit`, `Ortho`, `Grid`).

## What Changes

Scope is **`crates/cadio-viewer/` and `crates/cadio-app/` only**, preserving zero edits
to `cadio-model`, `cadio-kernel`, `cadio-exchange`, and `cadio-design`, zero
chrome height changes (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom), `wgpu::Limits::downlevel_defaults()`,
and all `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`,
and `just spec-check` gates:

- **Camera precision (`cadio-viewer`):** add `Projection::{Perspective, Orthographic}`
  with synchronized `project`, `view_projection`, `ray`, `on_plane`, `fit`, and
  `view_from` culling; add `CameraState::dolly_at` (Zoom-to-Cursor) and
  `CameraState::look_normal_to`.
- **Exact B-Rep Measure & Section/Navigation commands (`session/`):** add pure
  `session/measure.rs` (`selected_planar_face` + `measure_selection` over placed exact
  `CurveDef`/`SurfaceDef`), `SectionAxis`/`SectionPlane` on `ViewState`, optional
  cursor `(x, y)` on `view.zoom`, and 6 closed-schema commands (`view.projection`,
  `view.normal_to`, `view.section`, `observe.measure`, `ui.toggle_measure`,
  `ui.viewport_menu`).
- **GPU Live Section Plane (`gpu.rs`):** extend `Uniforms` with `clip_plane: [f32; 4]`,
  invalidate `PickCache` on clip-plane changes, discard clipped fragments in all GPU
  shaders, and add double-sided `surface_section` + `picking_section` pipelines with
  distinct interior cut shading (`!front_facing`).
- **Viewport HUD, Ribbon, 3D Measure Leader & Context Menu (`shell/`):** wire
  Zoom-to-Cursor in `Shell::wheel`, upgrade `viewport:nav`, add `section:bar` and
  `measure:bar` floating HUDs, draw 3D measure dimension leaders inside `sheet()`,
  update `View` / `Inspect` Ribbon slots, and add right-click `viewport:menu` overlay
  with deterministic `ui.escape` dismissal.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: cursor-pinned `view.zoom`, Orthographic/Perspective projection
  (`view.projection`, `viewport:nav`), `view.normal_to` planar face alignment,
  GPU live `view.section` plane with interior cut shading and `section:bar` HUD,
  exact B-Rep `observe.measure` + `measure:bar` + 3D dimension overlay, and
  right-click `viewport:menu` context overlay.

## Impact

- Modified files are confined to `crates/cadio-viewer/src/` (`lib.rs`, `camera.rs`,
  `frame.rs`), `crates/cadio-viewer/tests/camera.rs`, `crates/cadio-app/src/`
  (`gpu.rs`, `session/`, `shell/`, `agent/host.rs`), `crates/cadio-app/tests/`
  (`gpu_viewport_wave6.rs`, `shell_ux_wave6.rs`), OpenSpec.
- Preserves chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) and
  keeps `gpu_viewport` unchanged and passing.

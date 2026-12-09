# Proposal

## Why

Waves 1–8 established Cadio's typed command surface, GPU highlighting and identity picking, ViewCube, Sketch HUD, Ribbon/Browser/Properties/Status chrome, precision camera navigation, GPU section plane, B-Rep measurement, live task preview, marquee selection, and initial 2D-painted Dimension/Move gizmos. Inspecting the viewport alongside modern parametric CAD tools reveals four remaining visual and direct-manipulation gaps in `cadio-app`:

1. **Flat Viewport Shading & Floating Model Feel:** `fs_surface` uses a single-light Half-Lambert scalar with one flat grey albedo, lacking key/fill/Fresnel-rim depth cues, ground contact grounding, and switchable material looks (`Clay`, `Aluminum`, `Slate`, `Acrylic`) for reading curvature, highlights, and thin walls.
2. **Hollow Live Section Cuts:** `view.section` discards clipped fragments and draws back-faces in a darker tone, leaving sliced closed solids visually hollow instead of sealing the cut face with a solid engineering cross-section cap that respects through-holes and internal voids.
3. **2D Screen-Painted Gizmo Overlay:** `Dimension` arrows and `Move` triads are painted as flat 2D `PathBuilder` strokes/polygons in `canvas.rs`, lacking true 3D perspective foreshortening, studio lighting, and depth/X-ray occlusion awareness against scene solids.
4. **Missing 3D Rotate Gizmo & Inline Numeric Entry:** Direct manipulation supports `Dimension`, `Move`, and `Off` (`g`), but lacks an interactive 3D `Rotate` mode (`tilt`, `roll`, `spin`) with angular drag/snap/sweep feedback and lacks a viewport-inline numeric input box (`gizmo:inline_input`) triggered directly from a gizmo handle click or `gizmo:badge`.

## What Changes

Scope is strictly confined to `crates/cadio-app/` (`src/gpu.rs`, `src/session/{mod.rs, builtin.rs, command/tests.rs}`, `src/shell/{gizmo.rs, canvas.rs, ribbon.rs, viewport_hud.rs, mod.rs}`, `tests/gpu_wave9.rs`, `tests/shell_ux_wave9.rs`), `openspec/changes/upgrade-studio-shading-and-3d-gizmos/`. Core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`), `theme.rs`, `just ui-layering` boundaries, and fixed chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) remain unchanged:

- **3-Point Studio Shading, Ground Contact Shadow & Material Presets (`gpu.rs`, `session/`, `ribbon.rs`):**
  - Upgrade `fs_surface` / `fs_surface_section` to 3-point key/fill/Fresnel-rim studio lighting with `+Y` hemisphere bounce and optional subtle ground contact shadow quad on the XZ plane (`y = min.y.min(0.0) - 0.002`), preserving GPUI `.bgr` output order and existing `wall_coverage` luminance invariants.
  - Add `MaterialPreset::{Clay, Aluminum, Slate, Acrylic}`, `ViewState::material`, and display-only `view.material` command exposed under `View > Display` (`toolbar:view.material:*`) without creating document history or undo entries.
- **Solid Hatched Section Cap (`gpu.rs`):**
  - Upgrade the main color pass depth attachment to `Depth24PlusStencil8` (keeping `pick_depth` on `Depth32Float`) and add a two-sided stencil parity pass plus world-space 45° diagonal anti-aliased hatched cap pass (`section_cap`) that seals closed solids while leaving through-holes and internal voids open.
- **True 3D wgpu Gizmo Rendering (`gpu.rs`, `shell/gizmo.rs`, `shell/canvas.rs`):**
  - Add `GizmoMeshKind::{Arrow, Hub, Ring}`, `GizmoPrimitive`, and `Renderer::set_gizmos` using a dedicated 3D gizmo vertex/pipeline set with camera-distance sizing, studio lighting, and two-pass depth/X-ray cueing (opaque in front of solids, softly translucent behind solids) plus translucent rotate drag sector sweeps, retaining 2D `paint_gizmos` fallback only when GPU is unavailable.
- **3D Rotate Gizmo & Inline Numeric Input (`shell/gizmo.rs`, `session/builtin.rs`, `shell/mod.rs`):**
  - Extend `GizmoMode` and `ui.gizmo_mode` to `Dimension`, `Move`, `Rotate`, and `Off` (`g` / `nav:gizmo` cycles all 4). `Rotate` exposes three orthogonal RGB rings driving `tilt` (X), `roll` (Y), and `spin` (Z) with ray-plane angular drag, `Shift` `15°` snap, live degree readout + sweep sector, and single-step undo coalescing.
  - Clicking a gizmo handle without dragging (`<= 3 px`) or clicking `gizmo:badge` opens an inline 3D numeric input box (`gizmo:inline_input`) near the handle tip (`Enter` commits via `ui.gizmo_set { handle, value }` in one undo step, `Escape` cancels).

### Long-Term Boundary vs. Wave 9 Deliverable

Cadio's long-term visualization and direct-modeling target includes authored physically-based per-body materials, HDR environment lighting, multi-body assembly section hatching patterns per part, and generalized 6-DOF constraint triads. Wave 9 delivers a bounded, self-contained viewport upgrade: 4 procedural viewport-wide studio look presets (not saved in the Document Program), single-plane stencil-buffered hatched capping on closed solids, 3D wgpu gizmo rendering for Dimension/Move/Rotate modes, and exact inline numeric gizmo entry.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: 3-point studio shading with ground contact shadow and 4 `View > Display` material presets (`view.material`), stencil-buffered solid 45° hatched GPU section cap, true 3D wgpu gizmo rendering with perspective foreshortening and X-ray depth cueing, `GizmoMode::Rotate` (`tilt`/`roll`/`spin`), and inline 3D numeric input (`gizmo:inline_input` + `ui.gizmo_set`).

## Impact

- Confined to `crates/cadio-app/` (`gpu.rs`, `session/`, `shell/`, `tests/gpu_wave9.rs`, `tests/shell_ux_wave9.rs`), `openspec/changes/upgrade-studio-shading-and-3d-gizmos/`.
- Preserves `docs/architecture.md` dependency direction (`just ui-layering`), token/type-scale discipline (`just ui-tokens`, `just ui-type`), document program replay compatibility, and all existing Wave 1–8 commands and handles.

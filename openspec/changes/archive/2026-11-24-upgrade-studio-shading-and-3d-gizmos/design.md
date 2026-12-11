# Design

## Architectural & Layering Boundaries

- **Crate & Module Ownership (`docs/architecture.md`, `just ui-layering`):**
  - Core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) and `crates/cadio-app/src/session/` remain completely free of `wgpu`, `gpui`, `winit`, and `raw_window` imports.
  - All GPU pipelines, WGSL shaders, vertex buffers, and stencil passes live exclusively in `crates/cadio-app/src/gpu.rs`.
  - Session state (`MaterialPreset`, `ViewState::material`) and closed-schema commands (`view.material`, extended `ui.gizmo_mode`, `ui.gizmo_set`) live in `crates/cadio-app/src/session/`.
  - 3D gizmo projection/hitboxes, ray-plane angular rotation, inline input state, GPU state synchronization, and Ribbon/HUD wiring live in `crates/cadio-app/src/shell/`.
- **Design Tokens & Fixed Chrome (`just ui-tokens`, `just ui-type`):**
  - Zero color or font-size literals outside `crates/cadio-app/src/theme.rs`; UI colors (`Tokens::axis_x`, `axis_y`, `axis_z`, `ok`, `accent`, `card`, `card_border`, `ink`, etc.) convert to linear RGBA for `gpu::GizmoPrimitive` via `gpu::linear`.
  - Fixed shell chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) remain untouched; `view.material` tiles fit inside `ribbon:section:Display` using existing compact 2-row stacked tile slots.

## 1. 3-Point Studio Shading, Ground Shadow & Material Presets (`gpu.rs`, `session/`, `ribbon.rs`)

- **Uniforms & WGSL Alignment:**
  - `Uniforms` adds 16-byte-aligned vectors `camera_pos: [f32; 4]`, `material_albedo: [f32; 4]`, and `material_params: [f32; 4]` (roughness/shininess, specular weight, Fresnel rim weight, bounce/metallic balance), verified by `gpu_struct_sizes_match_wgsl_layout`.
  - `Renderer::set_camera_eye(&self, eye: [f32; 3])` sets `camera_pos` with `w = 1.0`. When unset (`w == 0.0`), the shader derives a deterministic view direction so existing headless callers of `Renderer::render(&mesh, matrix)` work unchanged.
- **3-Point Studio Lighting & `+Y` World-Up:**
  - `fs_surface` and `fs_surface_section` combine a warm upper front-right key light (`[1.03, 1.00, 0.96]`), a cool opposite lower-left fill light (`[0.88, 0.94, 1.04]`), a `+Y` hemisphere ground bounce (matching `shell/grid.rs` where `y = 0.0` is the horizontal ground plane), Blinn-Phong specular highlights, and view-dependent Fresnel rim lighting.
  - Every fragment output preserves `.bgr` swizzle for GPUI's BGRA atlas order.
  - On default `MaterialPreset::Clay`, diffuse floor and moderate specular/shininess (`~16–20` shininess, `~0.12–0.16` specular) ensure lit surface tones remain `>= 105` sRGB and curved cylinder wall ramps change smoothly (`<= 2.0` sRGB tone step per adjacent pixel), keeping existing `wall_coverage` and `gpu_shading` tests green.
- **Material Presets (`Clay`, `Aluminum`, `Slate`, `Acrylic`):**
  - `MaterialPreset` in `session/mod.rs` (`#[serde(rename_all = "snake_case")]`) and `gpu.rs` defines four visually distinct studio looks: `Clay` (warm matte neutral default), `Aluminum` (cool bright metallic with broader crisp specular), `Slate` (deep low-value architectural charcoal with defined Fresnel edge), and `Acrylic` (high-gloss crisp highlight + luminous rim).
  - `ViewState::material` defaults to `MaterialPreset::Clay`. `view.material` updates `ViewState` and returns `MaterialResult { material, changed }` without touching document revision, undo/redo stacks, or saved `.cadio` document programs, and `observe.ui` (`UiInfo`) reports `material: String` from `ViewState::material`.
  - `VIEW_SECTIONS` in `shell/ribbon.rs` adds two compact stacked preset slots in `ribbon:section:Display` (`toolbar:view.material:clay`, `aluminum`, `slate`, `acrylic`), highlighted via `Shell::is_current("view.material", value)`. (During parallel 9A before ribbon integration lands, `view.material` stays `.off_tile()` so `collect_overflow_items` does not emit a duplicate `ribbon:section:Display`.)
- **Ground Contact Shadow:**
  - `Mesh` records scene world bounds `(min: [f32; 3], max: [f32; 3])` during `upload()`.
  - `Renderer::set_ground_shadow(&self, enabled: bool)` defaults to `false` on `Renderer::new()` (leaving headless tests unaffected) and is enabled by `Shell::sync_gpu_render_state`.
  - When enabled with `mesh.count > 0 && faces && !ghost && !section_active`, a dedicated blended quad pass renders on `y = min.y.min(0.0) - 0.002` with `depth_write_enabled: false`, `depth_compare: Less`, and smooth radial/rounded-box falloff peaking near `alpha ~ 0.20`.

## 2. Solid Stencil-Buffered Hatched GPU Section Cap (`gpu.rs`)

- **Depth-Stencil Target Separation:**
  - Main render pass depth texture (`DEPTH`) switches from `Depth32Float` to `wgpu::TextureFormat::Depth24PlusStencil8` across all main-pass pipelines, clearing stencil to `0` on render pass load.
  - `pick_depth` remains `Depth32Float` so GPU identity picking (`R32Uint` + `PickCache`) is completely unchanged.
- **Two-Pass Stencil Parity & World-Space Hatched Cap:**
  - When `section_active() && mesh.count > 0 && !ghost && faces`:
    1. `surface_section` draws clipped faces (`dot(world_pos, n) + w > 0.0` discarded) and writes depth.
    2. `section_stencil` runs over `mesh.vertices` (`vs_surface` + clip-discard fragment, `color write_mask: EMPTY`, `depth_write_enabled: false`, `depth_compare: Always`, `cull_mode: None`, front `DecrementWrap`, back `IncrementWrap`). Closed exterior regions and interior through-holes/voids cancel evenly back to stencil `0`; cut solid interiors retain non-zero stencil counts.
    3. `section_cap` draws a world-space quad aligned to the clip plane `dot(p, n) + w = 0` sized from `Mesh` bounding sphere (`radius * 3.0`), passing `stencil: CompareFunction::NotEqual` against reference `0` with `depth_write_enabled: true`, `depth_compare: LessEqual`, and `cull_mode: None`.
    4. `fs_section_cap` computes 45° diagonal stripes in the clip plane's orthonormal `(u, v)` world basis with `fwidth` screen-space anti-aliasing over a cool slate cross-section tint, keeping hatch lines locked in world space during camera orbit and writing `.bgr`.
  - `SeeThrough` (`ghost`) and `Wireframe` modes, as well as the 2D CPU fallback, do not synthesize solid caps.

## 3. True 3D wgpu Gizmo Pipeline (`gpu.rs`, `shell/gizmo.rs`, `shell/canvas.rs`)

- **Public GPU Gizmo Primitives:**
  - `gpu::GizmoMeshKind` defines `Arrow { origin, axis, length, shaft_radius, head_length, head_radius, anchor_radius }`, `Hub { center, radius }`, and `Ring { center, axis, major_radius, tube_radius, sweep: Option<(f32, f32)> }`.
  - `gpu::GizmoPrimitive { kind, colour: [f32; 4], active, hovered }` accepts linear RGBA colors from `Tokens`; `Renderer::set_gizmos(&self, primitives: &[GizmoPrimitive])` stores the active list without invalidating scene `Mesh` or `PickCache`.
- **Outward-Wound 3D Tessellation & Two-Pass Depth/X-Ray Cueing:**
  - `gpu.rs` tessellates `GizmoVertex { position: [f32; 3], normal: [f32; 3], colour: [f32; 4] }` with outward winding (`dot(cross(v1 - v0, v2 - v0), outward_normal) > 0.0`) matching `cull_mode: Some(Face::Back)` and `front_face: FrontFace::Ccw`:
    - `Arrow`: anchor collar bevel/sphere + 20-segment cylinder shaft + 24-segment cone head with closed base cap.
    - `Hub`: `16 × 10` UV sphere.
    - `Ring`: `48 × 14` smooth 3D torus + optional fan sector wedge for `sweep: Some((start_rad, delta_rad))` in `basis(axis)` `(u, v)`.
  - `Shell::active_gizmo_handles()` computes camera-distance world sizes (`world_per_pixel` at handle center/origin) so gizmos remain legible at any zoom while preserving genuine 3D perspective foreshortening along depth.
  - Rendered inside the main 4× MSAA pass in three sub-steps:
    - **G1 (`gizmo_xray`):** `depth_compare: Greater`, `depth_write_enabled: false`, alpha-blended (`alpha * 0.28`) so gizmo segments occluded behind solids read softly through geometry.
    - **G2 (`gizmo_solid`):** `depth_compare: LessEqual`, `depth_write_enabled: true`, opaque studio-lit shading with active/hover brightness boost.
    - **G3 (`gizmo_sweep`):** translucent angle fan (`alpha = 0.24`, `cull_mode: None`, `depth_write_enabled: false`, `depth_compare: LessEqual`) for active rotate drags.
- **2D Fallback & Interactive Hitboxes:**
  - `canvas.rs` `sheet()` paints 2D vector gizmos (`paint_gizmos`) only when `gpu.is_none()`.
  - `Shell::gizmo_overlays` keeps transparent `gizmo:*` interactive hitboxes, `gizmo:badge`, and `gizmo:inline_input` synchronized in GPUI layout so pointer dragging, click-to-edit, hover feedback, and `observe.handles` work identically on GPU and CPU paths.

## 4. 3D Rotate Gizmo & Inline 3D Numeric Input (`shell/gizmo.rs`, `session/builtin.rs`, `shell/mod.rs`)

- **4-Mode Gizmo Cycle (`Dimension` → `Move` → `Rotate` → `Off`):**
  - `GizmoMode` (`shell/gizmo.rs`) and `GizmoModeName` (`session/builtin.rs`) add `Rotate` (`"rotate"`).
  - Pressing `g`, clicking `nav:gizmo`, or calling `ui.gizmo_mode` without `mode` cycles all four modes (`dimension -> move -> rotate -> off -> dimension`).
  - `Rotate` mode publishes three orthogonal ring handles centered on the selected feature/occurrence world bounds when `tilt`, `roll`, and `spin` `ParamRow`s exist:
    - `gizmo:rotate:tilt` (`Tokens::axis_x`, X axis, drives `tilt` in degrees)
    - `gizmo:rotate:roll` (`Tokens::axis_y`, Y axis, drives `roll` in degrees)
    - `gizmo:rotate:spin` (`Tokens::axis_z`, Z axis, drives `spin` in degrees)
  - Pointer drag intersects `camera.ray` with the ring's world plane `(center, axis)`, computes signed angular delta in `(u, v)` coordinates (with tangent screen-projection fallback at grazing angles), applies `15°` snapping when `Shift` is held (or `snap: true` in `ui.gizmo_drag`), updates `gizmo:badge` and GPU `sweep` sector live, and groups committed edits into one `begin_edit()` / `end_edit()` undo step.
- **Inline 3D Numeric Input (`gizmo:inline_input` + `ui.gizmo_set`):**
  - Closed-schema `ui.gizmo_set` (`Group::System`, `.off_tile()`) accepts `GizmoSetParams { handle: String, value: f64 }` (requiring non-empty `handle` and finite `value`) and returns `GizmoSetInfo { handle, applied, value }`.
  - Clicking a gizmo handle without dragging (`pointer_up` travel `<= 3.0 px` from `pointer_down`) or clicking `gizmo:badge` opens `gizmo:inline_input` near the handle tip, pre-populated with the handle's current numeric value.
  - While `gizmo:inline_input` is open, numeric keystrokes (`0–9`, `.`, `-`, `Backspace`), `Enter` (commits exact value via `ui.gizmo_set` in one single undo step and closes), and `Escape` (cancels cleanly without mutation) are captured before global single-key shortcuts (`g`, `v`, `w`, etc.).
  - Changing selection, switching gizmo mode, opening picker/sketch, or pressing outside in the viewport dismisses `gizmo:inline_input` without committing stale edits.

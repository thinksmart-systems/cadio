# Design

## Architectural & Layering Boundaries

- **Core crate boundary:** `cadio-viewer` owns projection math (`Projection::{Perspective, Orthographic}`,
  `dolly_at`, `look_normal_to`, `view_from`) with zero GPU or windowing imports.
- **Session vs Shell boundary:** `session/measure.rs`, `SectionPlane`, `ViewState`, and
  new commands (`view.projection`, `view.normal_to`, `view.section`, `observe.measure`,
  `ui.toggle_measure`, `ui.viewport_menu`) remain completely free of `gpui`/`winit`/`wgpu`
  (`just ui-layering`).
- **Token & Type Scale discipline:** every colour and font size in `shell/` derives
  strictly from `theme::Tokens` (`just ui-tokens`, `just ui-type`).
- **Downlevel-safe GPU path:** `Uniforms` adds `clip_plane: [f32; 4]` (total struct
  size `2192` bytes, verified by `gpu_struct_sizes_match_wgsl_layout`) with zero storage
  buffers, zero colour-literal tokens, and conditional double-sided pipelines only when
  `section_active()`.

## Camera Precision (`cadio-viewer`)

- **`Projection::{Perspective, Orthographic}`:**
  - Perspective retains exact existing `35°` vertical FOV formulas (`near = (d*0.01).max(1e-4)`,
    `far = (d*100).max(near*10)`).
  - Orthographic derives half-extent from the same virtual FOV scale:
    `half_h = distance * (FIELD_OF_VIEW_Y * 0.5).tan()`, `half_w = half_h * aspect`,
    `near = -distance * 50.0`, `far = distance * 100.0`, `z_ndc = (depth - near) / (far - near)`.
  - `CameraState::ray` returns parallel rays `(eye + right * x * half_w + up * y * half_h, forward)`
    in Orthographic; `on_plane` accepts finite `t` in Orthographic so sketch picking works
    even near the orthographic clip depth origin.
  - `CameraState::view_from(point)` returns `eye - point` in Perspective and constant
    `eye_direction()` in Orthographic so back-face culling and curved silhouettes in `frame.rs`
    agree identically with the shader.
- **`dolly_at(factor, screen, viewport)`:** preserves the world coordinate on the camera's
  target plane under normalized screen position `(nx, ny)` by shifting `target` along
  `right * nx * (half_w_old - half_w_new) + up * ny * (half_h_old - half_h_new)`.
- **`look_normal_to(target, normal)`:** maps unit `normal` into canonical spherical
  `(yaw, pitch)` angles clamped by `PITCH_LIMIT`, then frames `scene_bounds()` preserving
  that viewing direction.

## Exact B-Rep Measure (`session/measure.rs`)

- All measurements read placed exact geometry (`CurveDef`, `SurfaceDef`, `Face`, `Shell`)
  transformed into world space by `Feature.placement`, never tessellation triangle areas
  or screen approximations:
  - **1 Edge:** `Line` exact length + ΔX/ΔY/ΔZ; `Circle` exact radius, diameter, arc length,
    sweep angle + `(centre, point_on_arc)` leader anchors; `Ellipse` major/minor axes;
    `CylinderSeam` radius.
  - **1 Face:** `Plane` exact 2D signed loop area sum (`|outer - holes|`) + outward normal;
    `Cylinder` diameter + radius + axis; `Cone` half-angle + axis; `Sphere` diameter + radius.
  - **2 Picks:**
    - `Plane` + `Plane`: parallel perpendicular distance when `|n1 × n2| < 1e-6` (with
      perpendicular anchors), else exact dihedral angle + centroid spacing.
    - `Cylinder` + `Cylinder`: parallel axis separation (with perpendicular anchors) +
      radial info, else skew axis angle & minimum distance.
    - `Plane` + `Cylinder`: perpendicular axis-to-plane distance + `wall_clearance` when
      parallel (`|axis · n| < 1e-6`), else inclination angle.
    - `Line` + `Line`: exact angle + analytical 3D closest segment points `(anchor_a, anchor_b)`.
    - `Circle` + `Circle` & general pairs: exact center-to-center distance + ΔX/ΔY/ΔZ.

## GPU Live Section Plane & HUD (`gpu.rs`, `shell/`)

- `SectionPlane` defines axis (`X`, `Y`, `Z`), world offset along axis, and `flip`. When
  `enabled`, `clip_plane_equation()` returns `[nx, ny, nz, w]` where `dot(p, n) + w > 0`
  discards fragments on the clipped half; when disabled it returns `[0, 0, 0, 0]`.
- `Renderer` keeps `surface` / `picking` untouched when `clip_plane == [0; 4]` (zero
  regression to existing backface-culled tests) and switches to `cull_mode: None`
  `surface_section` / `picking_section` pipelines when sectioning is active, rendering
  `!front_facing` cut interior walls in distinct cool-steel shaded tone.
- `PickCache` tracks `clip_bits: [u32; 4]` alongside `mesh_generation` and `matrix_bits`.
- Shell chrome height budget stays fixed (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom);
  all Wave 6 controls sit cleanly inside existing Ribbon sections (`View` & `Inspect`) and
  floating viewport HUDs (`viewport:nav`, `section:bar`, `measure:bar`, `viewport:menu`).

# Design

## Layering & Constraint Compliance

- **Zero Core or Viewer Edits:** All geometry primitives reuse `cadio_model::{Plane, Point2, Point3, Profile, Segment}` and `cadio_kernel::extrude_on` as-is; camera helpers reuse Wave 6 `Projection::{Perspective, Orthographic}` and `look_normal_to(target, normal)` in `cadio-viewer` untouched.
- **Session vs Shell Boundary (`just ui-layering`):** `SketchFaceTarget`, `selected_planar_face_target`, `at`-offset `CREATE_PROFILE` rebuild, and all `sketch.*` command definitions live inside `crates/cadio-app/src/session/` with zero GPUI/winit/wgpu dependencies.
- **Token & Type Scale Discipline (`just ui-tokens`, `just ui-type`):** All HUD backgrounds, highlights, badges, and dimension pill typography use `theme::Tokens` fields (`t.card`, `t.card_border`, `t.accent_soft`, `t.accent_ink`, `t.ok`, `t.text_micro`, `t.text_caption`).

## Planar Face Hosting & `at`-Offset Extrusion

- `selected_planar_face_target(session)` inspects the active face pick and extracts placed world `(origin, normal)` via existing placed surface logic in `session/measure.rs`:
  - `|n.z| >= 0.999` -> `plane_name = "xy"`, `face_offset = origin.z`, `outward_sign = n.z.signum()`.
  - `|n.y| >= 0.999` -> `plane_name = "xz"`, `face_offset = origin.y`, `outward_sign = n.y.signum()`.
  - `|n.x| >= 0.999` -> `plane_name = "yz"`, `face_offset = origin.x`, `outward_sign = n.x.signum()`.
  - Tilted faces return an explicit contextual refusal (`"only faces aligned with the XY, XZ, or YZ planes can host a profile sketch yet"`).
- When `SketchFaceHost` is active, `sketch_close` computes `at = host.face_offset + host.outward_sign * (depth * 0.5)` with `below = depth * 0.5`, `above = depth * 0.5` so the resulting slab begins flush on `host.face_offset` and extends outward along `host.normal` by `depth`.
- `Session::build` applies `origin + normal * at` for `CREATE_PROFILE`, and `Session::push_feature` assigns `Placement::default()` whenever `at.abs() > 1e-9` so face-hosted extrusions align directly onto the parent body instead of shifting laterally via `next_placement`.

## Camera Auto-Align & Restore

- On entering `sketch.begin` / `sketch.rounded` (and on `sketch.plane` updates):
  - Save the previous `CameraState` once into `Sketch.previous_camera`.
  - Switch `cam.set_projection(Projection::Orthographic)` and call `cam.look_normal_to(target, normal)` preserving `cam.distance()` so existing zoomed tests (`tests/layout.rs`, `tests/shell_ux_wave3.rs`) keep their working scale.
- On clean exit (`sketch.close` after `doc.create_profile` succeeds, or `sketch.cancel`): restore `previous_camera` cleanly onto `ViewState` and synchronize the GPU camera state.

## Rectangle & Circle Generators & Keyboard Input

- **Rectangle (`SketchTool::Rectangle`):** two opposite plane corners `(a, b)` with `|a.x - b.x| >= 0.05` and `|a.y - b.y| >= 0.05` expand deterministically to 4 CCW vertices `[(min_x, min_y), (max_x, min_y), (max_x, max_y), (min_x, max_y)]`.
- **Circle (`SketchTool::Circle`):** center `c` + radius `r >= 0.05` expands deterministically to 2 antipodal vertices (`45°`, `225°`, keeping `Session::span_of` symmetric `(√2·r, √2·r)`) with 2 CCW semicircle arc through points at `135°` and `315°` so `Profile::from_segments` yields exact circular geometry (`count == 2`, avoiding false non-adjacent self-intersection) and `πr²` area / `πr²·depth` volume.
- **Direct Keyboard Input (`sketch.input` / `sketch:typed`):**
  - Accepts single scalars (`"12"`, `"4.5"`) or coordinate/dimension pairs (`"12, 8"`, `"12x8"`, `"12 8"`).
  - Non-committing calls (`commit: false`) update the live `sketch:typed` buffer for interactive feedback/testing; committing calls (`commit: true`, default, or pressing `Enter`) apply exact values directly to the active tool (`Line` point/length, `Rectangle` corner/W×H, `Circle` center/radius).
  - Two-stage `Backspace` (pops `typed`, then undoes point/arc) and two-stage `Escape` (clears `typed`, then cancels sketch).

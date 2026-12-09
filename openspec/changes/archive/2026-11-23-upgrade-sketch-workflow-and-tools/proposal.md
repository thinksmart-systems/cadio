# Proposal

## Why

Waves 1–6 unlocked the command surface, GPU highlighting & picking, interactive ViewCube & Sketch HUD (`Origin / H / V / Grid / CloseLoop`), typographic wordmark + Ribbon hierarchy, polished Browser/Properties/History/Status chrome, and Wave 6 viewport precision navigation (Orthographic projection, Zoom-to-Cursor, planar Normal-To, GPU live Section, exact B-Rep Measure, and Viewport Context Menu). However, Cadio's parametric **Sketching Workflow** still requires tedious click-by-click origin-plane coordinates and manual point deletion:

1. **No Sketch-on-Face or automatic Normal-To/Orthographic framing (`session/`, `shell/`).**
   - `sketch.begin` only supports origin `xy`/`xz`/`yz` planes (`at: 0`), ignores selected planar faces, never fixes `CREATE_PROFILE` `at`-offset extrusion in `Session::build` or `push_feature`, and leaves the user in tilted perspective view until manually rotating.
2. **Only raw vertex-by-vertex polyline + single Arc click; no Rectangle, Circle, Plane Switch, or Step Undo.**
   - Drawing an axis-aligned rectangle requires four manual clicks; drawing a circular boss on a face requires switching out of Sketch mode; choosing the wrong plane requires cancelling and restarting; a misclicked point cannot be removed with `Backspace` or an `Undo` button without losing the whole sketch.
3. **No live on-canvas dimension pill or direct keyboard numeric input.**
   - Length/radius/angle values live only inside the top-left HUD bar instead of near the active cursor segment/shape, and typing numbers (`12`, `12, 8`, `4.5`) cannot place exact lengths, box dimensions, radii, or coordinates without mouse precision.

## What Changes

Scope is strictly **`crates/cadio-app/` (`src/session/`, `src/shell/`, `tests/`)**, `openspec/changes/upgrade-sketch-workflow-and-tools/`, leaving `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design`, and `cadio-viewer` completely untouched, and preserving fixed chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom):

- **Planar face hosting & flush `at`-offset extrusion (`session/`):**
  - Add `SketchFaceTarget` and `selected_planar_face_target` in `session/measure.rs`, classify cardinal `xy`/`xz`/`yz` faces (refusing oblique faces clearly), offset `CREATE_PROFILE` plane origin by `at` inside `Session::build`, and preserve `Placement::default()` in `push_feature` when `at != 0`.
  - Extend `SketchBeginParams` with optional `on_face: Option<bool>` and `tool: Option<String>`, plus rich `SketchInfo` (`plane`, `tool`, `at`, `face`).
  - Add `"Sketch on face"` (`viewport:menu:sketch`) directly inside the right-click planar-face viewport context menu (`viewport_hud.rs`).
- **Auto Normal-To + Orthographic framing & exit restore (`shell/sketch.rs`):**
  - Entering `sketch.begin` or switching `sketch.plane` aligns the camera Normal-To the sketch/face normal and switches to `Projection::Orthographic` (preserving zoom distance); closing or cancelling cleanly restores `previous_camera`.
- **Quick sketch tools, plane switcher & step Undo (`shell/sketch.rs`, `session/builtin.rs`):**
  - Add closed-schema commands `sketch.tool` (`line`/`rect`/`circle`), `sketch.plane` (`xy`/`xz`/`yz` before first point), `sketch.undo_point` (`Backspace` / `sketch:undo`), and `sketch.input` (`12`, `12, 8`, `12x8`, optional `commit`).
  - Upgrade `sketch:bar` into a compact `<= 336 px` 3-row floating card keeping all legacy handles (`sketch:bar`, `sketch:readout`, `sketch:snap`, `sketch:arc`, `sketch:depth`, `sketch:close`, `sketch:cancel`, `sketch:add`) intact.
- **Closed shape preview, on-canvas `sketch:dim` pill & `sketch:typed` numeric entry:**
  - Draw closed semi-transparent wash + crisp stroke previews for `Rectangle` and 48-segment `Circle` loops in `sheet()`, mount non-blocking `sketch:dim` and `sketch:typed` canvas overlays near the active cursor/segment, and support direct keyboard numeric typing, `Backspace` char/point undo, and two-stage `Escape` (clear `typed` first, then cancel sketch).

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: selected planar-face sketch hosting (`on_face`, `at` extrusion offset, `"Sketch on face"` context menu action), automatic Normal-To + Orthographic framing with exit restoration, `Line`/`Rect`/`Circle`/`Arc` tools, plane switcher, `Backspace`/`Undo` step-back, closed shape preview + on-canvas `sketch:dim` pills, and direct keyboard `sketch.input` / `sketch:typed` entry.

## Impact

- Modified files are confined to `crates/cadio-app/src/` (`session/measure.rs`, `session/mod.rs`, `session/builtin.rs`, `session/command/tests.rs`, `shell/sketch.rs`, `shell/viewport_hud.rs`, `shell/mod.rs`), `crates/cadio-app/tests/shell_ux_wave7.rs`, OpenSpec.
- Zero changes to core crates, `cadio-viewer`, chrome heights, or existing Wave 1–6 command contracts.

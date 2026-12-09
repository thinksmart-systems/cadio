# Proposal

## Why

Wave 2 delivered multi-entity GPU highlighting, cached GPU identity picking,
diagnostic refusal/finding highlights, and Wave 1.5 shell polish inside
`cadio-app`. Three directly observable viewport-navigation, interactive
sketching, and browser-management gaps remain in the desktop shell:

- **Flat 2D compass without 3D spatial orientation or 1-click canonical views (`shell/mod.rs`).**
  `Shell::compass` renders a 62 px circle carrying only three floating axis
  dots (`compass:x`, `compass:y`, `compass:z`). Users have no 3D wireframe cube
  silhouette, no colored axis triad spokes radiating from the origin, and no
  1-click canonical view strip (`Front`, `Top`, `Right`, `Iso`) directly on
  `viewport:compass`.
- **Blind sketch canvas without live cursor tracking, rubber-band, or snaps (`shell/mod.rs`, `session/`).**
  In sketch mode, `Shell` appends points only on click (`sketch_add`), leaving
  the canvas without live `(u, v)` cursor tracking, vertex markers, a live
  rubber-band segment to the pointer, visual snap indicators, a live
  coordinate/length/angle/snap readout (`sketch:readout`), or deterministic
  snapping (`CloseLoop`, `Origin`, soft/`Shift`-forced `Horizontal`/`Vertical`,
  and opt-in 1 mm `Grid` snap toggled via `sketch.toggle_snap`).
- **Missing browser visibility toggle, feature rename, and right-click context menu (`shell/mod.rs`, `session/`).**
  `Feature::hidden` already exists in `Session` and excludes hidden bodies
  from `scene()`, `scene_bounds()`, and GPU/CPU rendering, yet no registered
  command exposes `doc.set_hidden`, no command exposes `doc.rename_feature`,
  `ui.task` cannot accept optional `params` pre-fill for edit flows, browser
  rows lack an inline `tree:vis:{id}` eye control, and right-clicking a browser
  row offers no floating context menu (`tree:menu`) for visibility, suppression,
  rollback, rename, or deletion.

Longer-term capabilities — 26-region ViewCube face/edge/corner hot-spot picking,
orthographic/perspective camera toggle, animated camera slerp transitions,
sketching on arbitrary selected B-rep faces, a geometric constraint solver
(`SketchGraph` with parallel/tangent/concentric/inline dimension editors),
drag-and-drop browser reordering, and inline browser text editors — require
deeper viewer, kernel, or layout infrastructure and remain explicitly deferred
beyond Wave 3.

## What Changes

Scope is strictly **`crates/cadio-app/`** (`src/session/mod.rs`,
`src/session/builtin.rs`, `src/session/command/tests.rs`, `src/shell/mod.rs`,
and `tests/`), with **zero changes to `cadio-model`, `cadio-kernel`,
`cadio-exchange`, `cadio-viewer`, `cadio-design`, or `crates/cadio-app/src/gpu.rs`**,
while preserving `docs/architecture.md` dependency direction, `just ui-layering`,
`just ui-tokens`, `just ui-type`, `just naming`, and `cadio_model::Document`
replay compatibility:

- **Session commands & `ui.task` pre-fill (`session/mod.rs`, `session/builtin.rs`):**
  - Add `Session::set_feature_hidden` and `doc.set_hidden` (recorded, one undo
    step when changed, forgets hidden entity from `Selection` on hide).
  - Add `Session::rename_feature` and `doc.rename_feature` (recorded, one undo
    step when changed, trims whitespace, rejects blank names, preserves
    persistent `feature.id`).
  - Extend `TaskBeginParams` (`ui.task`) with optional `params: Option<AnyJson>`
    pre-fill while preserving `#[serde(deny_unknown_fields)]` and headless
    no-op behavior on `Session`.
  - Register `sketch.toggle_snap` (side-effect-free on `Session`) and
    `ui.tree_menu` (validates target `id` exists in `Session::features()`,
    refuses unknown `id`, side-effect-free on `Session`).
- **Interactive 3D ViewCube & Axis Triad (`shell/mod.rs`):**
  Upgrade `viewport:compass` with a camera-projected 3D wireframe cube, colored
  X/Y/Z axis spokes (`Tokens::axis_x`, `Tokens::axis_y`, `Tokens::axis_z`),
  existing clickable `compass:x`, `compass:y`, `compass:z` chips, and a 1-click
  canonical view strip (`compass:front`, `compass:top`, `compass:right`,
  `compass:iso`) routed through `view.named` with active-view highlighting.
- **Interactive Sketch HUD (`shell/mod.rs`):**
  Track live `(u, v)` coordinates on `sketch.plane` during hover/pointer move,
  resolve snaps deterministically in strict precedence (`CloseLoop` <= 12 px,
  `Origin` <= 0.15 mm, soft `Horizontal`/`Vertical` <= 0.08 mm or `Shift`-forced,
  opt-in 1 mm `Grid` toggled via `sketch.toggle_snap` defaulting to `false`,
  otherwise 0.1 mm freehand), render vertex markers, a live rubber-band line
  (`Tokens::ok` when snapped), alignment guides, and snap markers on the
  canvas, and publish `sketch:snap` and live `sketch:readout` inside
  `sketch:bar`.
- **Browser inline visibility & floating context menu (`shell/mod.rs`):**
  Add inline `tree:vis:{id}` eye button at the trailing edge of each
  `tree:feature:{id}` row (keeping row centre unobstructed for selection and
  shift-selection), bind right-click (`MouseButton::Right`) on `tree:feature:{id}`
  to `ui.tree_menu`, and render floating `tree:menu` at root overlay level with
  5 command rows (`tree:menu:visibility`, `tree:menu:suppress`,
  `tree:menu:rollback`, `tree:menu:rename`, `tree:menu:delete`) dismissed
  deterministically on `ui.escape`, outside viewport drag, document change, or
  menu action execution.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: interactive camera-projected 3D ViewCube, axis triad,
  and 1-click canonical view strip (`viewport:compass`); interactive Sketch HUD
  (`sketch:bar`, `sketch:readout`, `sketch:snap`, canvas rubber-band, vertex and
  snap markers, and deterministic snap resolution); `doc.set_hidden`,
  `doc.rename_feature`, `ui.task` optional `params` pre-fill, `sketch.toggle_snap`,
  and `ui.tree_menu`; and browser inline `tree:vis:{id}` visibility toggle plus
  floating 5-row `tree:menu` context menu with deterministic dismissal.

## Impact

- Modified files are confined to `crates/cadio-app/src/session/mod.rs`,
  `crates/cadio-app/src/session/builtin.rs`,
  `crates/cadio-app/src/session/command/tests.rs`,
  `crates/cadio-app/src/shell/mod.rs`, and `crates/cadio-app/tests/` (such as
  `shell_ux_wave3.rs`).
- Dependency direction in `docs/architecture.md` and `just ui-layering` is
  preserved: `session/` stays free of `gpui`/`winit`/`wgpu`, `gpu.rs` stays
  the sole module naming `wgpu` (and requires no changes), and all core crates
  remain untouched.

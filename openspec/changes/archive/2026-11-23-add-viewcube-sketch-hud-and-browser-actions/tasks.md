# Tasks

Work is coordinated through three local Markdown tickets under
the change tasks. All executable behavior follows
public-interface TDD: write failing tests first, implement the smallest complete
slice, then refactor. Scope is strictly `crates/cadio-app/` with zero changes to
core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`,
`cadio-design`) or `crates/cadio-app/src/gpu.rs`.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/add-viewcube-sketch-hud-and-browser-actions/` (`.openspec.yaml`, `README.md`, `proposal.md`, `design.md`, `tasks.md`, and `specs/cad-desktop-shell/spec.md`).
- [x] 1.2 Author the change specification and task checklist and validate with `just spec-check`.

## 2. Issue 01 — Session Commands & Sketch Snap (`crates/cadio-app/src/session/`)

- [x] 2.1 Write failing unit/session command tests in `crates/cadio-app/src/session/command/tests.rs` (and `tests/program.rs` if replay-covered) for `doc.set_hidden` (recorded, undoable, forgets selection on hide, refuses unknown id), `doc.rename_feature` (recorded, undoable, trims whitespace, rejects blank names, preserves `feature.id`, generates `Entity` + `Text` task fields), `ui.task` optional `params` pre-fill, `sketch.toggle_snap` (side-effect-free on `Session`), and `ui.tree_menu` (validates feature id, side-effect-free on `Session`).
- [x] 2.2 Implement `Session::set_feature_hidden` and `Session::rename_feature` in `crates/cadio-app/src/session/mod.rs`.
- [x] 2.3 Extend `TaskBeginParams` with optional `params: Option<AnyJson>` and register closed-schema `.off_tile()` commands `doc.set_hidden`, `doc.rename_feature`, `sketch.toggle_snap`, and `ui.tree_menu` in `crates/cadio-app/src/session/builtin.rs`.
- [x] 2.4 Verify `session/` targeted suites (`--lib --test press --test program --test driver`), `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-layering`, and targeted `clippy`.

## 3. Issue 02 — ViewCube & Sketch HUD (`crates/cadio-app/src/shell/mod.rs`, `tests/shell_ux_wave3.rs`)

- [x] 3.1 Write failing headless GPUI tests in `crates/cadio-app/tests/shell_ux_wave3.rs` covering: `viewport:compass` 3D ViewCube + colored axis spokes + `compass:{x,y,z}` + `compass:{front,top,right,iso}` routing through `view.named` without viewport selection side effects; live `(u, v)` sketch plane cursor tracking; deterministic snap priority (`CloseLoop` <= 12 px, `Origin` <= 0.15 mm, soft `Horizontal`/`Vertical` <= 0.08 mm and `Shift`-forced, opt-in 1 mm `Grid` toggled via `sketch.toggle_snap` / `sketch:snap` defaulting to `false`); `sketch:readout` telemetry; and canvas rubber-band (`Tokens::ok` when snapped), vertex markers, and snap markers.
- [x] 3.2 Upgrade `Shell::compass` in `crates/cadio-app/src/shell/mod.rs` with camera-projected 3D wireframe cube, colored X/Y/Z axis spokes, `compass:{x,y,z}` chips, and 1-click `compass:{front,top,right,iso}` canonical view strip with active view highlighting.
- [x] 3.3 Implement live plane `(u, v)` tracking, `SketchSnapKind` / `resolve_sketch_snap`, `sketch_grid_snap` toggle handling (`sketch.toggle_snap`), `sketch:snap` and live `sketch:readout` in `sketch:bar`, and `sheet()` rubber-band + vertex + snap marker overlays in `crates/cadio-app/src/shell/mod.rs`.

## 4. Issue 03 — Browser Inline Actions & Context Menu (`crates/cadio-app/src/shell/mod.rs`, `tests/shell_ux_wave3.rs`)

- [x] 4.1 Write failing headless GPUI tests in `crates/cadio-app/tests/shell_ux_wave3.rs` covering: `ui.task` optional `params` pre-fill (including `doc.rename_feature` pre-filled + focused text input); inline `tree:vis:{id}` trailing eye button toggling visibility without blocking row-centre selection/shift-selection; right-click and `ui.tree_menu` opening floating `tree:menu` with all 5 command rows (`tree:menu:visibility`, `tree:menu:suppress`, `tree:menu:rollback`, `tree:menu:rename`, `tree:menu:delete`); and deterministic dismissal on `ui.escape`, outside viewport drag, document change, and menu action execution.
- [x] 4.2 Wire `Shell::call("ui.task", ...)` optional `params` pre-fill and `Shell::browser()` trailing-edge `tree:vis:{id}` eye control + `MouseButton::Right` handler in `crates/cadio-app/src/shell/mod.rs`.
- [x] 4.3 Implement floating `tree:menu` overlay (`tree:menu:{visibility,suppress,rollback,rename,delete}`) and all four deterministic dismissal paths in `crates/cadio-app/src/shell/mod.rs`.

## 5. Final Verification & Live Visual QA

- [x] 5.1 Run full repository checks: `just spec-check`, `just ui-check`, `just fmt-check`, `just clippy`, `just naming`, and `cargo test -p cadio-viewer --offline --locked`.
- [x] 5.2 Launch the shell (`just ui`) and inspect live/captured frames verifying 3D ViewCube legibility across dark/light themes, Sketch HUD rubber-band + snap markers + readout, inline `tree:vis:{id}` row alignment, and floating `tree:menu` positioning without clipping.

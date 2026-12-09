# Proposal

## Why

Waves 1–7 unlocked the command surface, GPU highlighting & picking, ViewCube, Sketch HUD, typographic branding + Ribbon hierarchy, polished Browser/Properties/History/Status chrome, viewport precision navigation (`Ortho`, Zoom-to-Cursor, `Normal-To`, Section, Measure, Viewport Menu), and on-face sketching with tools and numeric entry. However, 3D parametric direct modeling in Cadio still has four high-impact interactive gaps:

1. **No 3D Direct Manipulation Gizmos:** Editing dimensions (`width`, `height`, `above`, `radius`, `wall`) or feature placement (`x`, `y`, `z`) requires reaching into the `Properties` dock sliders instead of grabbing handles directly in the 3D viewport.
2. **No Live Pre-Commit Task Preview:** Parameterized tasks (`doc.fillet`, `doc.shell`, `doc.boolean`, `doc.combine*`, `doc.cut`, `doc.create_body`, etc.) show zero live preview or pre-commit refusal diagnostics before clicking `Run`.
3. **Passive Selection Slots in Task Cards:** Opening `doc.fillet` does not auto-switch the pick filter to `Edges`, opening `doc.shell` or `doc.boolean` does not switch to `Faces`, target/tool operands lack distinct visual role colors, and edge selections lack dedicated clear/summary rows or floating viewport guidance (`task:banner`).
4. **No Window / Crossing Marquee Selection:** Selecting multiple edges (such as all four vertical edges of a prism) or multiple bodies requires `Shift`-clicking one element at a time.

## What Changes

Scope is strictly `crates/cadio-viewer/src/{pick.rs, select.rs, lib.rs}`, `crates/cadio-app/src/{session/{mod.rs, builtin.rs, command/tests.rs}, shell/{gizmo.rs, task_preview.rs, viewport_hud.rs, ribbon.rs, mod.rs}}`, `crates/cadio-app/tests/shell_ux_wave8.rs`, OpenSpec, leaving core model/kernel/exchange/design crates, `gpu.rs`, `theme.rs`, and chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) intact:

- **Viewport Marquee Selection (`cadio-viewer`, `session/`, `shell/`):**
  - Add `MarqueeMode::{Window, Crossing}`, `Pick::in_rect`, and `Selection::apply_box` in `cadio-viewer`.
  - Add `Session::pick_rect` / `Session::box_select` and closed-schema `select.box` + `select.box_mode` (`W` / `nav:box_select` / `View > Selection`).
  - Support left-to-right `Window` (solid accent wash/border) and right-to-left `Crossing` (dashed green wash/border) marquee drags via `box_select_mode` or `Shift`/`Alt`+left-drag without disturbing click selection or left-drag orbit.
- **Live Pre-Commit Task Preview & Selection Slot UX (`shell/task_preview.rs`, `shell/mod.rs`):**
  - Evaluate open `TaskState` edits against a cloned scratch `Session` (`TaskPreviewCache`) without mutating document state or undo history.
  - Render additive/modify/subtractive live preview entities + tool wireframes and surface live pre-commit refusal conflicts before commit (`ui.task_preview`).
  - Keep viewport picking bound strictly to real committed `session.scene()` geometry when previewing so synthetic `task_preview:*` IDs cannot hijack picks.
  - Auto-switch and restore `PickFilter` (`Edges` for `doc.fillet`, `Faces` for `doc.shell`/`doc.boolean`/`doc.fit`/etc.), paint semantic slot role highlights, add `ui.task_slot`, `task:edges`, and mount floating `task:banner`.
- **3D Direct Manipulation Gizmos (`shell/gizmo.rs`, `session/builtin.rs`):**
  - Add `GizmoMode::{Dimension, Move, Off}`, `ui.gizmo_mode` (`G` / `nav:gizmo`), and `ui.gizmo_drag`.
  - Render screen-constant outward dimension arrows (for pending bodies, active tasks, and selected bodies) and RGB Move Triads with `18 × 18 px` tip hitboxes, exact ray-axis drag projection, single-step undo grouping on committed bodies, and hover/drag `gizmo:badge` readouts.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: 3D direct manipulation gizmos (`Dimension` & `Move` triad), live non-mutating pre-commit task preview with early refusal feedback, task selection slot auto-filtering + semantic role highlights + `task:banner`, and left-to-right `Window` / right-to-left `Crossing` viewport marquee selection.

## Impact

- Modified/added files remain confined to `crates/cadio-viewer/src/{pick.rs, select.rs, lib.rs}`, `crates/cadio-app/src/{session/{mod.rs, builtin.rs, command/tests.rs}, shell/{gizmo.rs, task_preview.rs, viewport_hud.rs, ribbon.rs, mod.rs}}`, `crates/cadio-app/tests/shell_ux_wave8.rs`, OpenSpec.
- No changes to `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design`, `gpu.rs`, `theme.rs`, chrome heights, or unrelated files.

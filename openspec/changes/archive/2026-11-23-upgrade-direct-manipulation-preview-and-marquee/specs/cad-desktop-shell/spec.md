# Cad desktop shell

## Purpose

Define observable Wave 8 viewport direct-modeling upgrades across `cadio-viewer` and
`crates/cadio-app/`: 3D direct manipulation gizmos (`Dimension` & `Move` triad),
non-mutating live pre-commit task preview with early refusal feedback, selection slot
auto-filtering + semantic role highlights + floating `task:banner`, and left-to-right
`Window` / right-to-left `Crossing` marquee box selection.

## ADDED Requirements

### Requirement: 3D Direct Manipulation Gizmos (`Dimension` & `Move` triad)

The desktop shell SHALL display screen-constant 3D manipulation handles (`gizmo:*`) for an
active pending build, open parameterizable task card, or selected committed body in
`Dimension` or `Move` mode (`ui.gizmo_mode` / `G` / `nav:gizmo`), supporting interactive
ray-axis pointer drags and agent-driven `ui.gizmo_drag` edits with single-step undo grouping
on committed features and live `gizmo:badge` readouts.

#### Scenario: Dragging Dimension arrows and Move triad updates geometry in one undo step

- **WHEN** a committed body is selected, `ui.gizmo_drag` drags `gizmo:above` by `+4.0`, and then `ui.gizmo_mode` switches to `move` (`G`) and `ui.gizmo_drag` drags `gizmo:move:x` by `+6.0`
- **THEN** `observe.handles` exposes non-overlapping `gizmo:*` tip handles outside the body center, each drag updates the body dimension/placement accurately, and each committed edit reverts cleanly in a single `doc.undo` step

### Requirement: Live Pre-Commit Task Preview and Refusal Feedback

While a preview-capable task card is open, the shell SHALL evaluate candidate parameters against a cloned scratch session without mutating document revision or undo history, render live preview solids or tool wireframes unless toggled off via `ui.task_preview`, highlight conflicts on pre-commit refusal, and bind viewport picking to committed geometry.

#### Scenario: Live task preview renders valid edits, flags impossible parameters before commit, and leaves revision untouched

- **WHEN** `ui.task` opens `doc.fillet` on a body and adjusts `radius` smoothly and then to an oversized value before cancelling or opening `doc.boolean` (`difference`)
- **THEN** valid values update live preview geometry without incrementing `session.revision()`, oversized values enter `Refused` state highlighting the conflicting entity pre-commit, toggling `ui.task_preview` shows/hides the preview without mutating the document, and `ui.task_commit` produces the exact final solid

### Requirement: Task Card × Viewport Selection Slot UX

Opening a parameterized task SHALL auto-switch and restore the viewport `PickFilter` unless overridden manually via `select.filter`, color-code selection slot roles in the viewport, expose slot focus/clear controls (`ui.task_slot`, `task:edges`, `task:slot_clear:*`), and mount a top-center floating `task:banner`.

#### Scenario: Task slot filtering, role guidance banner, and clear controls round-trip cleanly

- **WHEN** `doc.fillet` or `doc.boolean` opens from `PickFilter::Both`
- **THEN** `doc.fillet` switches to `Edges` and publishes `task:banner` + `task:edges`, `ui.task_slot` can focus or clear `edges`, `doc.boolean` distinguishes Target vs Tool slots, and cancelling or committing restores the prior `PickFilter`

### Requirement: Viewport Window and Crossing Marquee Selection

The viewer and shell SHALL provide geometric `MarqueeMode::{Window, Crossing}` selection
via `Pick::in_rect` / `Selection::apply_box`, `select.box`, and toggleable `select.box_mode`
(`W` / `nav:box_select` / `View > Selection`), where left-to-right drags require full screen
containment (`Window`, solid accent overlay) and right-to-left drags match contained or
intersected geometry (`Crossing`, dashed green overlay) without interfering with left-drag
orbit or single-click selection.

#### Scenario: Window and Crossing boxes select bodies and batch-select fillet edges

- **WHEN** a user activates box-select (`select.box_mode` / `W` or `Shift`/`Alt` drag) and drags left-to-right (`Window`) over one of two bodies or right-to-left (`Crossing`) across multiple edges under `Edges` filter
- **THEN** `Window` selects only fully enclosed entities, `Crossing` selects enclosed or intersected entities (including all four vertical edges of a prism in one drag for `doc.fillet`), and `Escape` exits `box_select_mode` cleanly before clearing selection

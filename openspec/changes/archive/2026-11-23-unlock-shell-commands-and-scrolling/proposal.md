# Proposal

## Why

The desktop shell (`cadio-app`) already registers a rich typed command surface
with derived JSON schemas, yet human users cannot reach or read much of it:

- **Duplicate command registrations and capped palette discovery.**
  `view.orbit`, `view.pan`, `view.zoom`, and `view.named` are registered three
  times each (`127` entries for `119` unique command IDs), and the `Ctrl+K`
  command palette (`ui.palette`) filters only currently available commands,
  hard-caps the list at `.take(8)`, hides why unavailable commands cannot run,
  omits keyboard shortcuts and group labels, and invokes `ui.palette_run` with
  empty parameters `{}` so every parameterized command immediately fails.
- **Parameterized commands silently skipped on the ribbon.**
  `ribbon()` skips any tile command whose schema requires parameters
  (`requires_params()`), hiding `doc.fillet`, `doc.shell`, `doc.fit`, and
  `doc.boolean`, while `doc.delete_features` cannot run from its ribbon tile or
  `shift-delete` because `selection_param` handles single IDs rather than
  multi-entity `ids` arrays.
- **Clipped panes and misleading property reporting.**
  The left browser dock, all side panes (`text`, `diff`, `bom`, `agent`,
  `design`), the ribbon strip, and the horizontal timeline strip use
  `.overflow_hidden()` without scroll containers; `appbar:settings` is inert
  furniture (`command = None`); `ui.toggle_diff` is `.off_tile()` with no
  ribbon control; and `properties()` prints the document evaluation summary
  twice when a feature is selected while suppressing capability refusal lines
  whenever a body is selected.

Longer-term UI/UX capabilities — GPU multi-entity and edge highlighting, 3D
viewport drag gizmos and fast preview separation, a contextual `SketchGraph`
canvas with live constraints/DOF, and GPU section planes or B-rep measure
tools — depend on viewer, GPU pass, or kernel work outside this slice and stay
explicitly deferred beyond Wave 1.

## What Changes

Scope is **`cadio-app` only**, with **zero changes to `cadio-kernel`,
`cadio-model`, `cadio-exchange`, or `cadio-viewer`**.

- **Registry hygiene and unavailability diagnostics (`session/`):**
  Deduplicate `view.orbit`, `view.pan`, `view.zoom`, and `view.named` so every
  command ID is registered once; add `Command::unavailable_reason` (backing
  `Command::available`) and `Command::selection_is_array`; wire
  `doc.delete_features` to `on_selection("ids").accepts_many()`; require
  `Requirement::Document` on `doc.fillet`, `doc.shell`, `doc.fit`, and
  `doc.boolean`; keep non-tile/multi-argument internal helpers off the ribbon and
  expose `ui.toggle_diff` on `Inspect -> Observe`; add `FourEdgeParams.radius`
  schema bounds; and register four declarative `.off_tile()` `ui.task*` commands
  keeping headless `Registry::call` side-effect-free.
- **Schema-driven task introspection (`session/params.rs`):**
  Add `TaskField` / `TaskFieldKind`, `seed_task_params`, `task_fields`, and
  `set_task_param` derived purely from `Command::params_schema()` and current
  selection.
- **Scrollable shell layout and honest property panel (`shell/mod.rs`):**
  Convert overflowing containers (`browser`, side panes, `ribbon`, `history`,
  and the full-catalogue `picker`) to stateful GPUI scroll containers; replace
  inert `appbar:settings` with `appbar:palette` running `ui.palette`; remove
  the duplicate summary block in `properties()` and keep capability refusal
  lines visible even when a body is selected; and wire `selection_is_array`
  dispatch for multi-selection delete from ribbon and shortcut.
- **Full `Ctrl+K` palette and property task cards (`shell/mod.rs`):**
  Remove the 8-item palette cap, display unavailable commands with their
  unavailability reasons, shortcuts, and group tags, and filter by label, id, or
  group. Launch parameterized commands from ribbon or palette into a
  schema-driven task card in the property panel (`TaskState` in `Shell`),
  keeping programmatic `doc.*` calls headless, keeping the card open with its
  refusal reason if commit fails, and cancelling the active task on Escape
  before clearing selection.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: unique command registration, full-catalogue command
  palette with availability reasons, schema-driven property task cards for
  parameterized commands, multi-entity selection deletion from ribbon and
  shortcut, scrollable workspace containers, `appbar:palette`, `ui.toggle_diff`
  on the `Inspect` ribbon, and non-duplicated property evaluation summary with
  visible capability refusals.

## Impact

- Modified files are confined to `crates/cadio-app/src/session/` (`command.rs`,
  `command/tests.rs`, `builtin.rs`, `params.rs`), `crates/cadio-app/src/shell/mod.rs`,
  and `crates/cadio-app/tests/`.
- Dependency direction in `docs/architecture.md` and `just ui-layering` is
  preserved: `crates/cadio-app/src/session/` remains free of `gpui`, `winit`,
  and `wgpu`, and no core crate changes.

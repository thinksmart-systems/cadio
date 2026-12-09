# Tasks

Work is divided into three sequential/parallelizable implementation tickets under
the change tasks. All executable behavior follows public-interface
TDD: write failing tests first, implement the smallest complete slice, then
refactor. Scope is strictly `crates/cadio-app/` with zero changes to core crates
(`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`).

## Issue 01 — Registry deduplication, unavailability reasons, and task schema (`crates/cadio-app/src/session/`)

- [x] 1.1 Write failing unit tests in `session/command/tests.rs` (`no_command_id_is_registered_twice`, `unavailable_reason_agrees_with_availability`) and `session/params.rs` covering `seed_task_params`, `task_fields`, and `set_task_param` (`doc.shell`, `doc.fillet`, `doc.fit`, `doc.boolean`, `doc.fillet_top`, `doc.export_stl`).
- [x] 1.2 Implement `Command::unavailable_reason`, delegate `Command::available`, and add `Command::selection_is_array` in `session/command.rs`.
- [x] 1.3 Deduplicate `view.orbit`, `view.pan`, `view.zoom`, and `view.named` in `session/builtin.rs`; update `.off_tile()`, `Requirement::Document` (`FILLET`, `SHELL`, `FIT`, `BOOLEAN`), `.on_selection("ids").accepts_many()` (`doc.delete_features`), `FourEdgeParams.radius` schema range, and expose `ui.toggle_diff`; register closed-schema `.off_tile()` commands `ui.task`, `ui.task_param`, `ui.task_commit`, `ui.task_cancel`.
- [x] 1.4 Implement `TaskField`, `TaskFieldKind`, `seed_task_params`, `task_fields`, and `set_task_param` in `session/params.rs` using pure JSON schema introspection (no `gpui`/`wgpu`).
- [x] 1.5 Verify `cargo test -p cadio-app --lib --offline --locked`, `cargo fmt --all -- --check`, `just ui-layering`, and check `crates/cadio-app/tests/` for any brittle count assumptions.

## Issue 02 — Scrollable workspace panes, app bar, Inspect Compare, multi-delete, and property panel fixes (`crates/cadio-app/src/shell/mod.rs`, `tests/`)

- [x] 2.1 Write failing headless GPUI tests covering: `appbar:palette` replacing `appbar:settings`, `toolbar:ui.toggle_diff` on `Inspect -> Observe`, single non-duplicated document summary and visible capability refusals in `properties()` when a body is selected, multi-selection delete (`toolbar:doc.delete_features` and `shift-delete`), and scrollable overflow containers.
- [x] 2.2 Replace `.overflow_hidden()` with `.id(...)` + `.overflow_y_scroll()` on `browser` tree and side panes (`text_pane`, `diff_pane`, `agent_pane`, `bom_pane`, `design_pane`), and `.id(...)` + `.overflow_x_scroll()` on `ribbon` tiles and `history` chip strip (keeping transport controls/counters pinned).
- [x] 2.3 Replace `appbar:settings` with `appbar:palette` bound to `ui.palette`; add `selection_is_array()` handling in `ribbon()` and `Shell::call()` for `doc.delete_features`.
- [x] 2.4 Remove the duplicated report summary block in `properties()` and keep capability refusal lines rendered even when a body is selected.

## Issue 03 — Full-catalogue `Ctrl+K` palette and schema-driven Property task cards (`crates/cadio-app/src/shell/mod.rs`, `tests/`)

- [x] 3.1 Write failing headless GPUI tests covering: full-catalogue `ui.palette` (no 8-item cap, unavailable commands shown with reason/shortcut/group, filtering by label/id/group, unavailable execution blocked), ribbon and palette launches opening schema-driven task cards in `properties()` for `doc.shell`/`doc.fillet`/`doc.fit`/`doc.boolean`, parameter edits and commit (1 undo step), refused commit keeping the card open with error, programmatic `doc.*` remaining headless, and Escape cancelling the task card before clearing selection.
- [x] 3.2 Upgrade `picker_entries` and `picker_overlay` to remove `.take(8)`, make the entry list scrollable (`.id(...)` + `.overflow_y_scroll()`), include unavailable commands with `unavailable_reason`, `shortcut`, and `group`, filter on label/id/group, and block executing unavailable entries.
- [x] 3.3 Add `TaskState` to `Shell` and wire `Shell::call`, `ribbon()`, `ui.palette_run`, `ui.task*`, `ui.escape`, viewport selection slot syncing, and `properties()` task card rendering (`Entity`, `EntityList`, `Number`, `Choice`, `Text`) over `session::params::{seed_task_params, task_fields, set_task_param}`.

## Final verification

- [x] 4.1 Run `just spec-check` (`openspec validate --all --strict --no-interactive`) and verify exit 0.
- [x] 4.2 Run `just ui-check` (`ui-tokens`, `ui-type`, `ui-layering`, and `cargo test -p cadio-app --offline --locked -- --test-threads=1`), `just fmt-check`, `just clippy`, and `just naming`.

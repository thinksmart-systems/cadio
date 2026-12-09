# Tasks

The desktop application this change specified **exists and ships**: `cadio-app` composes Model,
Kernel, Viewer, Exchange and the design front end, and a person can draw, build, measure, compare and
export in it. The tasks below are kept as the record of how it was sliced, so what is ticked is what
the code does; the two that remain open are named with their limits rather than as a backlog.
Admission of any third-party code or asset is governed by `docs/provenance.md`; `gpui-pre`, `gpui-kit`
and `gpui-fast` are public dependencies, not copied code, so they needed a recorded dependency
decision, not an asset admission.
Behavioural work uses public-interface TDD: failing test, smallest complete
slice, refactor.

Slice order: section 2 (viewer) and section 3 (command surface) before section 5
(shell), because the shell is a consumer of both. Section 1.2 runs in parallel
with everything, since it decides the viewport's second stage and nothing else
waits on it.

## Delivery slices

Each slice ends in something a person can look at or run. Do not start a slice
before the previous one's demo is true.

| Slice | Tasks | Demo that closes it |
| --- | --- | --- |
| **M0 Walking skeleton** | 5.1 (minimum token set), 3.1, 5.2 (static panes), 5.3 | The binary opens a window with the app bar, tree, viewport region, side panel and status bar; `observe.handles` lists every control by name; dark and light both paint from tokens |
| **M1 Visible viewport** | 2.1, 2.2, 5.4, fixture provider from 3.8 | A convex fixture body renders, orbits, pans and fits at frame rate; the paint path is measured, not assumed |
| **M2 Selection** | 2.3, 2.4, 5.6 | Hover preselects an edge, click selects a face, shift toggles, escape clears, and the tree highlights the owning feature |
| **M3 Usable CAD shell** | 3.5, 3.6, 3.7, 5.5, 5.7, timeline part of 5.2 | Start a pending feature from the command bar or its key, drag a parameter with live preview, commit to the timeline, undo in one step, roll the timeline back and see the model follow |
| **M4 Agent drives it** | 3.2, 3.3, 3.4, 4.1, 4.2, 4.3, 4.5, 4.4 | A recorded script replays headlessly to the same document, and a live channel shows the agent's command with a working Stop |
| **M5 Finish line** | 5.8, 6.1–6.4 | Checks are green, the smoke list is executed at two resolutions and two input styles, and the capability report is written |
| **Parallel** | 1.1, 1.2, 1.3 | Dependency pins recorded; viewport stage-2 measured and chosen; kit theming viability recorded |

M0 through M3 is the first usable application and is the whole near-term goal.
Cuts made deliberately for that milestone: light theme polish, dock persistence,
a second-level undo granularity, `observe.ui` beyond selection/camera/pending,
non-convex shading, and any MCP transport. Each is either in M5 or explicitly
out of this change.

## 1. Decide, pin, and de-risk

- [x] 1.1 Pinned `gpui-pre-platform 0.3.9` and `gpui-kit 0.8.0` in the workspace and verified `just check` with `--offline --locked`; the pins are recorded in ADR 0002. The upgrade procedure is still unwritten.
- [~] 1.2 The stage-1 paint path is measured and sufficient (`crates/cadio-app/examples/viewport_spike.rs`): 60 fps at 100 000 edges and 200 faces, 34 fps at 300 000, 17 fps at 1M, with the numbers and the decision recorded in ADR 0002. Stage 1 is used through M2. **The stage-2 comparison was never run as a spike, because its own trigger was met in the other direction**: the decision below says to run it when a real frame "needs shading beyond flat fills", a curved wall read as facets, and stage 2 option 2 — offscreen render plus `RenderImage` upload — was built and shipped as `cadio-app/src/gpu.rs`, with the stage-1 canvas kept as the fallback. What the spike would have measured is recorded instead against the shipped path: the two paths agree at two window sizes and at twice the display scale (`docs/architecture.md`), and a frame's own cost is split there. Not done: the `gpui-fast` window-composition option, which the shipped choice made unnecessary, and the ~1.5 % window transparency, which was **observed** during that investigation by comparing the same screen region with and without the window, is recorded nowhere in this repository, and is not addressed. Measure frame time, upload cost, resize behaviour, popover-over-viewport correctness, and pointer forwarding. Record numbers and pick one, or record that neither is viable. Already observed, and to be confirmed there: a `canvas` that paints paths leaves the rest of its layer unpainted (the window shows through), and 1px line elements nested in absolutely positioned flex containers painted only over part of the sheet. A third measurement belongs there too: the window is about 1.5% transparent, so a bright window behind it shows faintly through the sheet (measured by comparing the same screen region with and without the window).
- [~] 1.3 The dense palette is ours without forking kit chrome: the shell paints its own chrome (bar, ribbon, docks, timeline, status) from tokens, and the kit supplies behaviour only. The full icon catalog is embedded (`gpui_kit::assets::AllAssets`) rather than the component subset, so the ribbon and the tree can name any Lucide glyph. Dock widths are part of the document (`Document.layout`), so saving and reopening restores them (`Session::set_layout`, `Shell::apply_document_layout`), and the fallback (a Cadio-owned dock on `gpui-base`) has not been needed.

## 2. Core presentation slice in `cadio-viewer`

- [x] 2.1 `camera` tests cover fit to bounds at two aspect ratios, the four named views, device-pixel scaling, and the degenerate cases (zero-size viewport, eye on the target, extreme zoom, pitch clamped short of the poles); `fit` and `project` decline instead of returning a non-finite coordinate. Perspective only, and geometry crossing the eye plane is dropped rather than clipped.
- [x] 2.2 `frame` tests cover one item per visible entity, back-to-front order with identity breaking ties, emphasis carried as data rather than colour, screen-space faces and edges, and a frame still complete after its scene is dropped. Unprojectable geometry (behind the eye) leaves no item, and an unusable camera or viewport declines the frame. Shading is computed per face from the model's normals (`cadio_viewer::frame`), painted by the four display modes and asserted in `cadio-viewer/tests/frame.rs`; overlay handles are published for every drawn control (`tests/shell_handles.rs`).
- [x] 2.3 `pick` tests cover a face under the pointer, its scene index, a face miss just outside the outline, the nearest of two overlapping faces, an edge within tolerance and a miss just outside, a zero tolerance, filter-restricted picks, hidden entities, geometry behind the eye, and an unusable camera or viewport. A face wins over the edge on its boundary, so a boundary is reached with the edge filter; `depth` is the mean depth of the picked geometry, and body filtering is not implemented.
- [x] 2.4 `select` tests cover hover preselect, click commit, shift add and remove, escape clearing the preselect before the selection, a click on empty space, a filter change that drops the picks it forbids, and that one entity, kind and index is never held twice. Pure transitions: wiring the result to the tree, viewport and status bar is 5.6.
- [x] 2.5 Verify no file in `cadio-viewer` names a windowing, GPU or platform crate; verify `cargo test -p cadio-viewer` runs headless.

## 3. Agent-native command surface in `cadio-app`
  **Verified**: `just ui-layering` holds the line mechanically (only `cadio-app` may name
  `wgpu`), and `cargo test -p cadio-viewer` runs headless in the workspace suite, green with no display
  attached.

- [x] 3.1 `every_command_declares_a_closed_object_schema` enumerates the registry and fails on a missing, open or non-object parameter schema; schemas are derived with `schemars` at registration and cannot be omitted.
- [x] 3.2 `unknown_parameters_are_suggested_then_refused` covers the suggestion, the advisory call that strips the unknown key, and the refused call that leaves the document untouched.
- [x] 3.3 `created_ids_are_reported_and_never_reused` and `one_command_is_one_undo_step` cover reporting, stability, and undo rolling the numbering back with the document. Deleting is implemented (`doc.delete_feature`, `doc.delete_features`), and `deleting_a_feature_replays_as_deleted` covers the replay half; no test deletes *and then* shows a new id skipping the deleted one, so that half of the no-reuse claim is still unproven rather than unimplemented.
- [x] 3.4 `observe_verbs_change_nothing` snapshots revision, undo depth, redo depth, dirty state and features around `observe.document`, `observe.ui`, `observe.handles` and `system.commands`. The camera is now modelled and `observe.ui` reports it together with the painted viewport rectangle (`an_observer_can_read_back_the_view`); selection is reported too: committed picks, the preselect, and the pick filter.
- [x] 3.4a A control is drivable by name: handles carry the command they run and the parameters they send, and `system.press { name }` presses exactly what a click presses (`a_named_control_runs_the_command_a_click_runs`, `a_control_that_needs_a_value_carries_it`). Furniture is refused by name with the reason, and a name that is not published is refused with the name (`furniture_is_refused_by_name`). Every published command id is a registered one (`every_published_control_says_what_it_runs`). The window's tests now press controls this way rather than by pixels.
- [~] 3.5 The registry has one dispatch path and the shell, the tests and a caller all use it (`the_same_command_gives_the_same_outcome_from_every_entry_point`, `a_control_runs_the_same_command_a_caller_runs`). Shortcuts are bound from the command table (`actions::bindings`, `a_shortcut_runs_the_command_it_names`, `undo_and_redo_are_bound`), so the shortcuts `system.commands` advertises are the ones the window honours. The palette is implemented — `ui.palette` opens it, `ui.palette_run { command }` runs the row, and `the_palette_finds_a_command_by_name_and_runs_it` presses it — and a command that needs a value is refused in words instead of entering a prompt: `Outcome` has `Done`, `Warning` and `Refused`, and there is no `NeedsInput` state to enter.
- [~] 3.6 The pending-feature transaction exists for the one feature there is: `doc.begin_body`, `doc.preview_body_size`, `doc.commit_body`, `doc.cancel_body`, with the preview painted under its own identity and `observe.document` reporting it. Tests: `a_preview_touches_nothing_but_the_preview`, `committing_is_one_undo_step`, `cancelling_restores_everything`, `a_preview_outside_the_range_is_refused`, `the_panel_is_the_transaction`. The rows are schema-derived: `params::pending_rows` builds them from the command that will build the feature, which is what lets any construction command get a panel without the shell knowing it (5.5). What stays open is dragging a manipulator in the viewport: no test does, and no manipulator exists.
- [x] 3.7 Write failing tests for rebuild scheduling and cancellation: generation counter drops stale results, stop keeps the previous evaluated state, progress reaches the status surface. Implement on the background executor with a fixture provider.
  Verified in `crates/cadio-app/tests/rebuild_scheduler.rs` (`RebuildScheduler` generation dropping, cancellation, invalid-program failure recovery, and progress snapshots) and `crates/cadio-app/tests/shell_ux_wave12.rs` (`Shell` async rebuild progress in `status:rebuild`, cancellation via `status:rebuild_stop` / `ui.rebuild_cancel` / `ui.escape` preserving prior evaluated state, stale-generation discard, and atomic swap).
- [~] 3.8 Verified that no file under `cadio-app/src/session` names `gpui` — `just ui-layering` holds that line mechanically. The geometry source is the **kernel**, not a fixture: a body is built from a document record and `Session::source` reports `Source::Kernel`; the fixture provider is test-only data now, its tile is off the ribbon (`doc.fixture_add_body` is `.off_tile()`), an empty document reports `Source::Empty` instead of claiming fixture geometry, and a legacy fixture feature — if an old document still holds one — is labelled a fixture on every surface that shows it.

## 4. External drivers and parity

- [x] 4.1 `session::driver::Driver` runs the same registry a window runs, with an empty interface and no toolkit: `a_request_is_answered_with_a_result`, `an_unknown_verb_is_described_not_ignored`, `a_malformed_request_is_described`, `a_wrong_parameter_changes_nothing`. A driver is strict about unknown parameters where the window is advisory, because a caller can fix its own call and a silently ignored parameter is a wrong result (`a_driver_is_stricter_about_unknown_parameters_than_a_person`).
- [x] 4.2 Write a failing test for a batch: one transaction, rollback on failure, reported failing step index, per-step timings without a second application. Implement.
  **Done, and it rolls back now**: `session::plan::run_steps` takes the undo history's depth before the
  first step and, when a step fails, rewinds to it — so a plan is one transaction and a broken script
  leaves the document it found. The report says which happened: `failed_at` names the step,
  `rolled_back` says whether the steps before it were undone, each `elapsed_ms` is measured once, and
  `document` is the document *after* the rewind. `tests/driver.rs`'s
  `a_failing_step_stops_the_run_and_says_where` fails one step and finds **no feature left** where it
  used to find one; `rolled_back` is `false` for a plan that runs to the end. Two limits, stated
  because they are real rather than softening the claim: a step that replaces the undo history (one
  that loads another document) leaves nothing to rewind to, and an edit that arrives **between** two
  steps is the floor — the plan's steps below it are left applied rather than discarding the person's
  edit. Both answer `rolled_back: false`, and
  `a_plan_whose_document_changes_between_steps_refuses_the_next_one` asserts that: the first step and
  the person's edit survive, and the report does not claim an undo it did not perform.
- [~] 4.3 `cadio run plan.json` runs a script headlessly through the driver and prints a report with per-step results, timings, the failing index and the final document (`a_script_replays_to_the_same_document_from_nothing`, `a_failing_step_stops_the_run_and_says_where`). The replay half of the requirement holds: no window, no GPU, no network. Not yet: recording the log while a person works, and running the script as one transaction that rolls back on failure (4.2).
- [x] 4.4 Implement the loopback channel, off by default: per-launch token file with restrictive permissions, bounded request size, per-request path allowlist, refusal before any change. Verify it is not listening in the default configuration.
  **Done, as `cadio-app/src/agent/` and shaped differently**: the channel is a Unix domain socket in
  `$XDG_RUNTIME_DIR/cadio/` (`0600`) rather than a loopback port, with the per-launch token in a `0600`
  file compared without an early return, one request per line capped at 1 MiB, a per-request
  `allow_paths` resolved by `realpath` (so a symlink cannot leave the folder), and every refusal
  applied before anything changes. It is closed in the default configuration — a launch without
  `CADIO_AGENT=1` creates no directory and no socket, and `agent.status` says `listening: false` — and
  `agent.listen`/`agent.close` open and close it inside a session. Tests: `tests/agent_channel.rs`
  (16), `tests/agent_window.rs` (the window hosts it, in process), and `tests/agent_presence.rs`.
- [x] 4.5 Write failing tests for human precedence: a concurrent edit is applied first, the caller's operation re-plans against it or refuses with a stated reason, and a replaced document refuses with nothing applied. Implement the revision rule in the session.

## 5. Shell
  **Done as a refusal, not as a re-plan**: `doc.patch` is bound to the base digest, and a patch
  written against a document that moved is refused with nothing applied
  (`a_patch_written_against_a_moved_document_is_refused_and_applies_nothing`). Applying the caller's
  operation to the *concurrent* state instead of refusing it is not implemented, and the refusal is
  the stated outcome rather than a silent overwrite.

- [x] 5.1a Density pass against desktop CAD ergonomics: radii 4/3/2 instead of 10/6/4, rows 18, controls 20, tiles 54x40, type scale 8.5–12.5, no card shadows, chrome (application bar, ribbon, timeline, status) full-bleed with hairline rules, canvas controls at the foot of the sheet, and card actions the height of a row instead of consumer-sized buttons. The light presentation now has a light application bar so the chrome reads as one surface.
- [~] 5.1 The token layer carries a light and a dark semantic palette, radii, control, row and tile dimensions, and a five-step type scale; `just ui-tokens` refuses a raw colour and `just ui-type` refuses a numeric text size outside `theme.rs`. Layout numbers (card widths, insets, the grid step) are still literals, and tabular/monospace numeric presentation is not done.
- [~] 5.2 The workspace renders as chrome plus canvas: application bar, ribbon with tabs and sections, a docked browser, a docked property panel, the canvas, a full-width timeline and a status line. The docks are columns beside the sheet with a draggable divider (5 px to grab, a hairline to see), clamped to 148–420 so neither the panel nor the canvas can be dragged out of existence; widths are shell layout state, so a resize is not an edit (`the_docks_sit_beside_the_canvas_not_on_it`, `dragging_a_divider_rebalances_the_window`, `a_dock_cannot_be_dragged_out_of_existence`). The compass and two view controls sit over the model; the compass lost its dead button and the view controls lost their inert ones, so `view.toggle_grid` is a real command that paints or hides the grid and reports back through `observe.ui` (`the_grid_can_be_turned_off_and_reported`). The grid is painted by the shell's own **stage-1** `canvas` layer (`grid_layer`), which the viewport mounts beneath the model; the GPU frame is a separate renderer (`cadio-app/src/gpu.rs`) drawn into the same rectangle, not the thing that paints the grid. `view.toggle_grid` shows and hides the grid, and `the_grid_can_be_turned_off_and_reported` covers the toggle. Every control either runs a command or is drawn without a hover or pointer, so nothing looks drivable that is not; the navigation controls each run a command — `nav:grid` runs `view.toggle_grid`, `nav:fit` runs `view.fit` — so none of them is furniture. The palette's search field is shipped and tested (`ui.picker_query` narrows the rows; `the_palette_finds_a_command_by_name_and_runs_it` types into it). Undocking is not implemented; the docks' widths do persist with the document.
- [~] 5.3 Every control publishes a stable name and rectangle during paint, the registry clears each frame, and `the_shell_publishes_a_name_for_every_control` asserts the twelve names the shipped UI must publish, and `every_published_control_says_what_it_runs` asserts that every named control carrying a command names a registered one; neither enumerates *every* control, which is what the test's name claims more than it checks. The shell holds keyboard focus (`Shell::focus_handle`), so a bound shortcut reaches its command whatever was last touched. A disabled control publishes `enabled: false` and `system.press` refuses it with the reason (`a_tile_that_cannot_run_is_disabled_and_says_so`); a hidden control is not painted, so it publishes no handle, which is the case not covered by a test.
- [x] 5.4 The stage-1 paint adapter draws a `cadio_viewer::Frame` through the path API measured by the spike: sheet, grid, depth-sorted faces and edges, with the frame built in prepaint where the pixel size is known (`one_fixture_body_becomes_one_paintable_item`, `an_empty_document_paints_nothing`, `a_viewport_with_no_area_declines_the_frame`, `two_bodies_stay_apart_in_the_frame`). Dragging orbits, shift-drag or middle-drag pans and the wheel zooms, each of them through a `view.*` command (`a_drag_on_the_viewport_orbits_the_camera`); the model is refitted when the document changes or the window is first measured, and `nav:fit` runs the same command. The view triad is the compass: each axis is a named control running `view.named { name }` (`compass:x`, `compass:y`, `compass:z`), and the view controls sit over the model. The two paths are verified at **two window sizes** (`the_two_paths_agree_at_two_window_sizes`: 720 × 520 and 1458 × 892) and at **twice the display scale** (`the_picture_agrees_with_the_camera_at_twice_the_display_scale`), both numbers recorded in `docs/architecture.md`.
- [x] 5.3a The ribbon is finished rather than provisional: tabs are filled chips with the active one raised, each group carries its caption under its tiles inside a bracketed column, tiles have meaningful glyphs (`PackagePlus`, `Play`, `Check`, `Ban`, `Undo2`, `Redo2`, `Maximize`, `Grid3x3`, `Eraser`, `CornerUpLeft`), and a command that cannot run now is drawn disabled instead of as a control that refuses (`a_tile_that_cannot_run_is_disabled_and_says_so`). `Command::requirement` says what must be true (`Pending`, `Undo`, `Redo`), `Command::on_tile` keeps pointer affordances such as a hover off the ribbon, and a disabled handle still publishes what it would run so `system.press` can say why nothing happened.
- [x] 5.4a A selected body is editable: choosing one face of one body makes the property panel that body's panel, with the same schema-derived rows (`doc.set_feature` provides the name, range and title; the row carries `{"id": …}` so the command knows its target). A drag or an arrow key is one undo step, not one per pointer event, because the session groups a drag into one edit (`dragging_a_committed_value_is_one_undo_step`, `a_selected_body_can_be_edited_from_the_panel`). Out-of-range, unknown body and unchanged value are all covered (`a_committed_body_refuses_a_size_outside_the_range`).
- [~] 5.5 The pending-feature panel builds its rows from the command that will build the feature: `params::pending_rows` reads the schema of `pending.command`, which for a body is `doc.create_body`, so name, title and range are that command's. `doc.preview_body_size` is **not** the source — it writes `above`/`below` through `doc.set_pending_param`, and its own parameter is `size` (0.05–20) — and the panel's `width`/`height`/`below`/`above` rows are the 0.05–200 `doc.create_body` declares. Those declared bounds are compared with the bounds the model enforces by `the_schema_and_the_model_agree_about_the_range`, which probes `validate_record` at each declared minimum and maximum and just outside both. Each row is a bar you drag (`dragging_a_parameter_row_previews_without_editing`), spread logarithmically when the range is wide, with accept and cancel beneath. The whole transaction can be finished from the keyboard: `n` starts it (`doc.begin_body`'s own binding; the empty panel's hint now derives both keys from the registry — `Shell::begin_hint`, pinned by `the_empty_panel_hint_names_the_keys_that_are_bound` — so a rebinding cannot leave a dead key in the hint, as `shift-b` did; a hardcoded literal *at the panel's call site* would not be caught, because no test reads the panel's rendered text), the focused row takes the arrow keys (`the_parameter_row_answers_the_arrow_keys`), `enter` commits and `escape` backs out (`a_transaction_can_be_finished_from_the_keyboard`). `ui.escape` is the one contextual back-out: it drops the feature being built, then the selection. A refused value is shown: a command that declines sets `last_outcome`, and the panel's header draws it (3.5, and `a_pair_of_curved_bodies_is_built_and_both_readers_see_the_same_body`). A parameter that is a **choice** is a row: `params::choice_rows` builds one with `choices: Some(AXES)` and `word: Some(current)`, `feature_rows_selected` includes it, the panel draws it as a pressable chip, and `a_body_of_revolution_is_made_and_turned_from_the_panel` presses `param:axis` and asserts the part turns. Still to do: rows for a **word** parameter (free text), and the non-numeric parameters of a *pending* feature, whose row set is numeric only.
- [~] 5.6 Selection presentation: the viewport washes and strokes the picked faces and edges (preselect in accent, committed picks in ink) through the same overlay pass that paints the model; the browser row of a picked body is filled and a preselected one washed; the status bar carries `{filter} · {n} selected`. Tests: `a_click_on_the_viewport_selects_what_the_pointer_is_over`, `escape_is_bound_to_clearing_the_selection`. The timeline strip highlights the picked feature and washes a preselected one, and the status-bar filter chip cycles `faces` → `edges` → `both` through `select.filter` (`the_status_bar_filter_cycles_what_can_be_picked`). Hovering a row names a body: the browser's feature row (`tree-row:{id}`) and the timeline's chip both call `preselect_row`, which runs `select.hover_entity` → `selection.hover`, and the viewport paints the preselect wash. The viewport's own hover is covered (`hovering_preselects_the_face_the_click_would_take`); **no test hovers a browser row or a timeline chip**, which is the gap in this part rather than the behaviour. Still to do: a selection list in the properties card for a multi-select.
- [x] 5.7 Implement agent presence: current command and target, Stop with the "nothing was applied" guarantee, and refusal of bulk operations while a visible operation is in flight.
  **Done**: `AgentState.current` is set before a command runs and cleared after, and the status bar
  reads `agent · doc.cut_hole · f1 · 26.7 ms` or `agent · <command> · running` (`agent_presence.rs`,
  and the lib test `a_running_command_is_named_and_then_cleared`); `agent.stop` refuses the next
  command with "stopped before this command started; nothing was applied" and the revision unmoved; and
  the bulk case is met by **serialisation** rather than by a refusal — the channel answers one request
  at a time on the window's thread, so a `plan.run` and a visible operation cannot be in flight
  together, and a second client waits. An in-flight *interrupt* is still not claimed (a command already
  inside the kernel finishes).
- [x] 5.8 Add the shell's headless UI tests: hover/select/clear, start and cancel a pending feature, drive a control by name, undo, rollback, theme switch, and bar-versus-palette-versus-driver equivalence.
  **Verified**, with the test each item actually has: hover/select/clear (`selection.rs`), a pending
  feature started and cancelled (`pending.rs`), a control driven by name and by click (`press.rs`),
  undo and rollback (`rollback.rs`), the theme
  (`the_theme_switches_by_command_and_says_which_way_it_went`), and one command reached three ways
  (`one_command_leaves_one_document_from_the_bar_the_palette_and_a_caller`) — the bar's tile, the
  palette's row and a driver, compared through `observe.document`: the first body matches field for
  field with the id set aside, and a second body on the same window matches in every **geometric** field
  while its name and placement come from the document's own numbering and its "sit beside the first"
  placement — which is what adding a body does, not what an entry point does. The theme needed a command before it could have a test: it was the one bar control that acted
  through an `on_click` of its own, so no caller could press it by name and nothing could drive it;
  `ui.toggle_theme` now states the mode and the shell applies it, and `the_same_command_gives_the_same_
  outcome_from_every_entry_point` still covers the registry's own equivalence.

- [x] 5.9 Rollback position: `doc.rollback { index }` moves the bar by counting
  the features that stay in the model; `Session::computed_features` is what the
  scene is built from, so the viewport, picking and bounds follow together.
  Rolled-back features stay in the document, in the timeline (dimmed with the
  bar drawn where it sits) and in the undo history. Tests:
  `rolling_back_leaves_the_document_alone`, `the_bar_cannot_go_past_the_end_or_nowhere`,
  `a_new_body_lands_past_the_bar`, `a_rolled_back_body_cannot_stay_selected`,
  `clicking_a_feature_in_the_timeline_moves_the_bar`.
## 6. Verification and reporting

- [x] 6.1 Add `just ui-check` (shell and session tests, token lint, layering check, schema-completeness check) and keep the core checks unchanged; verify a core-only change does not build the shell.
  **Verified**: `just ui-check` is tokens, the type scale, layering and the app's own tests.
- [x] 6.2 Run the manual smoke list at 1280×720 and 3840×2160 on the claimed platform; record the executed build, GPU and compositor. Include one session driven entirely through the driver and one driven entirely by hand.
  **Verified** on Linux/Wayland with a discrete AMD GPU (Vulkan 1.4):
  - **Driver session**: headless `cadio run <plan.json>` deterministic 2-body build + STL/STEP export (`volume = 2119.3805 mm³`) and live `CADIO_AGENT=1` Unix socket session (`278` calls) covering `ui.rebuild_async`, `observe.ui["rebuild"]`, `status:rebuild` / `status:rebuild_stop` (`ui.rebuild_cancel` preserving prior `15253.987 mm³` 4-body baseline), 50-body `view.orbit` / `select.hover_entity`, `view.section`, and `doc.patch` across `1280×720` and `3840×2160` in dark and light themes.
  - **Manual-interaction session**: interactive pointer clicks/drags and keyboard shortcuts across both `3840×2160` and `1280×720` (ribbon tab switches, browser/properties divider resizes `>= 148 px`, viewport orbit drag, `nav:section` / `nav:measure` / `appbar:theme`, `s`/`Escape`/`n`/`Return`/`ctrl-z`, and live pointer click on `status:rebuild_stop`).
- [x] 6.3 Verify the honest-reporting requirement: fixture content is labelled in the running application, and no format, kernel operation or unexecuted platform is reported as supported.
  **Verified, and this round closed the last gap**: the fixture tile is retired, so nothing the
  ribbon offers is unlabelled geometry; the matrix states its four refusals and `observe.report`
  quotes them word for word (`tests/capability_report.rs`), and a level is named `invariant-only`
  wherever nothing external was measured.
- [x] 6.4 Run affected Cargo checks and strict OpenSpec validation; write the capability report separating what the shell does, what it only previews, what the agent surface can do, and what remains unimplemented.
  **Verified**: the report exists in four places and cannot drift from the kernel — the matrix
  (`cadio_kernel::matrix()`), `observe.report` (which quotes it), `docs/architecture.md`'s claim
  table, and `docs/roadmap.md`'s "Where the application stands".

# Design

## Dependency boundaries and architectural invariants

Per `docs/architecture.md` and `just ui-layering`, `cadio-app/src/session/` owns
command contracts, schemas, and document/session state without referencing
`gpui`, `winit`, or `wgpu`, while `cadio-app/src/shell/` owns GPUI widgets,
scroll containers, overlays, and UI-local workflow state. `cadio-model`,
`cadio-kernel`, `cadio-exchange`, and `cadio-viewer` are not modified by Wave 1.

Programmatic and headless entry points (`Registry::call`, `Driver`, `cadio run`,
`cadio mcp`, and the Unix-socket agent channel) keep strict, side-effect-free
command semantics: calling a `doc.*` command directly with missing required
parameters returns `CommandError::InvalidParams` and never opens UI state.

## Registry hygiene and unavailability introspection (`session/command.rs`, `session/builtin.rs`)

- **Unique registrations:** `view.orbit`, `view.pan`, `view.zoom`, and
  `view.named` are consolidated from three registrations each to one
  registration each. `view.named` combines `set_named_view`, camera
  `fit(bounds, viewport)` when scene bounds exist, `CADIO_TRACE_VIEW` trace
  logging, and its four presets (`Front`, `Top`, `Right`, `Iso`). A unit test
  asserts that no command ID appears twice in `builtin()`.
- **Unavailability reasons:** `Command::unavailable_reason(&self, session: &Session) -> Option<&'static str>`
  evaluates selection constraints first (`"select at least one body"`,
  `"select one body"`, `"select a single body"`) and then `Requirement`
  preconditions (`"no feature is being built"`, `"nothing to undo"`,
  `"nothing to redo"`, `"add a body first"`). `Command::available` delegates
  directly to `self.unavailable_reason(session).is_none()` so ribbon tiles,
  app-bar buttons, and palette rows share one source of truth.
- **Array selection detection:** `Command::selection_is_array(&self) -> bool`
  inspects `params_schema()["properties"][selection_param]["type"] == "array"`
  so `doc.delete_features` (`.on_selection("ids").accepts_many()`) receives
  `{ "ids": [...] }` for one or many selected bodies instead of a single string
  under `selected_feature_id()`.
- **Ribbon & requirement alignment:**
  - `doc.fillet`, `doc.shell`, `doc.fit`, and `doc.boolean` require
    `Requirement::Document` so they are disabled with a clear reason on an
    empty document.
  - `ui.toggle_diff` removes `.off_tile()` to appear on `Inspect -> Observe`.
  - Internal/multi-argument or non-tile commands (`system.press`,
    `doc.set_feature`, `doc.preview_body_size`, `doc.rollback`,
    `doc.create_profile`, and `doc.combine`) keep `.off_tile()`.
  - `FourEdgeParams.radius` carries explicit `#[schemars(title = "Radius", range(min = 0.05, max = 50.0))]`.

## Pure schema-driven task fields (`session/params.rs`)

`session/params.rs` derives interactive task card structure directly from
`Command::params_schema()` using pure serde/JSON types:

- `TaskField` (`key`, `label`, `required`, `kind: TaskFieldKind`) represents:
  - `Entity { slot, optional }` for entity reference keys (`id`, `definition`,
    `target`, `tool`, `a`, `b`, `on`; slot 0 for primary targets, slot 1 for
    `b`/`tool`),
  - `EntityList` for `"ids"` arrays,
  - `Number { integer, row: ParamRow }` for `"number"` / `"integer"` (including
    nullable schema unions `["number"|"integer", "null"]`), bound to
    `"ui.task_param"` with `base: json!({ "key": key })` and `value_key: "value"`,
    reading `minimum`/`maximum` from schema or bounded fallbacks (`-500.0..=500.0`
    for coordinates, `-360.0..=360.0` for angles, `0.0..=100.0` for
    `segment`/`index`, `1.0..=100.0` for `quantity`, `0.05..=200.0` otherwise),
  - `Choice { boolean, row: ParamRow }` for `"boolean"` (`["false", "true"]`)
    and closed string vocabularies (`open`, `operation`, `axis`, `plane`, `kind`,
    `unit`, `view.named` `name`, `view.style` `style`, `filter`),
  - `Text { value, is_path, optional }` for remaining string parameters.
- `seed_task_params(&Command, &[Feature], &[String], Option<Vec<usize>>)` seeds
  entity slots from current selection or fallback features, seeds `edges` on
  `doc.fillet` from `selected_edges` when present, sets sensible defaults for
  numeric/boolean/choice fields, and omits optional empty strings/arrays/numbers
  so `Option<T>` deserializes as `None`.
- `task_fields(&Registry, &str, &Value)` returns ordered `TaskField` values for
  the shell to render.
- `set_task_param(&Registry, &str, &mut Value, &str, Value)` coerces edits
  according to the schema (rounding integers, normalizing `"true"`/`"false"` to
  JSON booleans, and removing optional empty strings so `Option<String>` stays
  `None`).

## Declarative `ui.task*` commands and `Shell::call` `TaskState`

Four typed commands are registered in `Group::System` with `.off_tile()` and
closed `#[serde(deny_unknown_fields)]` schemas:

- `ui.task` (`TaskBeginParams { command: String }` -> `TaskInfo { open, command }`)
  checks `ctx.registry.get(&params.command)`, returning
  `CommandError::UnknownCommand` if absent and `Ok(TaskInfo { open: true, command: Some(params.command) })`
  with zero mutation to `Session`.
- `ui.task_param` (`TaskParamParams { key: String, value: AnyJson }` -> `TaskInfo`)
  returns `Ok(TaskInfo { open: true, command: None })` with zero mutation to `Session`.
- `ui.task_commit` (`NoParams` -> `TaskInfo`) and `ui.task_cancel` (`NoParams` -> `TaskInfo`)
  return `Ok(TaskInfo { open: false, command: None })` with zero mutation to `Session`.

`Shell` owns `task: Option<TaskState>` (command id, current JSON `params`,
optional `error`, focused slot/field state). Inside `Shell::call`:

1. Launching a command from a **Ribbon tile** or via **`ui.palette_run`** when
   the command `requires_params()` and is not satisfied solely by
   `selection_param` routes through `ui.task { "command": target }` to open the
   task card seeded by `seed_task_params`, rather than failing with
   `InvalidParams`.
2. Direct calls to `doc.*` (both headless `Registry::call` and explicit
   `Shell::call("doc.shell", ...)` with caller-supplied parameters) bypass
   `TaskState` and preserve existing headless behavior.
3. `ui.task_param` applies `set_task_param` to `Shell.task` and clears stale
   task errors; viewport selection changes update active entity slots and
   `doc.fillet` selected edges while the task card is open.
4. `ui.task_commit` invokes the target command through `Shell::call` with the
   collected `params`. Success closes `Shell.task` (`None`) and records one undo
   step for the target command; refusal (`Err`) **keeps `Shell.task` open** and
   stores the refusal message on `TaskState` so the user can adjust parameters
   and retry.
5. `ui.task_cancel` clears `Shell.task` without modifying the document.
6. `ui.escape` (and the `escape` key path) cancels an open `Shell.task` **before**
   clearing preselect or committed selection, so a user backing out of a task
   keeps their picked target entities.

## GPUI scroll containers, app bar, and property panel fixes (`shell/mod.rs`)

- **Scrollable GPUI containers:** GPUI requires a stable element `.id(...)` for
  stateful scroll containers. Replace `.overflow_hidden()` on dynamic lists and
  strips with `.id(...)` + `.overflow_y_scroll()` on `browser` (`browser-tree`),
  side panes (`text-lines`, `diff-lines`, `bom-lines`, `agent-lines`,
  `design-rows`), and the full-catalogue `picker` entries container (with a
  bounded height so all commands remain reachable), and `.id(...)` +
  `.overflow_x_scroll()` on the `ribbon` tiles strip and `history` timeline chip
  strip (keeping transport controls and summary text pinned outside the strip).
- **App bar & Inspect ribbon:** Replace inert `appbar:settings` (`command = None`)
  with `appbar:palette` bound to `ui.palette`. Ensure `ui.toggle_diff` renders on
  `Inspect -> Observe`.
- **Property panel cleanup:** Remove the duplicate `Bodies`/`Faces`/`Edges`/`Volume`/`Area`
  and refusal-count block rendered inside the single-selection branch of
  `properties()`, and remove the `!chosen` filter hiding capability refusal lines
  when a body is selected so refusals remain observable at all times inside the
  scrollable property body.

# Cad desktop shell

## Purpose

Define the observable Wave 1 desktop shell requirements in `cadio-app` so all
registered commands are uniquely identified, discoverable via the command
palette and ribbon, operable with schema-driven task cards and multi-selection
deletion, and presented in scrollable panes with non-duplicated, honest
property reporting.

## ADDED Requirements

### Requirement: Unique command registration and full-catalogue command palette

Every command in the registry SHALL have a unique identifier, every command
SHALL report its unavailability reason consistently with `available()`, and the
command palette (`ui.palette`) SHALL display the entire registered command
catalogue without a fixed entry cap, showing unavailable commands alongside
their unavailability reason, keyboard shortcut, and group label, and filtering
by label, identifier, or group label.

#### Scenario: No command identifier is registered twice

- **WHEN** the built-in command registry is enumerated
- **THEN** every registered `Command::id` appears at most once
- **AND** for every command and session state, `command.unavailable_reason(&session).is_none()` equals `command.available(&session)`

#### Scenario: Palette shows full catalogue with availability reasons, shortcuts, and groups

- **WHEN** a user opens the command palette (`ui.palette` or `Ctrl+K`) with an empty query
- **THEN** the palette lists all registered commands without stopping at an 8-item cap
- **AND** each command entry displays its label, group label, declared shortcut when present, and—when unavailable—its `unavailable_reason` in a disabled state
- **AND** recent documents, explicit `.cadio` paths, and `.step`/`.stp` import entries remain offered alongside commands

#### Scenario: Palette filters by label, identifier, or group and blocks unavailable runs

- **WHEN** a user types a query matching part of a command's label, identifier, or group label
- **THEN** matching commands remain listed in the scrollable palette list
- **AND** activating an unavailable command does not execute it, does not mutate the document, and surfaces its unavailability reason

### Requirement: Schema-driven parameter task card for interactive commands

Launching a parameterized command whose required parameters are not satisfied
by selection alone from a ribbon tile or the command palette SHALL open a
schema-driven task card in the property panel derived from the command's
parameter schema, while programmatic calls to document commands SHALL remain
headless and Escape SHALL cancel an active task card before clearing selection.

#### Scenario: Ribbon or palette launches a parameterized command into a task card

- **WHEN** a user activates a command requiring parameters (such as `doc.shell`, `doc.fillet`, `doc.fit`, or `doc.boolean`) from its ribbon tile or the command palette
- **THEN** the property panel opens a task card built from `task_fields` over the command's parameter schema (`Entity`, `EntityList`, `Number`, `Choice`, `Text`) and seeded by `seed_task_params` from the current selection and defaults
- **AND** updating fields dispatches `ui.task_param` / `set_task_param`, and committing (`ui.task_commit`) executes the underlying command once as one undoable step and closes the card on success

#### Scenario: Refused task commit keeps the task card open

- **WHEN** the user commits a task card whose parameters are refused by the session or kernel
- **THEN** the task card remains open in the property panel with its current parameter values preserved
- **AND** the refusal reason is visible on the task card so the user can edit values and retry or cancel

#### Scenario: Programmatic calls stay headless and declarative task commands are side-effect-free

- **WHEN** `doc.shell`, `doc.fillet`, or another parameterized command is invoked directly through `Registry::call` (or the driver/MCP/agent channel) without required parameters
- **THEN** it returns `CommandError::InvalidParams` without opening any task card or mutating the document
- **AND** calling `ui.task`, `ui.task_param`, `ui.task_commit`, or `ui.task_cancel` directly through `Registry::call` validates inputs and leaves the document and session state unchanged

#### Scenario: Escape cancels the active task card before clearing selection

- **WHEN** one or more entities are selected and a parameter task card is open
- **THEN** pressing Escape or invoking `ui.escape` cancels the open task card and leaves the entity selection intact
- **AND** pressing Escape a second time clears the preselection or selection as usual

### Requirement: Multi-entity selection deletion from ribbon and shortcut

`doc.delete_features` SHALL bind to the active multi-entity selection (`ids`
array), enabling both its ribbon tile and the `shift-delete` keyboard shortcut
whenever one or more bodies are selected and removing all selected bodies as one
undoable edit.

#### Scenario: Delete multiple selected bodies via ribbon or shortcut

- **WHEN** two or more bodies are selected in the document
- **THEN** `doc.delete_features` is enabled on the ribbon (`toolbar:doc.delete_features`) and via `shift-delete`
- **AND** invoking either deletes all selected bodies in one undo step without leaving stale selection picks

#### Scenario: Delete selection is disabled when nothing is selected

- **WHEN** no body is selected
- **THEN** `doc.delete_features` reports `unavailable_reason` `"select at least one body"`
- **AND** its ribbon tile is published as disabled

### Requirement: Scrollable workspace containers, active palette app-bar control, and inspect compare tile

Overflowing workspace containers SHALL scroll rather than clip their contents,
inert app-bar settings furniture SHALL be replaced by an active palette button,
and `ui.toggle_diff` SHALL appear on the `Inspect` ribbon under `Observe`.

#### Scenario: Browser, side panes, ribbon, timeline strip, and palette scroll when overflowing

- **WHEN** the browser tree, an open side pane (`text`, `diff`, `bom`, `agent`, or `design`), the ribbon tiles strip, the history timeline strip, or the command palette list holds more items than fit the viewport bounds
- **THEN** each container uses a stateful GPUI scroll container along its overflow axis (vertical for tree, side panes, and palette; horizontal for ribbon tiles and history chips) so controls and rows remain reachable without clipping
- **AND** fixed timeline transport controls and summary counters remain visible outside the horizontal chip scroll region

#### Scenario: App bar triggers the palette and Inspect ribbon exposes Compare

- **WHEN** the shell renders the application bar and the `Inspect` ribbon tab
- **THEN** the application bar publishes `appbar:palette` bound to `ui.palette` with no inert `appbar:settings` furniture
- **AND** activating `appbar:palette` opens the command palette
- **AND** the `Inspect` tab's `Observe` group renders `toolbar:ui.toggle_diff` (`Compare`), which toggles the version-comparison side pane

### Requirement: Single property report summary and always-visible capability refusals

The property panel SHALL display the document evaluation summary once and SHALL
keep capability refusal lines visible even when a body is selected, without
claiming unimplemented kernel or viewer capabilities.

#### Scenario: Selecting a body shows one evaluation summary and keeps refusals visible

- **WHEN** a document has kernel capability refusals and one body is selected in the property panel
- **THEN** the `Bodies`, `Faces`, `Edges`, `Volume`, and `Area` document summary block is rendered once rather than duplicated below the parameter rows
- **AND** the capability refusal lines from the document report remain visible in the scrollable property panel alongside the selected body's editable parameters and measurements

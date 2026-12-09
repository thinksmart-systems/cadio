## ADDED Requirements

### Requirement: Unified Right Inspector Dock with segmented Inspector, Rust DSL, and Program tabs

By default (`right_dock_split == false`), the shell SHALL merge `Properties` and `Source` (`text:pane`) into one Right Inspector Dock (`panel:properties`, `split:properties`) with segmented header tabs `[ Inspector | Rust DSL | Program ]` (`inspector:tab:inspector`, `source:mode:rust`, `source:mode:program`), `Copy` (`source:copy_rust`), and `Split` (`inspector:split`), freeing viewport width while preserving existing shell contracts.

#### Scenario: Default startup renders one unified right dock with non-overlapping header tabs

- **WHEN** the desktop shell starts in its default state (`right_dock_split == false`)
- **THEN** a single right dock renders with `inspector:tab:inspector` active, alongside `source:mode:rust`, `source:mode:program`, and `inspector:split` in the dock header without overlap or clipping
- **AND** fixed chrome heights (`112 px` top token sum, `66 px` bottom) remain unchanged

#### Scenario: Switching to Rust DSL or Program inside the unified dock frees viewport width

- **WHEN** the user activates `source:mode:rust` (`ui.source_mode { "mode": "rust" }`) or `source:mode:program` (`ui.source_mode { "mode": "program" }`) while `right_dock_split == false`
- **THEN** `text:pane` renders inside the single right dock (with `source:copy_rust` and completeness badge in Rust DSL mode) rather than mounting a second side panel beside the viewport
- **AND** the 3D viewport retains wider horizontal space than when `Inspector` and `Source` are split side-by-side
- **AND** `text:pane` bounds stay clamped within the viewport height with `source:preview_status` visible during live literal scrubbing

#### Scenario: Preserved refusal card, task card, split handle, and ui.toggle_text contracts

- **WHEN** `ui.toggle_text` toggles code visibility, `split:properties` resizes the right dock, a command refusal surfaces `outcome:refusal_card` / `panel:refusal`, or a parameterized command opens `task:input:*` / `task:commit`
- **THEN** `ui.toggle_text` switches cleanly between `Inspector` and the active code tab in unified mode and `split:properties` continues resizing the right dock
- **AND** active `outcome:refusal_card` / `panel:refusal` and `task:input:*` / `task:commit` controls remain visible and interactive regardless of the active dock tab

### Requirement: Persistent collapsible Metrics strip across Unified Right Inspector Dock tabs

The Unified Right Inspector Dock SHALL display a persistent collapsible read-only `Metrics` strip (`inspector:metrics` with collapse toggle `inspector:metrics_toggle`) showing `Bodies`, `Faces`, `Edges`, `Volume`, and `Area` across all three tabs (`Inspector`, `Rust DSL`, `Program`), updating live during numeric scrubbing without repeating parameter sliders in code tabs.

#### Scenario: Metrics strip persists across tabs and updates live during literal scrubbing

- **WHEN** the user switches between `Inspector`, `Rust DSL`, and `Program` tabs and scrubs a numeric literal (`source:rust:literal:*` or `source:literal:*`)
- **THEN** `inspector:metrics` remains visible at the top of the right dock across all three tabs displaying `Bodies`, `Faces`, `Edges`, `Volume`, and `Area`
- **AND** `Volume` and `Area` inside `inspector:metrics` update live with the scrub preview while parameter sliders stay confined to the `Inspector` tab

#### Scenario: Metrics toggle collapses and expands across tab switches

- **WHEN** the user activates `inspector:metrics_toggle`
- **THEN** the `Metrics` summary body collapses (and expands on a second toggle)
- **AND** the collapsed or expanded state persists when switching between `Inspector`, `Rust DSL`, and `Program`

### Requirement: On-demand Split toggle for side-by-side Inspector and Source

The shell SHALL provide a closed-schema, `.off_tile()`, path-free `ui.right_dock_split` command and `inspector:split` header toggle allowing users to split `Inspector` (`panel:properties`) and `Source` (`text:pane`) side-by-side on demand and merge them back into the unified dock when toggled off.

#### Scenario: Toggling Split expands side-by-side Source and Properties and merges cleanly on toggle off

- **WHEN** the user activates `inspector:split` (`ui.right_dock_split`) from a code tab or `Inspector` tab and later activates `inspector:split` again
- **THEN** enabling split renders `text:pane` beside the 3D viewport alongside `panel:properties` (`split:properties`) on the right, narrowing the 3D viewport accordingly
- **AND** disabling split merges `text:pane` back into the single Unified Right Inspector Dock and restores the wider 3D viewport
- **AND** `ui.right_dock_split` declares `.off_tile()`, `#[serde(deny_unknown_fields)]`, and zero host file-path fields, preserving `the_scoped_commands_are_the_reviewed_ones`

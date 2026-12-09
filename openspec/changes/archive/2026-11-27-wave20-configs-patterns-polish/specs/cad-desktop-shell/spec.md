## ADDED Requirements

### Requirement: Path-free closed-schema doc.mirror, doc.pattern_linear, and doc.pattern_circular commands

The command registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.mirror`, `doc.pattern_linear`, and `doc.pattern_circular`, each committing atomically in one undoable step (`doc.undo` / `doc.redo`) and refusing invalid targets, degenerate planes/axes, or non-positive counts without mutating the document.

#### Scenario: Execute and undo doc.mirror, doc.pattern_linear, and doc.pattern_circular in one step

- **WHEN** `doc.mirror`, `doc.pattern_linear`, or `doc.pattern_circular` is called with valid parameters (and rejected when unknown fields, host paths, or invalid geometry/counts are passed)
- **THEN** `doc.mirror` creates the exact reflected solid via `Body::mirrored` + `fill_pcurves`, `doc.pattern_linear` and `doc.pattern_circular` create placed occurrences counted in BOM with zero duplicate solids, each edit reverts cleanly in one `doc.undo` step and restores on `doc.redo`, and `the_scoped_commands_are_the_reviewed_ones` continues passing

### Requirement: Session configuration commands, observe.configurations, and CONFIGURATIONS pill switcher

The command registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.set_configuration`, `doc.remove_configuration`, `doc.activate_configuration`, and `observe.configurations`, and `panel:properties` SHALL mount a compact `CONFIGURATIONS` pill switcher (`inspector:config:{name}`) directly above `PARAMETERS` without growing fixed top (`112 px`) or bottom (`66 px`) chrome.

#### Scenario: Manage, activate, and switch configurations via commands and inspector:config:{name} pills

- **WHEN** configurations are added via `doc.set_configuration`, inspected via `observe.configurations`, activated via `doc.activate_configuration` or clicking `inspector:config:{name}` above `PARAMETERS`, or removed via `doc.remove_configuration`
- **THEN** activating a configuration updates active parameter overrides and recomputes evaluated 3D geometry/metrics/BOM, changes persist across `.cadio` save/reload (`! config` / `! active_config`), undo/redo restores configuration state cleanly, and `1280×720` / `3840×2160` layout invariants hold

### Requirement: Horizontal scrolling and clean trailing-newline trimming in Rust DSL workbench

`source:rust` and `source:rust:edit` SHALL enable horizontal scrolling with non-wrapping code lines (`overflow_x_scroll` / `whitespace_nowrap`) so long Rust lines are never clipped, and `ui.rust_edit` SHALL trim trailing newline when initializing `rust_edit_buffer` so the initial cursor sits at the end of the last code line rather than a stray blank line.

#### Scenario: Scroll long Rust DSL lines horizontally and start ui.rust_edit cursor on the last code line

- **WHEN** `source:rust` or `source:rust:edit` displays Rust DSL lines exceeding the pane width, or `ui.rust_edit` initializes `rust_edit_buffer` from a trailing-newline source snapshot
- **THEN** code lines stay single-line (`whitespace_nowrap`) inside an `overflow_x_scroll` container without clipping long statements, and `rust_edit_buffer` trims the trailing newline so `rust_cursor` lands at the end of the final code line

### Requirement: Collapsible PROVENANCE section and SELECTED BODY vs LATEST BODY header clarity

`panel:properties` SHALL render `PROVENANCE` as a collapsible section (`provenance_collapsed: bool` defaulting to `true`) toggled via path-free `.off_tile()` `ui.provenance_toggle` and `inspector:provenance_toggle` while keeping a compact `report:refusals` chip and active `report:refusal:{i}` visibility when refusals exist, and SHALL distinguish `SELECTED BODY` from `LATEST BODY` in `report:selected` while preserving the `report:selected` handle.

#### Scenario: Collapse PROVENANCE by default while preserving refusals and distinguish SELECTED BODY vs LATEST BODY

- **WHEN** `panel:properties` renders with `provenance_collapsed == true` (default) or toggled via `ui.provenance_toggle` / `inspector:provenance_toggle`, and when a body is explicitly selected vs. falling back to the latest body with no selection
- **THEN** `PROVENANCE` starts collapsed while keeping a compact `report:refusals` summary chip and active `report:refusal:{i}` visibility whenever refusals are present, toggling `inspector:provenance_toggle` expands/collapses provenance details cleanly, and `report:selected` displays `SELECTED BODY` when a body is selected and `LATEST BODY` when no body is selected

## ADDED Requirements

### Requirement: Reviewed doc.export_pdf and path-free drawing sheet commands

The registry SHALL register closed-schema `#[serde(deny_unknown_fields)]` `doc.export_pdf` (`"format": "path"`, added to the reviewed `scoped_commands` list) alongside path-free `.off_tile()` `doc.set_title_block` and read-only `observe.drawing_sheet`.

#### Scenario: Export PDF, configure title block, observe drawing sheet, and keep scoped_commands reviewed

- **WHEN** `doc.set_title_block`, `observe.drawing_sheet`, and `doc.export_pdf` execute against a valid document
- **THEN** `doc.set_title_block` updates `TitleBlock` metadata, `observe.drawing_sheet` returns deterministic drawing/annotation/title-block data without mutating `Session` or requiring `allow_paths`, `doc.export_pdf` writes a valid `%PDF-1.4` file for allowed paths and refuses disallowed/relative paths or unknown fields, and `scoped_commands` matches the reviewed list (`the_scoped_commands_are_the_reviewed_ones`)

### Requirement: Ribbon File PDF tile preserving fixed chrome and zero IconName

`MODEL_SECTIONS` `File` (`ribbon:section:File`) SHALL render `toolbar:doc.export_pdf` (`PDF`) directly beneath `toolbar:doc.export_svg` (`SVG`) using curated inline SVG `CadioIcon` (zero `IconName`) while preserving `112 px` top and `66 px` bottom chrome.

#### Scenario: Render PDF tile directly beneath SVG in Ribbon File section within fixed chrome

- **WHEN** the desktop shell renders the `Model` ribbon `File` section at `1280×720`, `1440×900`, and `3840×2160`
- **THEN** `toolbar:doc.export_pdf` publishes non-overlapping bounds directly beneath `toolbar:doc.export_svg` inside `ribbon:section:File` with zero `IconName` usage
- **AND** top chrome remains `112 px` (`viewport.y == 122 px`) and bottom chrome remains `66 px` with zero ribbon clipping

### Requirement: Interactive Mirror and Pattern task cards (ui.begin_mirror, ui.begin_pattern) with 1280x720 Ribbon triggers

The registry and desktop shell SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `ui.begin_mirror` (opening `task:mirror` with plane `XY`/`XZ`/`YZ` and `offset`, committing via `doc.mirror`) and `ui.begin_pattern` (opening `task:pattern` with `Linear`/`Circular` toggle, `count`, `spacing`/`angle`, and `axis`, committing via `doc.pattern_linear` or `doc.pattern_circular`), together with Ribbon triggers fitting cleanly within `1280×720` with zero overflow or clipping.

#### Scenario: Launch Mirror and Pattern task cards from Ribbon or commands and fit within 1280x720

- **WHEN** a user invokes `ui.begin_mirror` or `ui.begin_pattern` (or activates their Ribbon tiles at `1280×720`) and commits valid parameters or cancels with `Escape`
- **THEN** `task:mirror` submits `doc.mirror` and `task:pattern` submits `doc.pattern_linear` or `doc.pattern_circular` in one undoable step, `Escape` cancels cleanly without mutating the document, and all `Model` Ribbon sections fit within `1280×720` with zero horizontal overflow, zero clipping, and invariant `112 px` / `66 px` chrome

### Requirement: Inline + Config creation and per-SKU remove controls in CONFIGURATIONS header

`panel:properties` SHALL render an inline `+ Config` (`inspector:config:add`) button and name input in the `CONFIGURATIONS` header wired to `doc.set_configuration` (snapshotting the session's active parameters into the named configuration) and a per-SKU remove control (`inspector:config:remove:{name}`) wired to `doc.remove_configuration`.

#### Scenario: Create and remove SKU configurations inline in the CONFIGURATIONS inspector section

- **WHEN** a user activates `inspector:config:add` in the `CONFIGURATIONS` header, enters a configuration name, submits to snapshot active parameters, and later activates `inspector:config:remove:{name}`
- **THEN** `doc.set_configuration` persists the snapshot as a new `inspector:config:{name}` pill, `doc.remove_configuration` removes that SKU cleanly, empty/invalid names refuse without mutating configurations, and both mutations revert cleanly in one `doc.undo` step

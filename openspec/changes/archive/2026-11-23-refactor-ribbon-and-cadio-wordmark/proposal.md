# Proposal

## Why

Following Wave 3 (3D ViewCube, interactive Sketch HUD, browser actions), live
desktop review exposed two major top-chrome usability and identity gaps in
`cadio-app`:

1. **Disorganized flat Ribbon with redundant tiles and placeholder icons (`shell/mod.rs`, `session/builtin.rs`, `theme.rs`).**
   - `Shell::ribbon` currently dumps every `Group::Document` and `Group::Modify`
     command onto the `Model` tab as a single undifferentiated strip of equal
     low tiles in registration order: `Begin`, `Start cylinder`, `Commit`,
     `Cancel`, `Sketch`, `Open`, `Save`, `Reopen`, `Cylinder`, `Slot`,
     `Revolve`, `Box`, `Occurrence`, `Export STL`, `Export STEP`, `Undo
     document`, `Redo` all sit under one `"Document"` label, even before
     creating geometry or checking selection.
   - Six redundant/duplicate or non-GUI commands still occupy ribbon tiles
     (`doc.union` / `doc.subtract` / `doc.intersect` alongside selection-aware
     `doc.combine_*`; single-target `doc.delete_feature` alongside
     multi-selection `doc.delete_features`; `doc.open` `"Reopen"` alongside
     `ui.picker` `"Open"`; `view.style_next` alongside the 4 explicit style
     presets; and coordinate-only `select.hover` / `select.at` on `View`).
   - Many commands fall through to `IconName::Square`, making unrelated CAD
     tools visually indistinguishable.
   - `View` lacks clickable `select.filter` presets (`All`, `Faces`, `Edges`),
     and `Inspect` omits `ui.toggle_text` (`Source`).
2. **Generic blue square + plain `"Cadio"` header brand (`shell/mod.rs`).**
   - `app_bar` renders a `15px` rounded blue square next to plain text
     `"Cadio"`, lacking a crisp, unmistakable precision-CAD visual identity.

## What Changes

Scope is strictly **`crates/cadio-app/`** (`src/theme.rs`,
`src/session/builtin.rs`, `src/session/command/tests.rs`, `src/shell/brand.rs`,
`src/shell/ribbon.rs`, `src/shell/mod.rs`, and `tests/shell_ux_wave4.rs`),
with **zero edits to `cadio-model`, `cadio-kernel`, `cadio-exchange`,
`cadio-viewer`, `cadio-design`, or `crates/cadio-app/src/gpu.rs`**:

- **Silicon Valley Geometric `C Λ D I O` Wordmark (`shell/brand.rs`, `shell/mod.rs`):**
  - Remove the blue square icon and plain `"Cadio"` text from `app_bar`.
  - Render an upright (`0°`), pure monochrome geometric SVG typographic
    wordmark `CADIO` (`appbar:brand`, `139×28` viewBox rendered at
    `76.0×15.3 px` using `Tokens::app_bar_ink`) inside the `appbar-drag` window
    move region, featuring true circular geometry (`C`, `D`, `O`), a clean
    vertical `I`, and a crossbarless razor-sharp upward arrow `Λ` for `A`.
- **Thorough Ribbon Refactor (`shell/ribbon.rs`, `shell/mod.rs`, `theme.rs`, `session/builtin.rs`):**
  - Upgrade theme chrome heights (`app_bar_height = 32`, `tabs_height = 24`,
    `ribbon_tiles_height = 56`, `tile_width = 48`, `tile_height = 42`,
    `tile_compact_height = 20`) strictly in `theme.rs`, preserving the exact
    `112 px` combined top-chrome height.
  - Reorganize the 3 task tabs (`Model`, `View`, `Inspect`) into declarative
    CAD workflow sections (`Sketch`, `Create`, `Modify`, `Boolean`, `Feature`,
    `Assembly`, `Build`, `File` on `Model`; `Camera`, `Display`, `Selection` on
    `View`; `Panels`, `Diagnostics` on `Inspect`), plus an automatic registry
    sweep so newly registered `on_tile` commands never vanish silently.
  - Introduce a two-tier Hero (`42px` tall vertical icon + label) + Compact
    2-row stacked (`20px + 2px + 20px`) slot layout, active tab `2px` accent
    underline, stateful active highlighting via `is_current()`, and complete
    domain-specific Lucide icon mappings across all ribbon tiles.
  - Mark redundant commands (`doc.union`, `doc.subtract`, `doc.intersect`,
    `doc.delete_feature`, `doc.open`, `view.style_next`, `select.hover`,
    `select.at`) `.off_tile()` without removing them from `Registry` or agent /
    replay execution; tighten verbose `short` labels; add `select.filter`
    presets (`All`, `Faces`, `Edges`); and expose `ui.toggle_text` (`"Source"`)
    on tile.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: typographic sharp-angular `CADIO` wordmark
  (`appbar:brand`), workflow-ordered two-tier desktop Ribbon across `Model`,
  `View`, and `Inspect`, domain-accurate icons, stateful tile/tab indicators,
  `select.filter` presets, and `ui.toggle_text` (`Source`) on `Inspect`.

## Impact

- Modified/added files remain confined to `crates/cadio-app/` plus OpenSpec and
  the change tasks.
- Preserves `docs/architecture.md`, `just ui-layering`, `just ui-tokens`,
  `just ui-type`, `just naming`, existing handle names referenced by Wave 0–3
  tests, and full `program::replay` / agent-socket compatibility.

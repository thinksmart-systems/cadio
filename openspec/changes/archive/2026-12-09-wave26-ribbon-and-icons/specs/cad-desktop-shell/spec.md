# Cad desktop shell

## Purpose

Define the observable Wave 26 desktop shell redesign scoped to `crates/cadio-app/` and
`docs/design/icon-style-guide.md`: App Bar quick-access controls and `Export ▾`
popover, slimmed 5-section `Model` ribbon with `Boolean ▾` split hero button, upgraded
`24 px` Hero / `16 px` Compact ribbon proportions (`126 px` top chrome token sum,
`66 px` bottom chrome invariant), contextual `Sketch` and `Drawing` tabs wired to real
session/shell commands, token-driven multi-tone `64 × 64` independent SVG iconography
cached via `SvgRenderer`, Rich CAD Tooltips, App Bar `Search commands (Ctrl+K)`
capsule, and Dark/Light multi-resolution verification.

## MODIFIED Requirements

### Requirement: Scrollable workspace containers, active palette app-bar control, and inspect compare tile

Overflowing workspace containers SHALL scroll rather than clip their contents,
inert app-bar settings furniture SHALL be replaced by an active
`Search commands (Ctrl+K)` capsule (`appbar:palette` bound to `ui.palette`),
`app_bar` SHALL expose left-side quick-access controls (`Open`, `Save`, `Export ▾`,
`Undo`, `Redo`), and `ui.toggle_diff` SHALL appear on the `Inspect` ribbon.

#### Scenario: Browser, side panes, ribbon, timeline strip, and palette scroll when overflowing

- **WHEN** the browser tree, an open side pane (`text`, `diff`, `bom`, `agent`, or `design`), the ribbon tiles strip, the history timeline strip, or the command palette list holds more items than fit the viewport bounds
- **THEN** each container uses a stateful GPUI scroll container along its overflow axis (vertical for tree, side panes, and palette; horizontal for ribbon tiles and history chips) so controls and rows remain reachable without clipping
- **AND** fixed timeline transport controls and summary counters remain visible outside the horizontal chip scroll region

#### Scenario: App bar triggers the palette and Inspect ribbon exposes Compare

- **WHEN** the shell renders `app_bar` and the `Inspect` ribbon tab
- **THEN** the left cluster after `appbar:brand` publishes `appbar:open` (`ui.picker`), `appbar:save` (`doc.save`), `appbar:export` (toggling `RibbonMenu::Export`), `appbar:undo` (`edit.undo`), and `appbar:redo` (`doc.redo`), with no inert `appbar:settings` furniture
- **AND** the right side publishes `appbar:palette` as a `Search commands (Ctrl+K)` capsule bound to `ui.palette`, and activating `appbar:palette` opens the command palette
- **AND** the `Inspect` tab's `Panels` group renders `toolbar:ui.toggle_diff` (`Compare`), which toggles the version-comparison side pane

### Requirement: Workflow-ordered two-tier CAD Ribbon with curated sections and domain icons

The Ribbon SHALL organize `Model`, `View`, and `Inspect` base tabs (plus contextual
`Sketch` and `Drawing` tabs) into workflow sections rendered with Hero (`48 px` tile,
`24 px` icon) and 2-row Compact (`23 px` tile, `16 px` icon) tiers and independent
`64 × 64` multi-tone icons, while keeping relocated or folded commands executable via
`Registry`, CLI, and `ui.palette`.

#### Scenario: Model tab orders sections by CAD workflow and pairs Hero tiles with flush 2-row Compact columns

- **WHEN** the shell renders the default `Model` tab
- **THEN** sections appear in strict left-to-right workflow order: `Sketch` (`ribbon:section:Sketch`), `Create` (`ribbon:section:Create`), `Modify` (`ribbon:section:Modify`), `Boolean` (`ribbon:section:Boolean`), and `Arrange` (`ribbon:section:Arrange`), with `File` moved to `app_bar` and legacy `Build` removed from the ribbon
- **AND** Hero tiles (`toolbar:sketch.begin`, `toolbar:doc.create_body`, `toolbar:doc.fillet`, `toolbar:doc.boolean`) span `48 px` height with `24 px` icons flush beside `23 px` Compact 2-row stacked columns with `16 px` icons (`(doc.create_cylinder, doc.create_slot)`, `(doc.revolve, doc.sweep)`, `(ui.begin_loft, doc.create_datum_plane)`, `(ui.begin_chamfer, ui.begin_draft)`, `(doc.shell, ui.begin_push_pull)`, `(doc.cut_hole, doc.union_rod)`, and `Arrange` stacks `(ui.begin_mirror, ui.begin_pattern)`, `(doc.occurrence, doc.fit)`, `(doc.set_suppressed, doc.delete_features)`)
- **AND** `Boolean` exposes split Hero `toolbar:doc.boolean` plus `toolbar:dropdown:boolean` (`▾`), toggling `RibbonMenu::Boolean` (`toolbar:doc.combine_union`, `toolbar:doc.combine_removal`, `toolbar:doc.combine_intersection`, `toolbar:doc.cut`)
- **AND** relocated/omitted commands (`doc.begin_body`, `doc.begin_cylinder`, `doc.commit_body`, `doc.cancel_body`, `doc.export_*`, `doc.combine_*`, `doc.cut`, `doc.open`, `doc.delete_feature`) remain registered and executable via `Shell::call`, Command Palette, and document replay without being re-injected as fallback sections by `collect_overflow_items`

#### Scenario: View and Inspect tabs expose selection filter presets and Source panel toggle

- **WHEN** a user clicks or invokes `system.press` on `ribbon:tab:View` or `ribbon:tab:Inspect` (backed by closed-schema `.off_tile()` `ui.tab`)
- **THEN** `View` renders `ribbon:section:Orient` ("Camera"), `ribbon:section:Display` (including `shaded_edges`, `shaded`, `wireframe`, `see_through`, `view.toggle_grid`, omitting redundant `view.style_next`), `ribbon:section:Selection` (`toolbar:select.filter:both`, `toolbar:select.filter:faces`, `toolbar:select.filter:edges`, `toolbar:select.clear`, `toolbar:select.box_mode`, `toolbar:ui.escape`), and `ribbon:section:Drawing` (`toolbar:ui.drawing_view`)
- **AND** `Inspect` renders `ribbon:section:Panels` (`toolbar:ui.toggle_measure`, `toolbar:ui.toggle_bom`, `toolbar:ui.toggle_diff`, `toolbar:ui.toggle_text`, `toolbar:ui.toggle_agent`) and `ribbon:section:Diagnostics`, highlighting active panels, views, display styles, grid, sketch mode, and selection filters with `Tokens::accent_soft`/`Tokens::accent_ink`

### Requirement: Ribbon File group 3MF, DXF, and SVG controls preserving chrome and zero IconName

Export controls (`doc.export_step`, `doc.export_stl`, `doc.export_3mf`,
`doc.export_dxf`, `doc.export_svg`, and `doc.export_pdf`) SHALL be hosted inside the
App Bar `Export ▾` popover (`appbar:export` -> `RibbonMenu::Export`) backed by
independent `CadioIcon` entries with zero `IconName` usage, rendering above all panes in
the top overlay layer and preserving `126 px` top token sum and `66 px` bottom chrome.

#### Scenario: Render File export controls within fixed shell chrome across resolutions

- **WHEN** the user activates `appbar:export` at `1280×720`, `1440×900`, or `3840×2160` in dark or light theme
- **THEN** `RibbonMenu::Export` renders unclipped in `Shell::render`'s top overlay layer exposing `toolbar:doc.export_step`, `toolbar:doc.export_stl`, `toolbar:doc.export_3mf`, `toolbar:doc.export_dxf`, `toolbar:doc.export_svg`, and `toolbar:doc.export_pdf` with zero `IconName` usage
- **AND** activating an export row dispatches the command and closes the popover, pressing `Escape` or clicking outside dismisses it cleanly, and top chrome (`126 px` token sum, `viewport.y == 136 px`) and bottom chrome (`66 px`) remain invariant

### Requirement: Ribbon File PDF tile preserving fixed chrome and zero IconName

`toolbar:doc.export_pdf` (`PDF`) SHALL appear inside `RibbonMenu::Export` (reachable
from `appbar:export`) and inside the contextual `Drawing` ribbon tab's `Export`
section using a independent `CadioIcon` with zero `IconName` usage while preserving
`126 px` top token sum and `66 px` bottom chrome.

#### Scenario: Render PDF tile directly beneath SVG in Ribbon File section within fixed chrome

- **WHEN** the desktop shell opens `RibbonMenu::Export` via `appbar:export` or opens `Drawing` via `ui.drawing_view` at `1280×720`, `1440×900`, or `3840×2160`
- **THEN** `toolbar:doc.export_pdf` publishes non-overlapping bounds alongside `toolbar:doc.export_svg` with zero `IconName` usage
- **AND** top chrome remains `126 px` token sum (`viewport.y == 136 px`) and bottom chrome remains `66 px` with zero ribbon clipping

### Requirement: Multi-resolution layout invariants across 1280x720, 1440x900, and 3840x2160 in dark and light themes

Across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) window
configurations in both dark and light themes, the desktop shell SHALL preserve
fixed top (`126 px` token sum: `32 px` App Bar + `26 px` Tabs + `68 px` Ribbon) and
bottom (`66 px`) chrome heights, zero horizontal overflow on the `Model` tab at
`1280×720`, zero ribbon clipping or collapsed docks (`>= 148 px`), a usable viewport
(`height > 400 px`), non-overlapping status bar segments, and zero pairwise overlap
across active viewport HUD overlays.

#### Scenario: Chrome, docks, ribbon, viewport, and HUD overlays remain legible and non-overlapping across 1280x720, 1440x900, and 3840x2160

- **WHEN** the desktop shell renders at `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`, `1920×1080` logical at `scale = 2.0`) in both dark and light themes across `Model`, `View`, `Inspect`, and contextual `Sketch`/`Drawing` tabs with active viewport HUD bars
- **THEN** top token heights remain `126 px` (`viewport.y == 136 px`), bottom chrome remains `66 px` (`history` `38 px` + `status_bar` `28 px`), `Model` tab fits inside `1280 px` width with zero horizontal overflow, `card:browser.width >= 148 px` and `panel:properties.width >= 148 px`, `viewport.height > 400 px`, ribbon sections fit vertically without clipping (`<= 68 px`), status bar handles stay left-to-right non-overlapping, and visible viewport HUD overlays have zero pairwise bounding-box overlap

## ADDED Requirements

### Requirement: Contextual Sketch and Drawing ribbon tabs backed by wired session actions

When sketch mode (`shell.sketch.is_some()`) or 2D drawing view
(`shell.drawing_view_open`) is active, the Ribbon tab bar SHALL surface a
highlighted contextual `Sketch` (`ribbon:tab:Sketch`) or `Drawing`
(`ribbon:tab:Drawing`) tab, auto-activate it on mode entry, restore the prior base
tab upon exit, and populate it exclusively with real wired sketch or drawing actions.

#### Scenario: Entering and exiting Sketch or Drawing mode activates and restores contextual tabs cleanly

- **WHEN** a user enters sketch mode (`sketch.begin`, `sketch.rounded`, or `sketch.edit`) or toggles `ui.drawing_view` from any base tab (`Model`, `View`, or `Inspect`), activates contextual tiles, and subsequently exits via `sketch.close`/`sketch.cancel` or closing `ui.drawing_view`
- **THEN** the corresponding contextual tab (`ribbon:tab:Sketch` or `ribbon:tab:Drawing`) appears with accent highlight and becomes active immediately on entry
- **AND** every tile on `Sketch` dispatches wired sketch tools, constraints, construction/offset/projection/snap, undo, or close/cancel (`0` unbacked placeholder tiles), and every tile on `Drawing` dispatches wired `Fit`, `Zoom In`, `Zoom Out`, `Section`, `PDF`, `DXF`, `SVG`, or `Close 2D` actions
- **AND** exiting the mode removes the contextual tab and restores the previously active base tab

### Requirement: Independent 64x64 multi-tone SVG icon pipeline driven by theme Tokens and SvgRenderer cache

Domain icons SHALL conform to `docs/design/icon-style-guide.md` (`viewBox="0 0 64 64"`,
zero color literals outside `theme.rs`) and SHALL render through a `theme::Tokens`-resolved
`SvgRenderer` cache (`(CadioIcon, theme_dark, pixel_size)` -> `RenderImage`), while
App Bar and navigation chrome icons retain monochrome `currentColor` tinting.

#### Scenario: Core and full 64x64 multi-tone icons resolve tokens and rasterize in Dark and Light themes

- **WHEN** `just ui-tokens`, `just naming`, and icon catalog rasterization checks run across `CadioIcon::ALL` (including all `34+` P1 core icons and P2 `View`/`Inspect` completions) at `24 × 24` (`48 × 48` @2×) and `16 × 16` (`32 × 32` @2×) in both Dark and Light palettes
- **THEN** every SVG template outside `theme.rs` contains zero `#rrggbb`, `rgb(`, or `rgba(` literals and zero `IconName` references
- **AND** every multi-tone `CadioIcon` declares `viewBox="0 0 64 64"`, resolves semantic placeholders cleanly through `theme::Tokens`, parses and rasterizes via `SvgRenderer::parse_svg` and `render_parsed` to non-empty `RenderImage` buffers in both Dark and Light themes, and reuses cached entries without re-parsing unchanged `(icon, theme_dark, size)` keys

### Requirement: Rich non-clipping CAD tooltips for ribbon tiles and app-bar commands

Hovering a ribbon tile, split-button dropdown caret, or App Bar command button SHALL
present a rich floating CAD tooltip in `Shell::render`'s top overlay layer showing
command label, declared keyboard shortcut badge when present, concise command summary,
and `unavailable_reason` when disabled, dismissing cleanly on pointer exit, click,
`Escape`, or popover activation.

#### Scenario: Hovering enabled and disabled ribbon tiles renders rich CAD tooltips without clipping

- **WHEN** the user hovers an enabled ribbon tile with a keyboard shortcut (such as `sketch.begin`) or a disabled tile requiring selection (such as `doc.fillet` with no body selected), and then moves the pointer away or opens a popover
- **THEN** the floating tooltip overlay renders unclipped inside window bounds showing the command's label, shortcut badge or `unavailable_reason`, and concise description using strictly `Tokens` colors and typography (`just ui-tokens`, `just ui-type`)
- **AND** leaving the tile, clicking it, pressing `Escape`, or opening `RibbonMenu` / `ui.palette` dismisses the tooltip cleanly

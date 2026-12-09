# Change: Wave 26 Ribbon Redesign & Multi-Tone CAD Icons

## Why

Through Wave 25, Cadio's desktop shell accumulated 8 dense sections on the `Model`
ribbon tab (including `File` export buttons, legacy `Build` draft controls, and
4 separate Boolean variant tiles) packed into a `56 px` ribbon strip (`42 px` Hero /
`20 px` Compact tiles) with `16 × 16` monochrome `currentColor` icons. Meanwhile,
interactive sketching (`sketch:bar`) and 2D drawing inspection (`drawing_view`)
exposed controls only inside floating viewport toolbars rather than contextual ribbon
tabs, tiles lacked rich command/shortcut/disabled-reason tooltips, and the command
palette was tucked behind a bare magnifying-glass icon instead of a discoverable
search capsule.

Redesigning the ribbon and iconography across three coordinated stages (`P0 -> P1 -> P2`)
gives Cadio a spacious, professional, independent CAD workspace while keeping every
registered command callable headlessly via the registry, CLI, and command palette:

1. **Stage P0 — Ribbon Slimming, App Bar Quick Access, Dropdowns & Contextual Tabs**:
   Move document/export/undo actions to an App Bar quick-access cluster (`Open`, `Save`,
   `Export ▾`), fold Boolean variants behind a split Hero button (`Boolean ▾`), remove
   the redundant `Build` ribbon section (keeping commands in the registry/palette),
   upgrade ribbon proportions (`26 px` tabs, `68 px` tiles strip, `54 × 48 px` Hero
   with `24 px` icon, `23 px` Compact with `16 px` icon), and surface contextual
   `Sketch` and `Drawing` ribbon tabs backed strictly by real wired actions.
2. **Stage P1 — Token-Driven Multi-Tone `SvgRenderer` Cache Pipeline & 34+ Core `64×64` Icons**:
   Replace single-color `16×16` icons for core modeling, datum, sketch, and document
   commands with independent `64 × 64` multi-tone SVG masters authored to
   [`docs/design/icon-style-guide.md`](../../../../docs/design/icon-style-guide.md),
   using semantic placeholders resolved solely by `theme::Tokens` and cached as
   `RenderImage` entries via `gpui_kit::SvgRenderer`.
3. **Stage P2 — Rich CAD Tooltips, App Bar Search Capsule, Remaining View/Inspect Icons & Contact-Sheet QA**:
   Add floating non-clipping CAD tooltips (label, shortcut, description/params,
   unavailable reason), upgrade `appbar:palette` to a `Search commands (Ctrl+K)`
   capsule, complete `64 × 64` multi-tone coverage for `View` and `Inspect` tabs, and
   verify Dark/Light icon contact sheets and `1280×720`–`3840×2160` layout invariants.

## What Changes

- **Stage P0 (Ribbon, App Bar Quick Access, Popovers & Contextual Tabs)**:
  - **App Bar Quick Access (`crates/cadio-app/src/shell/mod.rs`)**: Mount `Open`
    (`appbar:open` -> `ui.picker`), `Save` (`appbar:save` -> `doc.save`), `Export ▾`
    (`appbar:export` -> toggles `RibbonMenu::Export`), divider, `Undo` (`appbar:undo`
    -> `edit.undo`), and `Redo` (`appbar:redo` -> `doc.redo`) after `appbar:brand`.
    Render `RibbonMenu::Export` (`STEP`, `STL`, `3MF`, `DXF`, `SVG`, `PDF`) and
    `RibbonMenu::Boolean` (`Combine Union`, `Combine Removal`, `Combine Intersection`,
    `Cut`) in `Shell::render`'s top overlay layer so popovers never clip under the
    ribbon's `overflow_hidden()`, closing on selection, `Escape`, or backdrop click.
  - **Slimmed `Model` Tab (`crates/cadio-app/src/shell/ribbon.rs`)**: Remove `File`
    and legacy `Build` sections (marking omitted `File`/`Build`/folded `Boolean`
    commands as placed in `collect_overflow_items` so fallback logic never re-injects
    them while preserving 100% registry/CLI/palette availability). Organize `Model` into
    five workflow sections: `Sketch`, `Create`, `Modify`, `Boolean` (split Hero +
    `toolbar:dropdown:boolean` caret), and `Arrange` (`Mirror`/`Pattern`,
    `Occurrence`/`Fit`, `Suppress`/`Delete`).
  - **Tier Metrics (`crates/cadio-app/src/theme.rs`, `ribbon.rs`)**: Update
    `TABS_HEIGHT = 26.`, `RIBBON_HEIGHT = 68.`, `TILE_WIDTH = 54.`,
    `TILE_HEIGHT = 48.`, `TILE_COMPACT_HEIGHT = 23.`, Hero icons `24 px`, Compact icons
    `16 px`, section padding `6 px`, section gap `4 px`, and tile gap `4 px` (top token
    height sum `126 px`, `viewport.y == 136 px`; bottom chrome remains `66 px`), with
    zero horizontal overflow at `1280×720`.
  - **Contextual Tabs (`Sketch`, `Drawing`)**: Keep base tabs `["Model", "View",
    "Inspect"]`; dynamically surface highlighted `ribbon:tab:Sketch` when
    `shell.sketch.is_some()` and `ribbon:tab:Drawing` when `shell.drawing_view_open`,
    auto-activating on mode entry and restoring the previous tab on exit, populated
    exclusively with real wired sketch/drawing actions.
- **Stage P1 (Token-Driven Multi-Tone Icon Pipeline & 34+ Core `64×64` Masters)**:
  - Add semantic icon palette fields and placeholder substitution helpers exclusively in
    `crates/cadio-app/src/theme.rs` (zero `#rrggbb` or `rgb(` literals outside
    `theme.rs`).
  - Introduce a `SvgRenderer`-backed `RenderImage` cache keyed by `(CadioIcon,
    theme_dark, pixel_size)` in `crates/cadio-app/src/shell/icons.rs` rendered via
    `gpui_kit::img(...)` for multi-tone icons, while preserving monochrome
    `currentColor` `Icon` rendering for Category 5 App Bar/Navigation chrome.
  - Author `34+` independent `viewBox="0 0 64 64"` multi-tone SVG icons covering all
    `Model` sections, `Export ▾` formats, and core `Sketch`/`Drawing` contextual tools.
- **Stage P2 (Rich CAD Tooltips, Search Capsule, Remaining View/Inspect Icons & Contact Sheets)**:
  - Add floating hover tooltips in `Shell::render` overlay layer displaying command
    label, shortcut badge, description, and `unavailable_reason`.
  - Upgrade `appbar:palette` into a `Search commands (Ctrl+K)` capsule in the App Bar.
  - Author remaining `64 × 64` multi-tone icons for `View` (`Orient`, `Display`,
    `Material`, `Selection`, `Drawing`) and `Inspect` (`Measure`, `BOM`, `Compare`,
    `Source`, `Agent`, `Diagnostics`) tabs.
  - Verify Dark & Light rasterized contact sheets (`24 px` and `16 px`) and multi-res
    (`1280×720`, `1440×900`, `3840×2160`) shell layout invariants.

## Impact

- Affected spec: `cad-desktop-shell` (only `crates/cadio-app/` and
  `docs/design/icon-style-guide.md`; `cadio-model`, `cadio-kernel`, `cadio-exchange`,
  `cadio-viewer`, `cadio-design`, `cadio-architecture`, and `scoped_commands` remain
  unchanged).
- Chrome metrics change deliberately in `theme.rs`: top token sum shifts from `112 px`
  (`32 + 24 + 56`) to `126 px` (`32 + 26 + 68`, `viewport.y == 136 px`) to house `24 px`
  Hero / `16 px` Compact two-tier tiles cleanly; bottom chrome remains `66 px` (`38 + 28`).
- Authorship compliance: all `64 × 64` semantic SVG masters, style rules, and tests are
  independently authored in-tree under `docs/provenance.md`; `16 × 16` monochrome chrome
  outlines are MIT-licensed IconMCP glyphs documented in `THIRD-PARTY-NOTICES.md`.

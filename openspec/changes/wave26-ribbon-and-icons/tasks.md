# Tasks

## P0. Ribbon Slimming, App Bar Quick Access, Dropdowns & Contextual Tabs

- [ ] P0.1 Update ribbon & tile metrics in `crates/cadio-app/src/theme.rs` (`TABS_HEIGHT = 26.`, `RIBBON_HEIGHT = 68.`, `TILE_WIDTH = 54.`, `TILE_HEIGHT = 48.`, `TILE_COMPACT_HEIGHT = 23.`) preserving `66 px` bottom chrome and `just ui-tokens` / `just ui-type`.
- [ ] P0.2 Add App Bar quick-access cluster (`appbar:open`, `appbar:save`, `appbar:export` -> `RibbonMenu::Export`, divider, `appbar:undo`, `appbar:redo`) in `crates/cadio-app/src/shell/mod.rs`, rendering `RibbonMenu::{Export, Boolean}` in `Shell::render`'s top overlay layer with `Escape` and backdrop dismissal.
- [ ] P0.3 Slim `MODEL_SECTIONS` in `crates/cadio-app/src/shell/ribbon.rs` to `Sketch`, `Create`, `Modify`, `Boolean` (split Hero + `toolbar:dropdown:boolean`), and `Arrange` (`24 px` Hero / `16 px` Compact icons, `6 px` section padding, `4 px` section/tile gaps), marking relocated `File`, legacy `Build`, and folded `Boolean` commands as placed in `collect_overflow_items` while keeping them executable via registry/CLI/palette.
- [ ] P0.4 Add contextual `Sketch` (`ribbon:tab:Sketch`) and `Drawing` (`ribbon:tab:Drawing`) ribbon tabs that appear when `shell.sketch.is_some()` or `shell.drawing_view_open`, auto-activate on mode entry, restore the prior base tab on exit, and expose strictly wired sketch/drawing actions.
- [ ] P0.5 Update existing shell layout/ribbon tests and add P0 integration tests covering `appbar:export`, `toolbar:dropdown:boolean`, `1280×720` zero horizontal overflow, contextual `Sketch`/`Drawing` tabs, and `126 px` top / `66 px` bottom chrome invariants.

## P1. Token-Driven Multi-Tone `SvgRenderer` Pipeline & 34+ Core `64×64` Icons

- [ ] P1.1 Define Dark/Light semantic icon palette fields (`IconPalette` / `resolve_icon_svg`) in `crates/cadio-app/src/theme.rs` with zero color literals outside `theme.rs`.
- [ ] P1.2 Implement a `(CadioIcon, theme_dark, pixel_size)`-keyed `SvgRenderer` -> `Arc<RenderImage>` cache in `crates/cadio-app/src/shell/icons.rs` rendered via `gpui_kit::img` for Categories 1–4 while keeping Category 5 App Bar/Navigation chrome on monochrome `currentColor` `Icon`.
- [ ] P1.3 Author `34+` independent `viewBox="0 0 64 64"` multi-tone SVG icons per `docs/design/icon-style-guide.md` covering all `Model` sections, `Export ▾` formats, and core `Sketch`/`Drawing` contextual tiles, plus unit tests validating zero hex/RGB literals and `SvgRenderer` rasterization at `24×24` and `16×16` (`1×` and `2×`) in Dark and Light themes.

## P2. Rich CAD Tooltips, Search Capsule, View/Inspect Icons & Contact Sheets

- [ ] P2.1 Add floating non-clipping Rich CAD Tooltips in `Shell::render` top overlay layer displaying command label, shortcut badge, summary, and `unavailable_reason` on hover with deterministic dismissal.
- [ ] P2.2 Upgrade `appbar:palette` in `crates/cadio-app/src/shell/mod.rs` to a `Search commands (Ctrl+K)` capsule preserving `1280×720` zero overflow and App Bar layout invariants.
- [ ] P2.3 Upgrade remaining `View`, `Inspect`, Browser, and `Sketch` icons in `crates/cadio-app/src/shell/icons.rs` to independent `64 × 64` multi-tone masters matching `docs/design/icon-style-guide.md`.
- [ ] P2.4 Add Dark/Light contact-sheet verification tests across all `CadioIcon` variants (`24 px` and `16 px`), run `just ui-check && just fmt-check && just clippy && just naming && just spec-check`, and confirm `1280×720`, `1440×900`, and `3840×2160` layout invariants across all 5 tabs.

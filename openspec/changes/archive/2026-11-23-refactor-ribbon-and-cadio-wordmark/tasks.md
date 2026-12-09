# Tasks

Work is coordinated via two local Markdown tickets under
the change tasks. Scope is strictly `crates/cadio-app/`,
leaving all core crates and `crates/cadio-app/src/gpu.rs` untouched.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/refactor-ribbon-and-cadio-wordmark/`.
- [x] 1.2 Author the change specification and task checklist and validate with `just spec-check`.

## 2. Issue 01 — Brand Wordmark & Theme Tokens (`theme.rs`, `shell/brand.rs`, `shell/mod.rs`)

- [x] 2.1 Update chrome tokens in `crates/cadio-app/src/theme.rs` (`APP_BAR_HEIGHT = 32.`, `TABS_HEIGHT = 24.`, `RIBBON_HEIGHT = 56.`, `TILE_WIDTH = 48.`, `TILE_HEIGHT = 42.`, `TILE_COMPACT_HEIGHT = 20.`, plus `tile_compact_height: f32`).
- [x] 2.2 Implement pure monochrome Silicon Valley geometric `C Λ D I O` SVG wordmark (crossbarless arrow `A`) in `crates/cadio-app/src/shell/brand.rs` (`appbar:brand`, SVG + aspect unit test) and replace the blue square + `"Cadio"` text in `Shell::app_bar` (`crates/cadio-app/src/shell/mod.rs`).

## 3. Issue 02 — Session Cleanup & Workflow-Ordered Ribbon (`session/builtin.rs`, `shell/ribbon.rs`, `shell/mod.rs`, `tests/shell_ux_wave4.rs`)

- [x] 3.1 Write failing unit tests in `crates/cadio-app/src/session/command/tests.rs`, clean up duplicate `.off_tile()` commands (`doc.union`, `doc.subtract`, `doc.intersect`, `doc.delete_feature`, `doc.open`, `view.style_next`, `select.hover`, `select.at`), tighten verbose `short` labels, add `select.filter` presets (`All`, `Faces`, `Edges`), expose `ui.toggle_text` (`"Source"`) on tile, and register closed-schema `.off_tile()` `ui.tab` in `crates/cadio-app/src/session/builtin.rs`.
- [x] 3.2 Implement `crates/cadio-app/src/shell/ribbon.rs` with workflow-ordered `Model`/`View`/`Inspect` sections, two-tier Hero (`42px`) + 2-row Compact (`20px`) stacked slots, registry overflow sweep, accent underline tabs bound through `ui.tab`, complete Lucide icon mappings, and wire into `Shell::ribbon` / `Shell::is_current` in `crates/cadio-app/src/shell/mod.rs`.
- [x] 3.3 Write headless GPUI integration tests in `crates/cadio-app/tests/shell_ux_wave4.rs` verifying `appbar:brand`, workflow section ordering, Hero vs Compact geometry, duplicate omission + programmatic availability, `select.filter` presets on `View`, and `ui.toggle_text` on `Inspect`.

## 4. Verification & Live Visual QA

- [x] 4.1 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `just clippy`, `cadio-app` full suite, and `cadio-viewer` full suite.
- [x] 4.2 Rebuild debug `cadio`, relaunch `CADIO_AGENT=1`, capture 5 dark/light screenshots (including cropped wordmark/ribbon detail) across `Model`/`View`/`Inspect` tabs, and visually inspect before final sign-off.

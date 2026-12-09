# Tasks

Scope is strictly
`crates/cadio-app/src/shell/mod.rs` and `crates/cadio-app/tests/shell_ux_wave5.rs`,
with zero chrome height changes (`32+24+56` top, `38+28` bottom) and zero edits
to core crates or `gpu.rs`.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/polish-browser-properties-and-status-chrome/`.
- [x] 1.2 Author the change tasks and validate with `just spec-check`.

## 2. Browser, Properties, History & Status Bar Polish (`shell/mod.rs`, `tests/shell_ux_wave5.rs`)

- [x] 2.1 Add shared `feature_glyph` + `feature_kind_label` helpers and polish `Shell::browser()` (guide rails, `24px` rows, left active indicator bar, clean names, placement inside nested `tree:detail:{id}`).
- [x] 2.2 Remove stray `flex_1` spacer below `properties-body`, polish `Shell::properties()` (compact metadata header, 3-up metric strips, `TRANSFORM` subheader before `x` keeping `param:roll -> report:selected` `< 20 px`, quiet diagnostics box, side-by-side footer buttons) and refine `Shell::param_row()` sliders.
- [x] 2.3 Polish `Shell::history()` (`start < back < forward < finish` segmented pill, feature glyphs + IDs, tactile rollback cap, `{computed}/{total}` badge) and `Shell::status_bar()` (vertical hairlines, deduplicated concise chips, interactive `status:filter` pill).
- [x] 2.4 Write integration tests in `crates/cadio-app/tests/shell_ux_wave5.rs` covering unclipped properties + side-by-side footer, browser row heights & nested detail selection, history transport order, and non-overlapping status bar segments.

## 3. Full Verification & Live Visual QA

- [x] 3.1 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `just clippy`, full `cadio-app` suite, and `cadio-viewer` suite.
- [x] 3.2 Rebuild debug `cadio`, relaunch `CADIO_AGENT=1`, capture Wave 5 dark/light/tabs/close-up screenshots (including Silicon Valley `C Λ D I O` SVG wordmark and polished Browser/Properties/History/Status Bar), and inspect visually.

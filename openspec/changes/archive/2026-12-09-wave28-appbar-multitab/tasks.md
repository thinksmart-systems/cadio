# Tasks

## 1. Multi-Document Tab State & Lifecycle (`crates/cadio-app/src/shell/tabs.rs`, `overlays.rs`)

- [ ] 1.1 Define `DocumentTabSlot`, `doc_tabs`, `active_doc_tab`, and `next_doc_tab_id` in `crates/cadio-app/src/shell/tabs.rs` and `Shell`, parking/restoring per-tab `Session`, camera/fit state, source/DSL buffers, active `Sketch`, active `RibbonTab`, and side-pane flags while clearing transient overlays cleanly.
- [ ] 1.2 Implement `new_document_tab()`, `switch_document_tab(idx)`, `open_document_in_tab(path)` (canonical-path deduplication + untouched empty-tab reuse), and `close_document_tab(idx, discard)` (dirty-tab `confirm_bar` guard, neighbor activation, and sole-tab reset).
- [ ] 1.3 Wire Start Surface gallery clicks (`start:gallery:*`), recent document rows (`start:recent:*`), and document picker selections to `open_document_in_tab` while keeping direct `doc.open` backward-compatible with `confirm_bar`.

## 2. Single-Row App Bar Simplification & Tab Strip (`crates/cadio-app/src/shell/mod.rs`, `icons.rs`)

- [ ] 2.1 Add `CadioIcon::Plus` (independent SVG) in `crates/cadio-app/src/shell/icons.rs`.
- [ ] 2.2 Convert `appbar:open`, `appbar:save` (with dirty visual cue), and `appbar:export` (compact icon + `ChevronDown`, no `"Export"` label) to icon-only Quick Access controls with Rich CAD Tooltips on hover, and remove `appbar:source` (`● kernel document`) completely from the App Bar.
- [ ] 2.3 Replace the `appbar:document` single-document dropdown chevron in the App Bar with the single-row Multi-Document Tab Strip (`appbar:tab:<idx>`, `appbar:tab:close:<idx>` with `stop_propagation()`, and `appbar:new_tab` `+` button), keeping `ui.switcher` (`Ctrl+Shift+O`) working and keeping `5+` tabs within `1280×720` and `2560×1440` Dark/Light without clipping `appbar:theme` or `appbar:palette` (`just ui-tokens`, `just ui-type`, `just ui-layering`).

## 3. Typed Tab Commands, Contracts & Docs Sync (`session/builtin.rs`, `agent/`, `docs/`)

- [ ] 3.1 Register closed-schema `.off_tile()` `ui.new_tab`, `ui.switch_tab`, `ui.close_tab`, `ui.open_tab`, and read-only `observe.tabs` in `crates/cadio-app/src/session/builtin.rs` and dispatch them in `Shell::call()`.
- [ ] 3.2 Add complete contract entries for all five commands in `crates/cadio-app/tests/agent/command_contract_matrix.rs` (schema validation, valid call, Undo/N-A class, invalid/out-of-range zero-partial-mutation).
- [ ] 3.3 Sync exact live registry command counts across `docs/agent-workflow.md`, `docs/roadmap.md`, and `skills/cadio/SKILL.md`.

## 4. UI Integration Tests & Verification (`crates/cadio-app/tests/ui_ux/`)

- [ ] 4.1 Add `crates/cadio-app/tests/ui_ux/appbar_tabs.rs` (wired in `crates/cadio-app/tests/ui_ux/main.rs`) covering icon-only Quick Access tooltips and absence of `appbar:source`, `appbar:new_tab`, independent per-tab geometry/undo/selection across multi-tab gallery models, canonical path deduplication, clean vs. dirty tab close (`confirm_bar`), and 5-tab `1280×720` / `2560×1440` Dark & Light non-overlap invariants.
- [ ] 4.2 Update affected App Bar assertions in `shell_handles.rs`, `shell_ux_wave4.rs`, `wave26_ribbon_and_icons.rs`, `wave26_ribbon_p0.rs`, `click_parity.rs`, and `layout.rs` (preserving the [historical named-control check](../../../../docs/evidence/historical-shell-tests.md#test-definitions)), and verify `just test-layout`, `just fmt-check`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `cargo clippy -p cadio-app --all-targets --offline --locked -- -D warnings`, `just test-ui`, `just test-agent`, `just agent-demo`, `just spec-check`, and `scripts/agent-e2e-audit.py`.

# Change: Wave 28 App Bar Simplification & Single-Row Multi-Document Tabs

## Why

Through Wave 26–27, Cadio's App Bar retained three sources of chrome clutter and
single-document friction:

1. Text-labeled Quick Access controls (`Open`, `Save`, `Export ▾`) consumed
   horizontal App Bar budget that belongs to open documents.
2. An internal `appbar:source` (`● kernel document`) status pill rendered a
   warning-colored dot in the top-right App Bar during normal modeling sessions,
   duplicating `status:source` telemetry already shown in the bottom Status Bar.
3. The App Bar's `appbar:document` (`enclosure* ▾`) button exposed only a single
   active document behind a dropdown menu, forcing every document switch to
   replace the active session or prompt to discard unsaved edits rather than
   working across multiple open documents side by side.

Wave 28 streamlines the App Bar into a crisp single-row CAD header: icon-only
Quick Access buttons with Rich CAD Tooltips, zero `appbar:source` warning dots,
and an integrated **Multi-Document Tab Strip** backed by independent per-tab
`DocumentTabSlot` state and typed tab commands.

## What Changes

- **Icon-Only Quick Access Bar (`crates/cadio-app/src/shell/mod.rs`)**:
  - Convert `appbar:open` (`FolderOpen` -> `ui.picker`), `appbar:save` (`Save` ->
    `doc.save`, with a subtle dirty visual cue when `session.dirty()` is true),
    and `appbar:export` (`ExportStep` + `ChevronDown` popover trigger ->
    `RibbonMenu::Export`, removing the `"Export"` text label) into compact
    icon-only buttons matching `appbar:undo` and `appbar:redo`.
  - Keep Rich CAD Tooltips (`hovered_tip` / `tooltip:card`) on hover for every
    Quick Access button, displaying command label, summary, declared shortcut,
    and `unavailable_reason` when disabled.
- **Removal of `appbar:source` (`crates/cadio-app/src/shell/mod.rs`)**:
  - Remove the `appbar:source` (`● kernel document`) status pill from the App
    Bar so normal sessions display zero warning dots in the top bar, while
    keeping `status:source` in the bottom Status Bar.
- **Single-Row Multi-Document Tab Strip (`crates/cadio-app/src/shell/mod.rs`, `icons.rs`)**:
  - Replace the single-document `appbar:document` (`enclosure* ▾`) dropdown
    trigger in the App Bar with a single-row horizontal tab strip immediately
    after the `appbar:redo` divider:
    - Render each open document tab as `appbar:tab:<idx>` with document title,
      dirty `*` indicator, `text_ellipsis`, bounded max width (so 5+ tabs fit
      inside `1280 px` without clipping `appbar:theme` or `appbar:palette`),
      distinct active-tab styling, and a clickable close `×` button
      (`appbar:tab:close:<idx>`).
    - Render an independent `+` button (`appbar:new_tab` using `CadioIcon::Plus`)
      immediately after the last tab with a Rich Tooltip
      (`"New document tab · Ctrl+N"`) wired to `ui.new_tab`.
  - Preserve `ui.switcher` (`Ctrl+Shift+O`) keyboard command access alongside the
    tab strip and preserve fixed shell chrome (`126 px` top token sum with
    `32 px` App Bar, `26 px` Tabs, `68 px` Ribbon; `66 px` bottom chrome).
- **Per-Tab `DocumentTabSlot` State & Typed Tab Commands (`crates/cadio-app/src/shell/tabs.rs`, `overlays.rs`, `session/builtin.rs`)**:
  - Introduce `DocumentTabSlot` and parked-tab snapshot management (`doc_tabs`,
    `active_doc_tab`, `next_doc_tab_id`) on `Shell` so each tab preserves its
    own `Session` (B-Rep features, undo/redo stack, camera, selection), active
    `Sketch`, DSL/text buffer and cursor state, viewport fit flags, active
    ribbon tab, and side-pane toggles across tab switches while clearing
    transient task/menu overlays cleanly.
  - Route Start Surface gallery clicks (`start:gallery:*`), recent row clicks
    (`start:recent:*`), picker file selections, and `ui.open_tab` through
    `open_document_in_tab`: deduplicate by canonical path to focus an
    already-open tab, reuse an untouched clean empty tab in-place, or park the
    active tab and open in a new tab—while keeping `doc.open`
    backward-compatible with `confirm_bar`.
  - Guard closing a dirty tab via `confirm_bar` (`Close anyway` / `Cancel`)
    unless `discard: true` is passed; closing a clean tab activates an
    adjacent tab, and closing the sole remaining clean tab resets to a fresh
    empty tab.
  - Register closed-schema `.off_tile()` commands `ui.new_tab`,
    `ui.switch_tab`, `ui.close_tab`, `ui.open_tab`, and read-only `observe.tabs`
    in `session::builtin()`, dispatch in `Shell::call()`, add 100% contract
    coverage in `command_contract_matrix.rs`, and sync exact tool counts across
    `docs/agent-workflow.md`, `docs/roadmap.md`, and `skills/cadio/SKILL.md`.

## Impact

- Affected spec: `cad-desktop-shell` (scoped to `crates/cadio-app/` and
  documentation tool-count sync; `cadio-model`, `cadio-kernel`,
  `cadio-exchange`, `cadio-viewer`, `cadio-design`, and `cadio-architecture`
  remain unchanged).
- Fixed chrome metrics remain unchanged (`126 px` top token sum, `66 px` bottom
  chrome).
- Design-token, typography, and layering rules (`just ui-tokens`,
  `just ui-type`, `just ui-layering`) remain strictly enforced.

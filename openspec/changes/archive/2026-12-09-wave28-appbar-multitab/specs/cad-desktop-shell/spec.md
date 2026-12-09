# Cad desktop shell

## Purpose

Define the Wave 28 desktop shell App Bar simplification and single-row
multi-document tab architecture scoped to `crates/cadio-app/`: icon-only Quick
Access controls with Rich CAD Tooltips, removal of `appbar:source` from the App
Bar, single-row `Multi-Document Tab Strip` (`appbar:tab:<idx>`,
`appbar:tab:close:<idx>`, `appbar:new_tab`) backed by independent per-tab
`DocumentTabSlot` state, path deduplication, dirty-tab close confirmation, and
typed tab commands (`ui.new_tab`, `ui.switch_tab`, `ui.close_tab`,
`ui.open_tab`, `observe.tabs`).

## MODIFIED Requirements

### Requirement: The app bar switches documents

Once the desktop shell is running, the App Bar SHALL host a single-row
multi-document tab strip (`appbar:tab:<idx>`, `appbar:tab:close:<idx>`, and
`appbar:new_tab`) replacing the single-document `appbar:document` dropdown
chevron, while keeping `ui.switcher` (`Ctrl+Shift+O`) reachable via command and
keyboard without a pointer.

#### Scenario: Switching from the app bar

- **WHEN** multiple documents are open across tabs and a user activates `appbar:tab:<idx>`, invokes `ui.switch_tab`, or uses `ui.switcher` (`Ctrl+Shift+O`)
- **THEN** the chosen tab becomes active with its own `Session`, model geometry, undo/redo history, camera, selection, active sketch, and DSL buffer intact
- **AND** the active tab highlights distinctly in the App Bar tab strip while the window title names the active document

### Requirement: Switching documents cannot lose unsaved work

Opening a document into tabs SHALL preserve unsaved edits in existing tabs
rather than overwriting them, direct `doc.open` SHALL continue refusing unsaved
replacement unless `discard: true`, and closing a dirty tab without
`discard: true` SHALL present `confirm_bar` rather than discarding unsaved work
silently.

#### Scenario: An unsaved document is not replaced silently

- **WHEN** a tab has unsaved changes and the user opens another document via gallery/recent/picker/`ui.open_tab`, invokes `doc.open` without `discard: true`, or clicks `appbar:tab:close:<idx>` (or `ui.close_tab` without `discard: true`) on a dirty tab
- **THEN** opening via multi-tab parks the dirty tab untouched in its own `DocumentTabSlot` and opens the new document in a separate tab (or focuses the existing tab if already open)
- **AND** direct `doc.open` refuses without `discard: true`, and closing a dirty tab surfaces `confirm_bar` (`Close anyway` / `Cancel`) leaving the dirty tab's model and edits intact until confirmed or discarded

## ADDED Requirements

### Requirement: Icon-only App Bar quick access with dirty indicator, Rich Tooltips, and source-pill removal

The App Bar left quick-access cluster SHALL render icon-only buttons
(`appbar:open`, `appbar:save` with a dirty visual cue when `session.dirty()`,
`appbar:export` as compact icon plus chevron popover trigger without `"Export"`
text, `appbar:undo`, and `appbar:redo`) with Rich CAD Tooltips on hover, and
SHALL omit the internal `appbar:source` (`● kernel document`) status pill from
the App Bar while keeping `status:source` in the bottom Status Bar.

#### Scenario: Quick Access controls render icon-only with dirty save cue, Rich Tooltips, and zero appbar:source pill

- **WHEN** the desktop shell renders `app_bar` in dark or light theme across clean and dirty document states and the pointer hovers Quick Access buttons
- **THEN** `appbar:open`, `appbar:save`, `appbar:export`, `appbar:undo`, and `appbar:redo` render compact icon-only controls (`appbar:export` showing icon + chevron with no `"Export"` label), `appbar:save` displays a subtle dirty visual cue when `session.dirty()` is true, hovering surfaces Rich CAD Tooltips showing label, summary, declared shortcut, and `unavailable_reason` when disabled, and `appbar:source` is absent from `observe.handles` while `status:source` remains in the Status Bar

### Requirement: Single-row multi-document App Bar tab strip with independent DocumentTabSlot state

The App Bar SHALL host a single-row **Multi-Document Tab Strip** (`appbar:tab:<idx>`,
`appbar:tab:close:<idx>`, and `+` button `appbar:new_tab`) where each tab owns an
independent `DocumentTabSlot` state (`Session`, B-Rep features, undo/redo stack,
camera, selection, active `Sketch`, and DSL buffer) and 5+ tabs fit inside
`1280×720` and `2560×1440` without clipping trailing controls or growing fixed
`126 px` top / `66 px` bottom chrome.

#### Scenario: Multi-tab geometry, undo/redo, selection, and 1280x720 single-row layout remain isolated and unclipped

- **WHEN** a user clicks `appbar:new_tab` or opens multiple `.cadio` models across 5+ tabs, creates or undoes features and changes selection/camera/sketch/DSL state in one tab, and switches between tabs at `1280×720` and `2560×1440` in Dark and Light themes
- **THEN** each tab retains its own independent `Session`, B-Rep features, undo/redo stack, camera, selection, active sketch, and DSL buffer across switches without leaking transient task/menu overlays
- **AND** `appbar:tab:<idx>`, `appbar:tab:close:<idx>`, `appbar:new_tab`, `appbar:theme`, and `appbar:palette` fit cleanly on one `32 px` App Bar row with zero horizontal overlap, zero viewport clipping, and invariant `126 px` top / `66 px` bottom chrome

### Requirement: Typed multi-document tab commands with path deduplication and dirty close confirmation

The command registry and `Shell::call()` SHALL expose closed-schema
`.off_tile()` `#[serde(deny_unknown_fields)]` commands `ui.new_tab`,
`ui.switch_tab`, `ui.close_tab`, `ui.open_tab`, and read-only `observe.tabs`,
supporting canonical-path deduplication, untouched empty-tab reuse, dirty-tab
close confirmation, and zero-partial-mutation refusals on invalid or
out-of-range inputs.

#### Scenario: Typed tab commands open, deduplicate, switch, observe, and close tabs cleanly

- **WHEN** `ui.new_tab`, `ui.open_tab`, `ui.switch_tab`, `observe.tabs`, and `ui.close_tab` execute (alongside Start Surface gallery/recent/picker opens) on valid and invalid inputs
- **THEN** opening a canonical path already open in a tab focuses that existing tab without creating a duplicate, opening into an untouched clean empty tab reuses that slot while opening from a non-empty or dirty tab parks it and creates a new tab, `observe.tabs` reports accurate per-tab metadata without mutating state, closing a dirty tab without `discard: true` triggers `confirm_bar` while closing the sole remaining clean tab resets to a fresh empty tab, and out-of-range indices or unreadable paths refuse cleanly with zero state mutation

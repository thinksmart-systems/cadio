# Design: Wave 28 App Bar Simplification & Single-Row Multi-Document Tabs

## 1. Architecture & Layering Boundaries

Wave 28 lives inside `crates/cadio-app/src/shell/*`,
`crates/cadio-app/src/session/builtin.rs`, `crates/cadio-app/tests/*`, and
agent tool-count docs:

- **Layering (`just ui-layering`)**: `crates/cadio-app/src/session/` remains free
  of windowing toolkit imports (`gpui`, `winit`, `wgpu`, `raw_window`). Tab
  command schemas (`ui.new_tab`, `ui.switch_tab`, `ui.close_tab`, `ui.open_tab`,
  `observe.tabs`) are registered in `session::builtin()`, while multi-tab UI
  snapshot ownership and window switching execute in `Shell`
  (`crates/cadio-app/src/shell/tabs.rs` + `mod.rs`).
- **Token & Type Hygiene (`just ui-tokens`, `just ui-type`)**: All App Bar
  colors, dirty indicator dots, active tab highlights, close buttons, and tab
  labels use `Tokens` fields and `t.text_*` type-scale steps—zero hex/RGB
  literals or ad-hoc `text_size(px(...))` outside `theme.rs`.
- **Fixed Chrome Invariant**: App Bar stays `32 px` (`t.app_bar_height`), keeping
  top token sum `126 px` (`32 + 26 + 68`) and bottom chrome `66 px`.

## 2. Parked-Tab Snapshot Model (`crates/cadio-app/src/shell/tabs.rs`)

### 2.1 Live-Session Swap Design

Rather than routing every `Shell` accessor through `doc_tabs[active_doc_tab]`,
`Shell::session` remains the live active `Session`, and `Shell` owns:

- `doc_tabs: Vec<DocumentTabSlot>`
- `active_doc_tab: usize`
- `next_doc_tab_id: u64`

Each `DocumentTabSlot` stores a complete parked document workspace snapshot:

- **Core Model & History**: `id: u64`, `session: Session` (document features,
  B-Rep bodies, undo/redo stacks, view/camera state, selection, recording state,
  canonical path, dirty flag).
- **Viewport Framing**: `needs_fit: bool`, `fitted: Option<(f32, f32)>`.
- **Source & Rust DSL Buffers**: `text_open`, `source_mode`, `text_buffer`,
  `text_synced_revision`, `text_dirty`, `rust_editing`, `rust_edit_buffer`,
  `rust_cursor`, `rust_anchor`, `rust_edit_error`.
- **Interactive Mode & Docks**: `sketch: Option<Sketch>`,
  `explicit_face_selected`, `active_tab: RibbonTab`, `drawing_view_open`,
  `bom_open`, `diff_open`, `diff`, `explode_open`, `measure_open`.

When switching tabs (`switch_document_tab(idx)`), `Shell`:

1. Parks the current live `Shell` fields into `doc_tabs[active_doc_tab]`.
2. Hydrates `Shell` from `doc_tabs[idx]` and updates `active_doc_tab = idx`.
3. Clears transient cross-tab UI state (`ribbon_menu`, `hovered_tip`, `picker`,
   `TaskState` / task cards, `tree_menu`, `viewport_menu`, `confirm`) so stale
   entity picks or task overlays never leak across documents.
4. Marks GPU scene state for synchronization on the next frame.

### 2.2 Tab Open, Deduplication & Close Semantics

- **`new_document_tab()`**: Parks the active tab, allocates a fresh empty
  `DocumentTabSlot` (`next_doc_tab_id`), switches `active_doc_tab` to the new
  slot, clears transient overlays, and resets viewport framing.
- **`open_document_in_tab(path)`**:
  1. Canonicalizes `path` (falling back to normalized path comparison when a
     file is not yet resolved) and checks every slot in `doc_tabs`. If a tab
     already holds that canonical path, switches to that tab without creating a
     duplicate slot or reloading over unsaved work.
  2. Checks whether the active tab is an untouched clean empty tab
     (`features().is_empty() && !session.is_dirty() && session.path().is_none()
     && sketch.is_none()`): if so, loads `path` into the active tab; otherwise
     parks the active tab and opens `path` in a new `DocumentTabSlot`.
  3. Gallery tiles (`start:gallery:*`), recent document rows
     (`start:recent:*`), picker selections, and `ui.open_tab` route through
     `open_document_in_tab`. Direct `doc.open` calls retain single-session
     replacement and dirty `confirm_bar` semantics for backward compatibility.
- **`close_document_tab(idx, discard)`**:
  1. Refuses out-of-range `idx` with zero state mutation.
  2. If `doc_tabs[idx]` (or live `self.session` when `idx == active_doc_tab`) is
     dirty and `!discard`: opens `confirm_bar` (`confirm:close_tab` / `"Close
     anyway"` and `confirm:cancel` / `"Cancel"`) rather than discarding unsaved
     work silently.
  3. When clean or `discard == true`:
     - If `doc_tabs.len() > 1`, removes `idx` and activates a valid neighboring
       tab (`idx.min(doc_tabs.len() - 1)` when closing active, or shifting
       `active_doc_tab` when closing an earlier tab).
     - If `doc_tabs.len() == 1`, resets the sole remaining tab in-place to a
       fresh empty `Session` so the shell always maintains at least one tab.

## 3. Single-Row App Bar Redesign (`shell/mod.rs`, `icons.rs`)

Left-to-right layout inside `app_bar` (`h(px(t.app_bar_height))`):

1. **Brand & Window Drag Handle**: `appbar:brand` (`C Λ D I O` wordmark) +
   `1 px` divider.
2. **Icon-Only Quick Access Cluster**:
   - `appbar:open`: `CadioIcon::FolderOpen` -> `ui.picker` (no text label).
   - `appbar:save`: `CadioIcon::Save` -> `doc.save` (no text label), with a
     subtle dirty cue (`Tokens::accent` / `Tokens::warning` dot or ink highlight)
     when `self.session.dirty()` is true.
   - `appbar:export`: `CadioIcon::ExportStep` + `CadioIcon::ChevronDown`
     popover trigger toggling `RibbonMenu::Export` (no `"Export"` text label).
   - `1 px` divider.
   - `appbar:undo`: `CadioIcon::Undo` -> `edit.undo`.
   - `appbar:redo`: `CadioIcon::Redo` -> `doc.redo`.
   - `1 px` divider.
   - Every Quick Access button binds `.on_hover(...)` to `set_tooltip_for_command`
     or `set_tooltip_custom` so Rich CAD Tooltips surface label, summary,
     keyboard shortcut, and `unavailable_reason`.
3. **Single-Row Multi-Document Tab Strip** (`flex_1`, `min_w_0`,
   overflow-safe horizontal container):
   - Renders each tab `0..doc_tabs.len()` as `appbar:tab:<idx>` containing:
     - Document title (`window_title(tab_session)`, including `*` dirty marker)
       with `text_ellipsis` and bounded max width (`~140–180 px`, shrinking
       gracefully when many tabs are open) so 5+ tabs fit at `1280×720`
       without pushing trailing controls off-screen.
     - Active tab differentiation via `t.app_bar_alt`, subtle accent edge
       indicator, and `t.app_bar_ink` (inactive tabs use `t.app_bar_dim`).
     - Clickable close `×` (`appbar:tab:close:<idx>`) stopping pointer event
       propagation so clicking `×` closes the target tab without first
       triggering tab selection.
   - Immediately after the last tab, renders dedicated `appbar:new_tab`
     (`CadioIcon::Plus`) with Rich Tooltip `"New document tab · Ctrl+N"`
     dispatching `ui.new_tab`.
   - `appbar:source` (`● kernel document`) is completely removed from the App
     Bar; `status:source` in the bottom Status Bar continues reporting document
     provenance.
4. **Right Utility Cluster**:
   - `appbar:theme` (`Sun`/`Moon` -> `ui.toggle_theme`) with Rich Tooltip.
   - `appbar:palette` (`Search commands…` + `Ctrl+K` capsule -> `ui.palette`)
     with Rich Tooltip.

## 4. Typed Tab Commands & Contracts (`session/builtin.rs`, `Shell::call`)

Register five `.off_tile()` commands with `#[serde(deny_unknown_fields)]` and
closed JSON schemas (`additionalProperties: false`):

| Command | Params | Behavior & Refusal Rule |
| :--- | :--- | :--- |
| `ui.new_tab` | `{ unit?: String }` | Creates and activates a new empty `DocumentTabSlot`; refuses invalid unit strings without mutating tabs. |
| `ui.switch_tab` | `{ index: usize }` | Switches `active_doc_tab` to `index`; refuses out-of-range indices with zero state mutation. |
| `ui.close_tab` | `{ index?: usize, discard?: bool }` | Closes target (or active) tab; opens `confirm_bar` / refuses dirty close unless `discard: true`; refuses out-of-range indices. |
| `ui.open_tab` | `{ path: String }` | Opens `.cadio` file via `open_document_in_tab` (canonical deduplication + empty-tab reuse); refuses unreadable/invalid paths cleanly with zero mutation. |
| `observe.tabs` | `{}` | Read-only snapshot returning `active_index` and per-tab `{ index, id, title, path, dirty, active, features }`. |

All five commands are intercepted/coordinated by `Shell::call()`, registered in
`crates/cadio-app/tests/agent/command_contract_matrix.rs` with full valid,
undo/N-A, and invalid-input zero-mutation assertions, and counted in the synced
live registry tool totals across `docs/agent-workflow.md`, `docs/roadmap.md`, and
`skills/cadio/SKILL.md`.

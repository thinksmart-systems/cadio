# Design

## Architectural & Layering Boundaries

- **Crate & Module Ownership (`docs/architecture.md`, `just ui-layering`):**
  - `cadio-model`, `cadio-kernel`, and `cadio-exchange` remain completely untouched in Wave 11.
  - `crates/cadio-design/src/source.rs` remains pure Rust syntax/AST inspection (`syn`, `proc_macro2`) with zero geometric evaluation, codecs, or UI dependencies, exposing read-only statement line-span and literal-range helpers (`SourceStatement`, `locate_statements`, `literal_ranges`).
  - `crates/cadio-viewer/src/frame.rs` remains free of `gpui`, `winit`, `wgpu`, and `raw_window`, adding only backend-neutral edge-ring sampling helpers (`SceneEntity::edge_rings`) if shared between CPU wireframe overlays and GPU patch-diff overlays.
  - `crates/cadio-app/src/session/` remains free of `gpui`, `winit`, `wgpu`, and `raw_window`:
    - `Session` extends undo/redo checkpoints to store `(Document, Vec<cadio_model::Record>)` so `Session::replace_with` (`doc.apply_patch` and `doc.load_text`) becomes cleanly undoable in **one step**, restoring both geometry and Document Program text on `doc.undo`.
    - `session/builtin.rs` enriches `PatchReview` (`doc.patch`) with aggregate volume/face/edge deltas and base metadata (`base_digest`, `base_revision`) while keeping existing fields intact, and registers closed-schema `.off_tile()` Wave 11 UI/session commands (`ui.source_hover`, `ui.source_scrub`, `ui.source_scrub_cancel`, `ui.patch_accept`, `ui.patch_reject`, `ui.agent_filter`, `ui.agent_locate`, `ui.agent_undo`, `ui.dismiss_refusal`, `ui.refusal_recover`) with zero new path-taking schemas.
  - `crates/cadio-app/src/agent/` (`journal.rs`, `host.rs`) records `sequence`, `mutated`, optional `message` on refusals, and falls back to `response.result["id"]` / `response.result["created"][0]` for `Entry::target` so agent-created bodies are locatable in `agent_pane`.
  - `crates/cadio-app/src/shell/` owns `text_pane` / `design_pane` line linking, `TaskPreviewCache` source-scrub evaluation, `PendingPatchReview` 3D diff overlays + `patch:bar` + `diff_pane` workbench, `agent_pane` interactive timeline controls, and `RefusalCard` (`outcome:refusal_card`) rendering.
- **Design Tokens & Fixed Chrome (`just ui-tokens`, `just ui-type`):**
  - Zero colour or font-size literals outside `crates/cadio-app/src/theme.rs`.
  - Patch diff colours strictly reuse theme tokens: `Tokens::ok` (green added), `Tokens::axis_x` (red removed wireframe/wash), `Tokens::warning` (amber modified & refusal diagnostics), and `Tokens::accent` / `Tokens::accent_soft` / `Tokens::accent_ink` (active source line links, active filter pills, and preselects).
  - Fixed shell chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) remain untouched. All new Wave 11 commands are `.off_tile()` so `shell/ribbon.rs` adds zero overflow sections or height changes.

## 1. Viewport × Source Bidirectional Link & Live Non-Mutating Parameter Preview

- **Design Source AST Line Mapping (`crates/cadio-design/src/source.rs`):**
  - Add `pub struct SourceStatement { pub part: String, pub feature: String, pub start: usize, pub end: usize, pub start_line: usize, pub end_line: usize, pub loop_line: Option<usize> }` and `pub fn locate_statements(source: &str) -> Result<Vec<SourceStatement>, EditError>` sorted by `start`.
  - Expose `pub fn literal_ranges(source: &str) -> Vec<(usize, usize)>` (already private in `source.rs`) so `cadio-app` and `cadio-design` share one numeric literal scanner for Rust design statements.
- **Document Program Source Mapping & Sync (`shell/panes.rs`, `shell/mod.rs`):**
  - Fix `ui.set_text` handling in `shell/mod.rs` (`params.get("text")` instead of stale `"source"`).
  - Track `text_synced_revision: Option<u64>` and `text_dirty: bool` on `Shell`. When `ui.toggle_text` opens `text_pane` (or when `doc.*` / `edit.undo` / `doc.apply_patch` mutates the document while `!text_dirty`), refresh `self.text_buffer` from `crate::session::program::save(&self.session).to_text()`.
  - Parse `text_buffer` lines (`1..=N`) into `SourceLineMeta { line: usize, record_id: Option<String>, created: Vec<String>, target: Vec<String>, literals: Vec<SourceLiteralToken> }`:
    - Lines starting with `+ ` parse `<record_id> <command> <params_json> [-> <resolved_json>] [@ <file>:<line>]`.
    - Numeric literal tokens `SourceLiteralToken { nth: usize, byte_start: usize, byte_end: usize, key: Option<String>, literal: String, value: f64 }` are extracted exclusively from the `<params_json>` JSON slice (ignoring header `#`/`!` lines, record ids like `h1`, and resolved/entity string ids like `"f1"`).
  - Render each line inside a stateful `ScrollHandle` (`text-lines`) with handle `source:line:{n}` and clickable/draggable literal handles `source:literal:{n}:{nth}` in `text_pane`.
  - In `design_pane`, keep existing `design:pick`, `design:source:{file}:{line}`, `design:literals`, `design:adders`, `design:part:{part}`, and `design:finding:*` handles intact, and render the active design source file lines inside a stateful scroll container (`design-source-lines`) emitting `design:line:{n}` (and `source:line:{n}` whenever `!self.text_open` so `Handles` never collides when both panes are open).
- **Viewport -> Source Highlight & Auto-Scroll:**
  - Whenever committed viewport selection (`Selection::picks()`) changes or `text_pane`/`design_pane` opens:
    - For each picked entity (`Pick { entity, kind, index, .. }`):
      - If `kind == PickKind::Face`, check `Session::face_owner(&entity.to_string(), index)` first so picking a face originating from a boolean operand highlights that operand's owning line; otherwise use `entity.to_string()`.
      - In `text_pane`, match lines whose `created` (or `record_id`, or fallback `target`) contains the resolved entity ID, highlight those `source:line:{n}` rows with `Tokens::accent_soft` + leading `Tokens::accent` rail, and call `text_scroll.scroll_to_item(primary_line - 1)` when selection changed.
      - In `design_pane`, resolve the feature ID to `(file, line)` and `[start_line..=end_line]` via `project.document.program` + `cadio_design::locate_statements`, call `session.reveal_source`, highlight matching `design:line:{n}` / `source:line:{n}` rows, and scroll `design_scroll` to `start_line - 1`.
- **Source -> Viewport Non-Mutating Hover Preselect (`ui.source_hover`):**
  - Hovering `source:line:{n}` in `text_pane` or `design_pane` (via `.on_hover`) or invoking `ui.source_hover { line: Some(n) }` resolves the line's owned entity IDs (`created`, `target`, `record_id`, or part/occurrence entities in `design_pane`) without touching `Session::revision()`, `undo_depth()`, or `Selection::picks()`.
  - Updates `Shell::source_hover_entities: Vec<String>` and calls non-mutating `Selection::hover(primary_pick)` for the first drawn entity; `viewport_highlights` (GPU) and `sheet()` (CPU) paint hovered bodies with `Tokens::accent` at lighter preselect alpha (`0.26` GPU / `0.22` CPU wash). Hover exit or `ui.source_hover { line: None }` clears both immediately.
- **Live Non-Mutating Numeric Literal Scrub & Edit (`TaskPreviewCache` Reuse):**
  - Add `SourceLiteralEdit { line: usize, nth: usize, byte_start: usize, byte_end: usize, start_x: f32, original_buffer: String, original_literal: String, original_value: f64, current_literal: String, typing: Option<String>, steps: i32 }` on `Shell`.
  - Reuse `TaskPreviewCache` (`shell/task_preview.rs`) by adding `TaskPreviewCache::refresh_source_preview(&mut self, session: &Session, registry: &Registry, preview_text: &str)` keyed on `format!("source|{}|{}|{}", session.revision(), session.rollback(), preview_text)`:
    - Parses `preview_text` via `cadio_model::Document::parse` and replays in a scratch session (`program::replay(registry, &doc)`), leaving `self.session` completely untouched (`revision`, `undo_depth`, `dirty` unchanged).
    - Compares scratch features against `session.features()` by `id` and `Arc::as_ptr`: untouched bodies stay visible; modified/added bodies populate `TaskPreviewData { hidden_sources, entities, tone: PreviewTone::Modify, tool_wireframes }` rendered by `Shell::scene()` (`apply_task_preview_to_scene`) and `push_task_preview_highlights`.
    - Parse or kernel errors during scrub enter `TaskPreviewState::Refused { reason, conflicts }` highlighting the owning entity in `Tokens::axis_x` and showing `source:preview_status` in `text_pane` without mutating `Session`.
  - Dragging horizontally (`MouseMove` with `12 px` per `0.25` step, clamped finite) or typing digits / `.` / `-` / `Backspace` while focused updates `preview_text` and refreshes `TaskPreviewCache`.
  - **Commit (`MouseUp` after drag travel, `Enter`, or `ui.source_scrub { commit: true }`):**
    - Updates `self.text_buffer = preview_text` and runs `doc.load_text { text }` using `Session::replace_with` (saving `(document, program)` checkpoint so the entire edit is **one undoable step**), clears `SourceLiteralEdit` and `TaskPreviewCache` source preview, and syncs `text_synced_revision`. If commit fails (refusal), leaves refusal visible and reverts/retains non-mutated `Session`.
  - **Revert (`Escape` or `ui.source_scrub_cancel`):**
    - Restores `self.text_buffer = edit.original_buffer`, clears `SourceLiteralEdit` and `TaskPreviewCache`, leaving `Session::revision()`, `undo_depth()`, and `dirty` untouched.

## 2. Reviewable Agent Patch 3D Diff Workbench (`doc.patch` / `doc.apply_patch` -> 3D Diff UI)

- **Undoable `doc.apply_patch` & `doc.load_text` Checkpoints (`session/mod.rs`, `session/builtin.rs`):**
  - Update `Session::undo` and `Session::redo` stacks from `Vec<Document>` to `Vec<(Document, Vec<cadio_model::Record>)>` so `Session::checkpoint()` and `Session::replace_with()` preserve both the model's `Document` and its authored `program` records.
  - Update `doc.apply_patch` to apply the replayed patch session through `ctx.session.replace_with_patch(replayed, params.path)` (taking one undo checkpoint while setting `dirty = false` and updating `path`, preserving existing `DocumentPath { dirty: false }` assertions in `tests/program.rs`), so `doc.undo` cleanly reverts an accepted patch in **one undoable step**.
- **Pending Patch Review State (`doc.patch` -> `Shell::pending_patch`):**
  - Extend `PatchReview` (`session/builtin.rs`) backward-compatibly with:
    - `base_digest: String`, `base_revision: u64`, `unit: String`
    - `volume_before: f64`, `volume_after: f64`, `volume_delta: f64`
    - `faces_before: usize`, `faces_after: usize`, `faces_delta: isize`
    - `edges_before: usize`, `edges_after: usize`, `edges_delta: isize`
    computed directly from `ctx.session.computed_features()` vs the scratch `replayed.computed_features()` created inside `review_patch`.
  - When `doc.patch { path }` executes through `Shell::call`, populate `Shell::pending_patch: Option<PendingPatchReview>` without mutating `Session`:
    - Store `path`, `review: PatchReview`, `base_revision: self.session.revision()`, `base_digest: program::save(&self.session).digest().to_string()`.
    - Partition base vs replayed proposed entities into:
      - `added`: proposed entities not in base -> converted to preview `SceneEntity` entries (`PATCH_ADDED_PREFIX` IDs) injected via `Shell::scene()` (`Emphasis::Preselected`).
      - `removed`: base entities not in proposed -> kept in base scene and tagged in `removed_ids` + `removed_wireframes` (sampled edges via `SceneCurve::sampled_between`).
      - `modified`: entities in both whose geometry (`Arc::as_ptr` / recipe / placement / suppressed) changed -> base entity suppressed from preview scene via `hidden_sources` and replaced by proposed `SceneEntity` (`PATCH_MODIFIED_PREFIX` IDs) tagged in `modified_ids` (while preserving entity identity fallback for `resolve_refusal_entities`).
    - Automatically open `self.diff_open = true` so `diff_pane` surfaces the review alongside the 3D viewport.
- **3D Visual Diff Overlays (GPU + CPU Parity):**
  - **GPU Path (`viewport_highlights` in `shell/canvas.rs`):**
    - Added entities (`patch_add:*`): `HighlightKind::Entity` with `Tokens::ok` (`alpha = 0.34`, crisp green edge outline via `fs_highlight_line`).
    - Removed entities (base IDs in `removed_ids`): `HighlightKind::Entity` with `Tokens::axis_x` (`alpha = 0.28`, red edge outline via `fs_highlight_line`) plus `removed_wireframes` overlay in `Tokens::axis_x`.
    - Modified entities (`patch_mod:*` / base IDs in `modified_ids`): `HighlightKind::Entity` with `Tokens::warning` (`alpha = 0.34`, amber edge outline via `fs_highlight_line`).
  - **CPU Fallback Path (`sheet()` in `shell/canvas.rs`):**
    - Add `patch_diff_overlays(&scene, &camera, viewport, ...)` painting:
      - Added entities: `Tokens::ok` translucent wash (`a = 0.30`) + solid `Tokens::ok` boundary/edge stroke.
      - Removed entities: `Tokens::axis_x` light wash (`a = 0.16`) + dashed/red `Tokens::axis_x` wireframe edge strokes.
      - Modified entities: `Tokens::warning` translucent wash (`a = 0.30`) + solid `Tokens::warning` boundary/edge stroke.
- **Structured Diff Readout, Drift Detection & Accept/Reject Controls:**
  - Live drift check `pending_patch.has_drift(&self.session)` returns true if `!review.drift.is_empty()` OR `self.session.revision() != base_revision` OR `program::save(&self.session).digest().to_string() != base_digest`.
  - In `diff_pane` (`shell/panes.rs`), when `pending_patch.is_some()`:
    - Render `diff:patch_drift` warning banner in `Tokens::warning` / `Tokens::axis_x` whenever drift exists, naming either the record drift reasons or post-review mutation (`"document mutated since patch creation (rev {base} -> {now})"`).
    - Render aggregate geometric delta strip: `diff:patch_delta_volume` (`ΔV`), `diff:patch_delta_faces` (`ΔF`), `diff:patch_delta_edges` (`ΔE`).
    - Render per-change rows: `diff:added:{id}` (`Tokens::ok`), `diff:removed:{id}` (`Tokens::axis_x`), and `diff:row:{id}:{parameter}` (`{before} → {after}` in `Tokens::warning`).
    - Render one-click **Accept** (`diff:patch_accept` -> `ui.patch_accept`, disabled when drifted) and **Reject** (`diff:patch_reject` -> `ui.patch_reject`).
  - In the viewport (`patch:bar` in `shell/viewport_hud.rs` / `canvas.rs`, top-center when `task_banner` / `sketch` / `picker` / `confirm` are closed):
    - Render compact summary (`Patch · +A / -R / ~M · ΔV`), `patch:accept` (`ui.patch_accept`), and `patch:reject` (`ui.patch_reject`).
  - `ui.patch_accept`: validates no drift (refusing cleanly with `"the patch was written against a document that has moved on, so nothing was applied: ..."` if drifted), calls `doc.apply_patch { path, discard: true }` as one undoable step, clears `pending_patch`, syncs `text_buffer`, and fits camera if needed.
  - `ui.patch_reject` and `ui.escape` (when `pending_patch.is_some()` and higher-priority modals/menus are closed): clear `pending_patch` without mutating `Session::revision()`, `undo_depth()`, or `Selection::picks()`.

## 3. Interactive Agent Journal Timeline & Structured P5 Refusal Fallback Cards

- **Enriched Agent Journal & Interactive `agent_pane` (`agent/journal.rs`, `agent/host.rs`, `shell/panes.rs`):**
  - Extend `agent::Entry` with:
    - `sequence: u64` (1-based monotonic call sequence within launch)
    - `mutated: bool` (`revision_after > revision_before`)
    - `#[serde(skip_serializing_if = "Option::is_none")] pub message: Option<String>` (exact refusal reason when `!ok`)
    - Populate `Entry::target` from `journal::target_of(&request.params)` OR fallback to `response.result["id"]` / `response.result["created"][0]` so created bodies have valid locate targets.
  - Upgrade `agent_pane` (`shell/panes.rs`):
    - Add filter pill row in `agent_pane` header (`agent:filter:all`, `agent:filter:mutations`, `agent:filter:refused`) backed by `ui.agent_filter { filter }` (`AgentFilter::{All, Mutations, Refused}`), styling the active filter pill with `Tokens::accent_soft` / `Tokens::accent_ink`.
    - For each visible journal entry (`agent:row:{index}`):
      - Show command, target badge, ok/refused status (`Tokens::ok` vs `Tokens::axis_x`), duration, revision transition (`rev A → B`), and refusal snippet when `!ok`.
      - **Locate button (`agent:locate:{index}`):** enabled whenever `entry.target` exists in `Session::features()`; executes `ui.agent_locate { target }` which calls `select.entity { entity: target }` + `view.zoom_feature { id: target }` (refusing cleanly if hidden/suppressed/rolled-back/deleted).
      - **Guarded Undo button (`agent:undo:{index}`):** enabled strictly when `entry.ok && entry.mutated && entry.revision_after == self.session.revision() && self.session.undo_depth() > 0`; disabled (`named_disabled`) on older, non-mutating, already-undone, or superseded entries. Executing `ui.agent_undo { sequence }` enforces the exact same invariant before calling `doc.undo`: any mismatch (e.g., human edited after agent, raising `session.revision()`) refuses cleanly (`"cannot undo agent call `{command}` from rev {rev_after} at current rev {now}: only the latest un-superseded mutation can be undone without corrupting history"`) with zero history corruption.
- **Structured P5 Refusal Fallback Cards (`outcome:refusal_card`):**
  - Introduce `RefusalCard` state on `Shell`:
    ```rust
    pub(super) struct RefusalCard {
        pub command: String,
        pub params: Value,
        pub reason: String,
        pub targets: Vec<String>,
        pub numeric_param: Option<(String, f64, Option<f64>)>, // (key, value, schema_min)
    }
    ```
  - Populated whenever any command dispatched through `Shell::call` (including UI actions, palette runs, `ui.task_commit`, `doc.commit_body`, `text_pane`, and `pump_agent` socket calls) returns `Err(CommandError::Refused(reason))`, or when `pending.error` is active.
  - **Numeric Parameter Inference (`numeric_param`):** inspects the refused command's schema (`command.params_schema()`) and submitted `params` for a positive numeric parameter (`> 0.0`) along a priority list (`radius`, `wall`, `value`, `distance`, `width`, `height`, `length`, `depth`, `above`, `below`, `reach`) and extracts its schema minimum (`minimum` / `exclusiveMinimum`) so `"Reduce parameter 50%"` never guesses a parameter name or proposes a non-finite value.
  - **Card Rendering (`shell/properties.rs`):**
    - Mounted in `panel:properties` under `named("outcome:refusal_card", ...)` containing `named("panel:refusal", ...)` inside it (preserving Wave 2 `panel:refusal` handle presence/clearing invariants verbatim!).
    - Displays:
      - Header badge with affected command (`outcome:refusal:command`) and target entity chip(s) (`outcome:refusal:entity`), styled with `Tokens::warning` border and `Tokens::status` background.
      - Exact refusal sentence (`panel:refusal`).
      - Concrete P5 recovery buttons (`h(px(t.control_height))`, wrapping cleanly):
        - `"Open in Task Card"` (`outcome:refusal:open_task`): shown when `self.task.is_none()` and the refused command is registered with schema fields (`task_fields`); invokes `ui.task { command, params }` pre-filled with the failed parameters so the user can adjust and retry.
        - `"Reduce parameter 50%"` (`outcome:refusal:reduce_50`): shown when `numeric_param.is_some()` and `value * 0.5` stays finite and within schema bounds; invokes `ui.refusal_recover { action: "reduce_50" }` which halves the numeric parameter (`value * 0.5`), updates any open task card (`ui.task_param`), and re-executes the command (resolving the refusal on success or updating `RefusalCard` with the new parameter if still refused).
        - `"Locate target"` (`outcome:refusal:locate`): shown when `targets` names a valid visible feature in `Session::features()`; invokes `ui.refusal_recover { action: "locate" }` (`select.entity` + `view.zoom_feature`).
        - `"Dismiss"` (`outcome:refusal:dismiss`): always shown; invokes `ui.dismiss_refusal` clearing `RefusalCard`, `panel:refusal`, `Outcome::Refused`, `last_refusal_targets`, and `diagnostic_focus` without mutating the document.
  - Clears deterministically on succeeding document command, `ui.dismiss_refusal`, `ui.escape` (same clearing rules as `panel:refusal`), `doc.cancel_body`, or committed `select.*` away.

## 4. Error & Unsupported Boundaries

- Design source features generated inside Rust `for` loops (`Loop` / `EditError::InLoop`): viewport selection reveals and highlights the loop statement (`loop_line`) in `design_pane` while refusing per-instance literal scrubbing/mutation with the existing `cadio-design` loop diagnostic.
- Scrubbing a numeric literal in `text_pane` to an unparsable, out-of-range, or kernel-refused value surfaces `TaskPreviewState::Refused` in `source:preview_status` and highlights conflicting entities in `Tokens::axis_x`; releasing or committing a refused scrub does not corrupt `Session` or push a broken undo entry, and `Escape` always restores the exact pre-scrub `text_buffer`.
- `doc.patch` across differing units or unparsable/missing files refuses before entering Pending Patch Review. `ui.patch_accept` refuses when initial `drift` is non-empty or when the open document mutated after `doc.patch` created the review.
- `ui.agent_undo` refuses any entry that is failed (`!ok`), non-mutating (`revision_before == revision_after`), already undone, or superseded by a later mutation (`revision_after != session.revision()`), preserving history integrity.
- Non-numeric refusals (e.g., missing selection, unknown command, cross-unit import) omit `"Reduce parameter 50%"` from `outcome:refusal_card` instead of offering an inapplicable numeric recovery.

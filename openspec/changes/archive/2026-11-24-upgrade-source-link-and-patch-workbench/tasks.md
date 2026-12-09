# Tasks

Scope is strictly `crates/cadio-design/` (`src/source.rs`, `src/lib.rs`), `crates/cadio-viewer/` (`src/frame.rs`), `crates/cadio-app/` (`src/agent/`, `src/session/`, `src/shell/`, `tests/`), `openspec/changes/upgrade-source-link-and-patch-workbench/`, leaving `cadio-model`, `cadio-kernel`, `cadio-exchange`, `theme.rs`, and fixed chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) untouched.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-source-link-and-patch-workbench/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cad-desktop-shell/spec.md`).
- [x] 1.2 Author the change tasks (`README.md`, `map.md`, `spec.md`, `issues/01..04`) and validate with `just spec-check`.

## 2. Design Source, Viewer, Agent Journal & Session Contracts (`cadio-design`, `cadio-viewer`, `cadio-app/src/{agent/, session/}`)

- [x] 2.1 Write failing unit tests and implement `SourceStatement`, `locate_statements`, and `pub fn literal_ranges` in `crates/cadio-design/src/source.rs` (`lib.rs`), covering single-line, multi-line, and loop-contained statements.
- [x] 2.2 Add backend-neutral edge-ring sampling helpers (`SceneEntity::edge_rings`) in `crates/cadio-viewer/src/frame.rs` (zero GPU/UI dependencies) for removed-body wireframe overlays.
- [x] 2.3 Extend `Session` undo/redo stacks in `crates/cadio-app/src/session/mod.rs` to snapshot `(Document, Vec<Record>)` so `doc.apply_patch` (`replace_with_patch`) and `doc.load_text` (`replace_with`) record exactly one undoable step restoring both geometry and Document Program text on `doc.undo`.
- [x] 2.4 Extend `PatchReview` in `crates/cadio-app/src/session/builtin.rs` with `base_digest`, `base_revision`, `unit`, `volume_before/after/delta`, and `faces/edges` before/after/delta while keeping existing `PatchReview` fields backward-compatible.
- [x] 2.5 Enrich `agent::Entry` (`crates/cadio-app/src/agent/{journal.rs, host.rs}`) with `sequence`, `mutated`, optional refusal `message`, and created-entity `target` fallback from `response.result`, and register closed-schema `.off_tile()` Wave 11 commands (`ui.source_hover`, `ui.source_scrub`, `ui.source_scrub_cancel`, `ui.patch_accept`, `ui.patch_reject`, `ui.agent_filter`, `ui.agent_locate`, `ui.agent_undo`, `ui.dismiss_refusal`, `ui.refusal_recover`) in `session/builtin.rs` with schema and negative-control tests in `session/command/tests.rs` (ensuring `the_scoped_commands_are_the_reviewed_ones` remains green).

## 3. Viewport × Source Bidirectional Link & Live Non-Mutating Parameter Preview (`crates/cadio-app/src/shell/`)

- [x] 3.1 Write failing GPUI tests (viewport selection -> `source:line:{n}` highlight & scroll; face pick on boolean operand -> operand source line; `source:line:{n}` hover -> non-mutating 3D highlight; `text_pane` numeric scrub -> live `TaskPreviewCache` geometry preview with zero revision/undo mutation, commit on release/`Enter` in one undo step, revert on `Escape`, refusal highlight on impossible value).
- [x] 3.2 Fix `ui.set_text` parameter key (`"text"`), sync `text_buffer` from `program::save(&self.session).to_text()` when clean, render stateful scrollable `source:line:{n}` rows and interactive `source:literal:{line}:{nth}` handles in `text_pane`, and add scrollable `design:line:{n}` / `source:line:{n}` line linking in `design_pane`.
- [x] 3.3 Wire viewport selection -> owning line highlight/auto-scroll (including `Session::face_owner` operand descent), `source:line:{n}` hover -> non-mutating 3D body preselect/highlight (`ui.source_hover`), and `TaskPreviewCache::refresh_source_preview` non-mutating scratch replay + commit/revert (`ui.source_scrub`, `ui.source_scrub_cancel`).

## 4. Reviewable Agent Patch 3D Diff Workbench (`crates/cadio-app/src/shell/`)

- [x] 4.1 Write failing GPUI + GPU/CPU parity tests for `doc.patch` Pending Patch Review: green (`Tokens::ok`) added body overlay, red (`Tokens::axis_x`) removed wireframe/wash overlay, amber (`Tokens::warning`) modified body overlay on both GPU `gpu_frame()` and CPU `sheet()`, `ΔV` / face / edge / per-parameter readout, drift warning on post-patch mutation, `patch:accept` / `diff:patch_accept` single-step undoable apply, and `patch:reject` / `diff:patch_reject` / `Escape` zero-mutation cancel.
- [x] 4.2 Implement `PendingPatchReview` state on `Shell` triggered by `doc.patch`, injecting added/modified preview entities and removed wireframes into `Shell::scene()` / `viewport_highlights` (GPU) and `sheet()` (CPU) without mutating `Session`.
- [x] 4.3 Upgrade `diff_pane` (`shell/panes.rs`) and mount floating `patch:bar` (`shell/viewport_hud.rs`) with `diff:patch_drift`, `diff:patch_delta_volume`, `diff:patch_delta_faces`, `diff:patch_delta_edges`, per-parameter rows, `patch:accept` / `diff:patch_accept` (`ui.patch_accept`), and `patch:reject` / `diff:patch_reject` (`ui.patch_reject`, plus `ui.escape` precedence).

## 5. Interactive Agent Journal Timeline & Structured P5 Refusal Fallback Cards (`crates/cadio-app/src/shell/`)

- [x] 5.1 Write failing GPUI tests for `agent_pane` filters (`agent:filter:all`, `agent:filter:mutations`, `agent:filter:refused`), per-entry `Locate` (`agent:locate:{index}` framing via `select.entity` + `view.zoom_feature`), guarded `Undo` (`agent:undo:{index}` succeeding on latest reversible mutation and refusing out-of-order undo cleanly), and structured `outcome:refusal_card` P5 actions (`"Open in Task Card"`, `"Reduce parameter 50%"`, `"Locate target"`, `"Dismiss"`) while preserving `panel:refusal` Wave 2 invariants.
- [x] 5.2 Upgrade `agent_pane` (`shell/panes.rs`) with filter pills, per-entry Locate and guarded Undo controls, and implement `RefusalCard` extraction + `outcome:refusal_card` rendering in `shell/properties.rs` and `shell/mod.rs` (covering both UI refusals and `pump_agent` socket refusals).
- [x] 5.3 Run `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and `CADIO_DATA_HOME=$(mktemp -d) cargo test -p cadio-design -p cadio-viewer -p cadio-app --offline --locked -- --test-threads=1`.

## 6. Live Visual QA

- [x] 6.1 Build debug `cadio`, launch `CADIO_AGENT=1`, and capture live Wave 11 desktop screenshots in both dark and light themes covering:
  - Viewport × Source (`text_pane` & `design_pane`) line highlight, auto-scroll, and live scrubbed parameter preview.
  - `doc.patch` 3D Diff Workbench showing concurrent green added, red removed wireframe/wash, amber modified overlays, `diff_pane` `ΔV`/counts/drift UI, and `patch:bar`.
  - Interactive `agent_pane` timeline with filters, Locate, guarded Undo, and structured `outcome:refusal_card` recovery actions.
- [x] 6.2 Visually inspect every captured screenshot, resolve any layout, contrast, or clipping issues in `openspec`/`issues`, and record measurements and sign-off in the change tasks and test suites.

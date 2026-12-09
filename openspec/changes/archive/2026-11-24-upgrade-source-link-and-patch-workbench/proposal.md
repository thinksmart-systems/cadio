# Proposal

## Why

Waves 1–10 established Cadio's document program (`doc.save`, `doc.load_text`, `doc.patch`, `doc.apply_patch`), typed Rust design source (`cadio-design` + `design_pane`), live non-mutating pre-commit task preview (`TaskPreviewCache`), Unix-socket agent surface (`agent.journal` + `agent_pane`), and Wave 10 sketch/browser/assembly inspection UX. However, three high-leverage authoring, review, and recovery workflows remain disconnected or read-only across `cadio-app`, `cadio-viewer`, and `cadio-design`:

1. **Unlinked Source & Mutating/Blind Text Edits:** `text_pane` renders the Document Program as unlinked text lines without bidirectional highlighting/scrolling to 3D viewport selection, hovering a source line in `text_pane` or `design_pane` does not preselect/highlight its owning 3D body, and editing or dragging numeric literals in `text_pane` lacks live non-mutating 3D preview before committing (unlike `TaskPreviewCache` on task cards).
2. **Headless-Only Patch Review Without 3D Visual Diff Workbench:** `doc.patch` computes identity-level additions, removals, parameter changes, and drift JSON headlessly, yet the desktop shell never enters an interactive **Pending Patch Review** state—`diff_pane` only renders `doc.compare` output, the 3D viewport shows zero green/red/amber diff overlays or geometric deltas (`ΔV`, face/edge counts), and there is no one-click **Accept** (`doc.apply_patch` as one undoable step) or **Reject** workflow in the UI.
3. **Read-Only Agent Log & Flat Refusal Strings:** `agent_pane` displays a static call list without category filtering (`all` / `mutations` / `refused`), target framing (`Locate`), or guarded single-step undo of the latest reversible agent mutation, and `Outcome::Refused` renders as a plain status/panel string (`panel:refusal`) rather than an actionable P5 refusal recovery card (`docs/roadmap.md` P5).

## What Changes

Scope is strictly confined to `crates/cadio-app/`, `crates/cadio-viewer/`, `crates/cadio-design/`, `openspec/changes/upgrade-source-link-and-patch-workbench/`. Core modeling, kernel, and exchange crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`), `crates/cadio-app/src/theme.rs`, `just ui-layering` boundaries, and fixed shell chrome heights (`32+24+56 = 112 px` top, `38+28 = 66 px` bottom) remain untouched:

- **Viewport × Source Bidirectional Link & Live Non-Mutating Parameter Preview (`cadio-design`, `cadio-app`):**
  - Extend `cadio-design/src/source.rs` with AST statement line-span and literal-range inspection helpers (`SourceStatement`, `locate_statements`, public `literal_ranges`) without altering existing lowering or edit semantics.
  - Synchronize `text_pane` with the active Document Program (fixing `ui.set_text` parameter wiring and syncing committed revisions when `text_buffer` is clean) and expose scrollable `source:line:{n}` rows in `text_pane` (and `design_pane` when active).
  - Selecting a body or face in the 3D viewport highlights and scrolls its owning `source:line:{n}` (resolving boolean/derived faces via `Session::face_owner`); hovering `source:line:{n}` non-mutatingly highlights/preselects the corresponding 3D body(ies) in the viewport (`ui.source_hover`).
  - Interactive numeric literal handles (`source:literal:{line}:{nth}`) in `text_pane` support pointer drag scrubbing and inline numeric entry backed by `TaskPreviewCache` against a non-mutating scratch replay (`ui.source_scrub`), rendering live 3D geometry and refusal highlights without touching `session.revision()` or `undo_depth()`, committing cleanly on mouse release / `Enter` as one undo step (`Session::replace_with`) or reverting on `Escape` (`ui.source_scrub_cancel`).
- **Reviewable Agent Patch 3D Diff Workbench (`cadio-viewer`, `cadio-app`):**
  - Wire `doc.patch { path }` into an active non-mutating **Pending Patch Review** state surfaced in both the 3D viewport (`patch:bar`) and `diff_pane` without mutating document revision or undo history.
  - Compute structured geometric deltas (`ΔV`, face/edge count deltas, per-parameter `before → after` rows, and live document-mutation drift detection against `base_revision` / `base_digest`).
  - Render 3D visual diff overlays on both GPU (`viewport_highlights` / `gpu.rs`) and CPU fallback (`sheet()` / `canvas.rs`): green (`Tokens::ok`) for added bodies, red (`Tokens::axis_x`) wireframe/wash for removed bodies, and amber (`Tokens::warning`) for modified bodies.
  - Provide one-click **Accept** (`patch:accept` / `diff:patch_accept` -> `ui.patch_accept` -> `doc.apply_patch` as one undoable step via `(Document, Vec<Record>)` undo checkpointing, blocked on drift) and **Reject** (`patch:reject` / `diff:patch_reject` -> `ui.patch_reject` / `Escape`) dismissing review without document mutation.
- **Interactive Agent Journal Timeline & Structured P5 Refusal Fallback Cards (`cadio-app`):**
  - Enrich `agent::Entry` (`sequence`, `mutated`, `message`, fallback `target` from created IDs) and upgrade `agent_pane` with filter pills (`agent:filter:all`, `agent:filter:mutations`, `agent:filter:refused` via `ui.agent_filter`), per-entry **Locate** (`agent:locate:{index}` -> `ui.agent_locate` combining `select.entity` + `view.zoom_feature`), and guarded **Undo** (`agent:undo:{index}` -> `ui.agent_undo`) enabled strictly for the latest un-undone reversible agent mutation (`entry.revision_after == session.revision()`) and refusing out-of-order undo cleanly.
  - Render kernel/session `Refused` outcomes as structured actionable P5 fallback cards (`outcome:refusal_card` wrapping `panel:refusal` inside Properties) displaying exact refusal reason, affected command/entity, and concrete recovery actions (`"Open in Task Card"` via `ui.task`, `"Reduce parameter 50%"` when a positive numeric parameter drove the refusal, `"Locate target"`, and `"Dismiss"` via `ui.dismiss_refusal`).

### Long-Term Boundary vs. Wave 11 Deliverable

Cadio's long-term vision includes a dedicated Rust LSP server for full incremental `cadio-design` IDE authoring (`docs/roadmap.md` P6b), semantic three-way geometric merge conflict resolution across branched part revisions, and autonomous multi-step agent plan replanning across alternative kernel closures (P5). Wave 11 delivers a bounded, self-contained workbench slice strictly within `cadio-app`, `cadio-viewer`, and `cadio-design`: AST line/literal linking and non-mutating `TaskPreviewCache` numeric scrubbing in `text_pane`/`design_pane`, single-revision `doc.patch`/`doc.apply_patch` 3D visual diff review with one-step undo, interactive `agent_pane` timeline controls with out-of-order undo guarding, and deterministic single-step P5 refusal fallback cards.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: Viewport × source bidirectional selection/hover linking (`source:line:{n}`) and live non-mutating `text_pane` numeric literal scrubbing via `TaskPreviewCache`; non-mutating `doc.patch` Pending Patch Review workbench with GPU + CPU green/red/amber 3D diff overlays, `ΔV` / face / edge / parameter / drift readouts, and one-click `Accept` (`doc.apply_patch` in one undo step) / `Reject` (`Escape`); interactive `agent_pane` timeline with `all`/`mutations`/`refused` filters, per-entry `Locate`, and guarded latest-mutation `Undo`; and structured P5 `outcome:refusal_card` recovery actions.

## Impact

- Confined to `crates/cadio-design/` (`src/source.rs`, `src/lib.rs`), `crates/cadio-viewer/` (`src/frame.rs`), `crates/cadio-app/` (`src/agent/`, `src/session/`, `src/shell/`, `tests/`), `openspec/changes/upgrade-source-link-and-patch-workbench/`.
- Preserves `docs/architecture.md` crate dependency direction (`just ui-layering`), design-token/type-scale hygiene (`just ui-tokens`, `just ui-type`), `agent-surface` closed-schema parity (zero new path-taking commands, preserving `the_scoped_commands_are_the_reviewed_ones`), document program replay compatibility (`cadio-model`, `cadio-kernel`, `cadio-exchange` untouched), fixed chrome heights (`112 px` top, `66 px` bottom), and all existing Wave 1–10 handles and tests.

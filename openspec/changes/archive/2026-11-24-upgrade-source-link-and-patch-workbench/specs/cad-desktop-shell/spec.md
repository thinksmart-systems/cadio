# Cad desktop shell

## Purpose

Define observable Wave 11 source-linking, live non-mutating source parameter preview,
reviewable 3D patch diff workbench, interactive agent timeline, and structured P5
refusal recovery requirements strictly scoped to `crates/cadio-app/`,
`crates/cadio-viewer/`, and `crates/cadio-design/`, while leaving `cadio-model`,
`cadio-kernel`, `cadio-exchange`, `theme.rs`, and fixed chrome heights (`112 px` top,
`66 px` bottom) untouched.

## ADDED Requirements

### Requirement: Viewport × Source Bidirectional Selection and Hover Linking

Selecting a body or face in the 3D viewport SHALL highlight and scroll its owning source
line (`source:line:{n}`) into view in `text_pane` or active `design_pane` (descending
through `Session::face_owner` for boolean/derived faces), and hovering a source line
(`source:line:{n}`) SHALL highlight the corresponding 3D body(ies) in the viewport
non-mutatingly without altering committed selection, revision, or undo history.

#### Scenario: Viewport body or boolean-face selection highlights and scrolls owning source line

- **WHEN** a user selects a committed body or picks a face on a boolean/derived body in the 3D viewport with `text_pane` open or a `cadio-design` project open in `design_pane`
- **THEN** the owning source line handle `source:line:{n}` (resolving to the operand statement's source line via `Session::face_owner` for boolean faces, or the creating record line in `text_pane`) highlights with theme accent tokens and scrolls into the visible viewport of the scrollable lines container
- **AND** design features generated inside a Rust `for` loop reveal and highlight the owning loop line (`loop_line`) without misattributing a single-instance line

#### Scenario: Hovering a source line highlights its 3D body without mutating selection or history

- **WHEN** the pointer hovers over `source:line:{n}` in `text_pane` or `design_pane` (or `ui.source_hover { line: Some(n) }` executes) and subsequently moves off the line
- **THEN** the owning 3D entity(ies) render with non-mutating hover preselection highlighting on both GPU (`viewport_highlights`) and CPU fallback (`sheet()`) paths while `Selection::picks()`, `session.revision()`, `session.undo_depth()`, and `session.is_dirty()` remain unchanged
- **AND** moving off the line or calling `ui.source_hover { line: None }` clears the source-hover highlight immediately without disturbing committed picks

### Requirement: Live Non-Mutating Source Numeric Literal Scrubbing and Preview

Numeric literals inside Document Program record lines in `text_pane`
(`source:literal:{line}:{nth}`) SHALL support interactive drag scrubbing and inline
numeric editing backed by `TaskPreviewCache` scratch evaluation, previewing updated 3D
geometry or pre-commit refusals live without mutating document revision or undo history,
committing in one undoable step on release or `Enter`, and reverting cleanly on `Escape`.

#### Scenario: Scrubbing a numeric literal previews 3D geometry live, commits in one step, and reverts on Escape

- **WHEN** `text_pane` is open on a Document Program and a user drags or edits `source:literal:{line}:{nth}` via pointer scrub or `ui.source_scrub` with `commit: false`
- **THEN** `TaskPreviewCache` evaluates the modified candidate program in a non-mutating scratch replay (`program::replay`), updating the 3D viewport preview geometry while `session.revision()`, `session.undo_depth()`, and `session.is_dirty()` remain unchanged
- **AND** releasing the drag or pressing `Enter` (`commit: true`) commits the edit as one undoable step (`doc.undo` restores both the previous 3D solid and the previous Document Program text), whereas pressing `Escape` (`ui.source_scrub_cancel`) restores the original `text_buffer` and committed geometry with zero document mutation

#### Scenario: Impossible scrubbed parameters surface refusal highlights without corrupting the document

- **WHEN** a scrubbed numeric literal in `text_pane` produces a syntax error or kernel refusal (such as an oversized fillet radius or zero dimension)
- **THEN** `TaskPreviewCache` enters `Refused` state, `source:preview_status` displays the exact refusal message, the conflicting entity highlights in `Tokens::axis_x`, and releasing or cancelling never corrupts `Session` or records a broken undo step

### Requirement: Reviewable Agent Patch 3D Diff Workbench (`doc.patch` / `doc.apply_patch`)

Invoking `doc.patch { path }` SHALL enter a non-mutating Pending Patch Review state
surfaced in `diff_pane` and `patch:bar` with GPU and CPU 3D diff overlays (`Tokens::ok`
added, `Tokens::axis_x` removed wireframe/wash, `Tokens::warning` modified), structured
`ΔV`, face/edge, parameter, and drift readouts, and one-click Accept (`patch:accept` /
`diff:patch_accept`) and Reject (`patch:reject` / `diff:patch_reject` / `Escape`).

#### Scenario: Pending Patch Review visualizes added, removed, and modified bodies with deltas and drift state

- **WHEN** `doc.patch { path }` evaluates a valid same-unit patch adding one body, removing another body, and changing a parameter on a third body
- **THEN** `Session` revision, undo depth, and document state remain unchanged while `diff_pane` opens and both GPU (`gpu_frame()`) and CPU (`sheet()`) render green (`Tokens::ok`) highlights on added geometry, red (`Tokens::axis_x`) wireframe/wash on removed geometry, and amber (`Tokens::warning`) highlights on modified geometry
- **AND** `diff_pane` displays `diff:patch_delta_volume` (`ΔV`), `diff:patch_delta_faces`, `diff:patch_delta_edges`, and per-parameter `before → after` rows (`diff:row:{id}:{parameter}`), and if the open document subsequently mutates or the patch carries initial drift, `diff:patch_drift` surfaces the divergence and disables `Accept`

#### Scenario: Accept applies reviewed patch in one undoable step while Reject or Escape dismisses cleanly

- **WHEN** a clean Pending Patch Review (zero drift) is confirmed via `patch:accept` or `diff:patch_accept` (`ui.patch_accept`), vs. dismissed via `patch:reject`, `diff:patch_reject`, or `Escape` (`ui.patch_reject` / `ui.escape`)
- **THEN** `Accept` executes `doc.apply_patch` recording one undoable step so a subsequent `doc.undo` restores both pre-patch 3D bodies and pre-patch Document Program text, and clears the diff overlays
- **AND** `Reject` or `Escape` dismisses the Pending Patch Review and clears all 3D diff overlays without mutating `session.revision()`, `session.undo_depth()`, or `Selection::picks()`, while `Accept` on a drifted patch refuses cleanly and keeps the review open

### Requirement: Interactive Agent Journal Timeline with Filters, Locate, and Guarded Undo

`agent_pane` SHALL render an interactive timeline supporting category filter pills
(`agent:filter:all`, `agent:filter:mutations`, `agent:filter:refused`), per-entry
**Locate** (`agent:locate:{index}` selecting and framing the entry's target body via
`select.entity` + `view.zoom_feature`), and a guarded **Undo** button
(`agent:undo:{index}` via `ui.agent_undo`) enabled strictly for the latest reversible,
un-superseded agent mutation and refusing out-of-order undo cleanly.

#### Scenario: Agent timeline filters entries and locates target geometry

- **WHEN** the agent channel records a mix of read-only queries, mutating commands (such as `doc.create_body` or `doc.fillet`), and refused calls, and the user presses `agent:filter:mutations` or `agent:filter:refused`, then presses `agent:locate:{index}` on a mutating entry
- **THEN** `agent_pane` filters visible `agent:row:{index}` entries strictly to the chosen category (`agent:filter:all` restores all entries)
- **AND** activating `agent:locate:{index}` selects the target entity (`select.entity`) and frames its world bounds (`view.zoom_feature`) without mutating the document, while Locate on a deleted, hidden, or suppressed target refuses clearly

#### Scenario: Guarded Undo reverts only the latest un-superseded agent mutation and refuses out-of-order undo

- **WHEN** an agent applies mutation A (`rev 0 -> 1`) and `agent:undo:{index}` (`ui.agent_undo`) runs immediately vs. after a subsequent human or agent edit B (`rev 1 -> 2`)
- **THEN** when A is still the latest mutation (`entry.revision_after == session.revision()`), `ui.agent_undo` reverts A in one undo step (`doc.undo`) and advances revision so A cannot be double-undone
- **AND** once edit B moves `session.revision()` past A (`revision_after != session.revision()`), A's `agent:undo:{index}` control is disabled and invoking `ui.agent_undo` for A refuses cleanly with an out-of-order guard message without undoing B or corrupting history

### Requirement: Structured P5 Refusal Fallback Cards with Actionable Recovery

Kernel and session `Refused` outcomes SHALL render as structured actionable P5
refusal fallback cards (`outcome:refusal_card`, preserving `panel:refusal`) displaying
the exact refusal reason, affected command and entity, and concrete recovery actions
(`"Open in Task Card"`, `"Reduce parameter 50%"` when a positive numeric parameter
drove the refusal, `"Locate target"`, and `"Dismiss"`) aligned with `docs/roadmap.md` P5.

#### Scenario: Numeric refusal surfaces actionable recovery card and resolves via 50% reduction or Task Card

- **WHEN** a command with a positive numeric parameter (such as `doc.fillet` with an oversized `radius` or `doc.shell` with an oversized `wall`) is refused by the kernel or session
- **THEN** `outcome:refusal_card` renders alongside `panel:refusal` displaying the exact refusal sentence, affected command (`outcome:refusal:command`), affected entity (`outcome:refusal:entity`), and enabled recovery controls `outcome:refusal:open_task`, `outcome:refusal:reduce_50`, `outcome:refusal:locate`, and `outcome:refusal:dismiss`
- **AND** pressing `outcome:refusal:reduce_50` halves the numeric parameter and re-evaluates/applies the command (resolving the refusal on valid geometry or updating the card with the reduced value), pressing `outcome:refusal:open_task` opens `ui.task` pre-filled with the failed parameters, pressing `outcome:refusal:locate` selects and frames the target body, and pressing `outcome:refusal:dismiss` (`ui.dismiss_refusal`) clears the refusal card without mutating the document

#### Scenario: Non-numeric or targetless refusals omit inapplicable recovery controls cleanly

- **WHEN** a command refuses without a positive numeric parameter or without a valid scene target (such as `doc.delete_features` with nothing selected or `doc.import_step` on a missing file)
- **THEN** `outcome:refusal_card` displays the exact refusal reason and `"Dismiss"` (`outcome:refusal:dismiss`) while omitting `"Reduce parameter 50%"` (and `"Locate target"` when no drawn target exists) rather than offering inapplicable or fabricated edits

## ADDED Requirements

### Requirement: Persisted construction datum planes and axes referenced by modeling commands

The session and registry SHALL provide path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.create_datum_plane` (`DATUM_PLANE`) and `doc.create_datum_axis` (`DATUM_AXIS`), persisting named non-solid datums in `.cadio` and resolving them by name in `doc.loft`, `doc.draft`, `doc.mirror`, and `doc.create_profile`.

#### Scenario: Create, persist, replay, and reference named datum planes and axes

- **WHEN** `doc.create_datum_plane` and `doc.create_datum_axis` create named construction datums referenced by `doc.loft`, `doc.draft`, `doc.mirror`, or `doc.create_profile`, and the document is saved via `doc.save` and reopened or replayed
- **THEN** the datums persist canonically in `.cadio`, contribute zero solid volume or mesh-closure edges, resolve deterministically in each referencing command, revert cleanly in one `doc.undo` step, and refuse unknown or degenerate datum parameters without mutating `Session`

### Requirement: General edge-chain fillet, chamfer, variable fillet, and observe.tangent_chain commands

The registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.chamfer`, upgraded `doc.fillet` (with `edges`/`seed_edge`/`tangent_chain` and legacy vertical fallback), `doc.fillet_variable`, and read-only `observe.tangent_chain`, preserving `the_scoped_commands_are_the_reviewed_ones`.

#### Scenario: Chamfer, edge-chain fillet, variable fillet, and observe tangent chain with 1-step undo

- **WHEN** `observe.tangent_chain` (`cadio_kernel::blend::propagate_tangent_chain`) queries a seed edge and `doc.chamfer` (`chamfer_edges`), upgraded `doc.fillet` (`fillet_edges` or legacy `fillet_vertical_edges`), or `doc.fillet_variable` (`fillet_edge_variable`) modifies a solid body
- **THEN** `observe.tangent_chain` returns ordered chain edges without mutating `Session::revision()`, `undo_depth()`, or `is_dirty()`, each mutating blend builds valid B-Rep geometry persisted in `.cadio` and reverted in one `doc.undo` step, legacy vertical `doc.fillet` records replay identically, and all commands declare `.off_tile()`, `additionalProperties: false`, and zero path parameters

### Requirement: Draft, curve sweep, loft, and general_fuse boolean fallback with atomic persistence

The registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.draft`, upgraded `doc.sweep` (`sweep_along_curve` with legacy polyline compatibility), and `doc.loft` with `.cadio` persistence and 1-step undo/redo, and SHALL fall back to `general_fuse` in `doc.boolean` on `KernelError::Unsupported`.

#### Scenario: Persist and undo draft, sweep, loft, and general_fuse boolean fallback in one step

- **WHEN** `doc.draft` (`draft_faces`), `doc.sweep` (`sweep_along_curve`), `doc.loft` (`loft_sections`), or a `doc.boolean` pair hitting `KernelError::Unsupported` on the analytic path executes, saves to `.cadio`, reloads, and runs `doc.undo` / `doc.redo`
- **THEN** each command produces valid B-Rep geometry, saves and replays deterministically in `.cadio`, commits and reverts in one atomic undoable step, and leaves the document unchanged on kernel refusal

### Requirement: Ribbon M4 stack tiles with curated CadioIcon and fixed chrome across resolutions

`MODEL_SECTIONS` SHALL pack `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` cleanly into 2-row `stack` slots backed by path-free `.off_tile()` triggers/commands and curated `CadioIcon` variants (zero `IconName`), fitting `1280×720`, `1440×900`, and `3840×2160` with fixed `112 px` / `66 px` chrome.

#### Scenario: Render Chamfer, Draft, Sweep, Loft, and Datum Ribbon tiles cleanly across resolutions

- **WHEN** the desktop shell renders the `Model` Ribbon tab at `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) in dark and light themes
- **THEN** `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` tiles render inside 2-row `stack` slots with curated 16×16 inline SVG `CadioIcon` glyphs (zero `IconName`), zero pairwise toolbar overlap, zero horizontal overflow or vertical clipping, and invariant `112 px` top (`viewport.y == 122 px`) and `66 px` bottom chrome

### Requirement: Interactive task:chamfer, task:draft, and task:loft cards in panel:properties

The registry and `panel:properties` SHALL provide path-free `.off_tile()` triggers (`ui.begin_chamfer`, `ui.begin_draft`, `ui.begin_loft`) mounting interactive `task:chamfer`, `task:draft`, and `task:loft` cards committing in one atomic undoable step, retaining state on refusal, and cancelling cleanly on `Escape`.

#### Scenario: Open, edit, refuse-retain, cancel, and commit task:chamfer, task:draft, and task:loft cards

- **WHEN** a user opens `task:chamfer`, `task:draft`, or `task:loft` from the Ribbon or command call, adjusts target/edge/face/section/datum/numeric parameters, encounters a kernel refusal vs. commits valid inputs, or presses `Escape`
- **THEN** a kernel refusal keeps the task card open with its entered parameters and visible refusal reason, committing executes `doc.chamfer` / `doc.draft` / `doc.loft` in one undoable step and closes the card, and `Escape` or cancel dismisses the card without mutating the document or fixed shell chrome

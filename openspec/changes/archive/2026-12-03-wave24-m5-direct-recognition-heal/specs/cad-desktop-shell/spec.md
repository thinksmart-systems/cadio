## ADDED Requirements

### Requirement: Path-free direct B-Rep modeling, recognition, defeaturing, and healing commands in cadio-app

The command registry SHALL register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `doc.defeature`, `doc.heal`, and read-only `observe.recognize_features` (preserving `the_scoped_commands_are_the_reviewed_ones`), with 1-step atomic undo/redo, `.cadio` persistence, and structured closure refusals.

#### Scenario: Execute direct push-pull edits, recognition, defeaturing, and healing atomically over the command surface

- **WHEN** a user or agent invokes `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `observe.recognize_features`, `doc.defeature`, or `doc.heal` on a solid body
- **THEN** `observe.recognize_features` returns deterministic `FeatureReport` data without mutating `Session`, each `doc.*` command updates the body via `cadio_kernel::{direct, recognition, heal}`, `doc.heal` reports `sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`, and `closed_after`, `doc.undo` reverts each mutation in 1 step and `doc.redo` restores it, and `.cadio` save/reload replays identical topology
- **AND** requests outside kernel closure (non-solid body, non-analytic surface, collapsing offset, inverted edge, inward replacement sense, or unhealable feature boundary such as a multi-support fillet) refuse cleanly with zero document mutation

### Requirement: Ribbon Direct trigger and interactive task:push_pull card preserving fixed chrome

The registry and desktop shell SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `ui.begin_push_pull` opening `task:push_pull` (`Offset`, `Move`, `Delete`, live preview, 1-step commit, `Escape` cancel), triggered from a Ribbon `Direct` tile (`toolbar:ui.begin_push_pull`) using curated `CadioIcon` (zero `IconName`) and fitting `1280×720`–`3840×2160` (`112 px` / `66 px` chrome).

#### Scenario: Launch Direct task:push_pull from Ribbon at 1280x720 to 3840x2160, preview, and commit or cancel

- **WHEN** the desktop shell renders at `1280×720`, `1440×900`, and `3840×2160`, and a user activates `toolbar:ui.begin_push_pull` (or `ui.begin_push_pull`), adjusts `Offset`/`Move`/`Delete` parameters, and either confirms or presses `Escape`
- **THEN** `toolbar:ui.begin_push_pull` renders using `CadioIcon` (zero `IconName`) with zero horizontal overflow, zero tile overlap, and invariant `112 px` top (`viewport.y == 122 px`) and `66 px` bottom chrome
- **AND** `task:push_pull` shows live non-mutating preview and refusal feedback, confirming commits `doc.offset_faces`/`doc.move_faces`/`doc.delete_faces` in 1 undo step, and `Escape` cancels cleanly without mutating the document

### Requirement: Inspector RECOGNIZED FEATURES section and conditional Heal action for open bodies

`panel:properties` SHALL render a `RECOGNIZED FEATURES` section (`inspector:recognized_features`) with `Detect` (`observe.recognize_features`) and per-feature `Remove` (`doc.defeature`) controls, and SHALL conditionally render a `Heal` button (`inspector:heal` -> `doc.heal`) when the active body has open edges, displaying `HealReport` counts and `closed_after`.

#### Scenario: Detect and remove recognized features and conditionally heal an open imported body in Inspector

- **WHEN** `panel:properties` inspects a solid with bores/chamfers/pockets or an imported body reporting open edges
- **THEN** activating `inspector:recognized_features:detect` runs `observe.recognize_features` and lists detected features with per-feature `inspector:recognized_features:remove:{i}` controls wired to `doc.defeature`
- **AND** `inspector:heal` appears whenever the active body has open edges (`!closed` / `open_edges > 0`), hides when the body is closed (or remains absent for closed solids before healing), and activating `inspector:heal` runs `doc.heal` in 1 undoable step and displays `HealReport` counts (`sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`) and `closed_after`

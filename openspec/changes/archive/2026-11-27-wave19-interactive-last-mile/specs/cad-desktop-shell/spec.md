## ADDED Requirements

### Requirement: B-Rep face anchor derivation and doc.mate_from_picks command

`derive_topology_anchor` SHALL extract local `TopologyAnchor` frames directly from B-Rep planar and cylindrical faces, and the registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.mate_from_picks` (`{ id, parent_entity, parent_face, child_entity, child_face, kind }`).

#### Scenario: Derive anchors from planar and cylindrical B-Rep faces and create a mate in one undo step

- **WHEN** `doc.mate_from_picks` targets valid planar or cylindrical faces on two occurrences with a valid `MateKind`
- **THEN** `derive_topology_anchor` computes both `TopologyAnchor` frames from B-Rep `SurfaceDef::{Plane, Cylinder}` geometry and inserts the mate atomically in one undoable step
- **AND** `doc.mate_from_picks` declares `.off_tile()`, `additionalProperties: false`, and zero host path fields without breaking `the_scoped_commands_are_the_reviewed_ones`

#### Scenario: Refuse unsupported surface kinds or missing face picks without mutating the document

- **WHEN** `derive_topology_anchor` or `doc.mate_from_picks` targets a non-planar/non-cylindrical surface, unknown occurrence, or out-of-range face index
- **THEN** the call refuses with an explanatory diagnostic naming the entity or face and leaves the document, mate list, and undo history unchanged

### Requirement: Interactive 2-pick ui.mate_wizard and inspector:mate_wizard card

The registry and Inspector SHALL provide path-free `.off_tile()` `ui.mate_wizard` entering a 2-pick interactive face-selection workflow and mounting `inspector:mate_wizard` to choose `MateKind` and commit via `doc.mate_from_picks` or cancel cleanly.

#### Scenario: Complete 2-pick mate wizard flow and cancel cleanly on Escape

- **WHEN** `ui.mate_wizard` activates, the user picks a parent face and a child face in the 3D viewport, chooses a `MateKind` in `inspector:mate_wizard`, and commits (or presses `Escape` to cancel)
- **THEN** committing executes `doc.mate_from_picks` in one undoable step, updates child placement via `solve_mate_tree`, and closes `inspector:mate_wizard`
- **AND** cancelling or pressing `Escape` exits the 2-pick wizard without mutating the document or chrome heights (`112 px` / `66 px`)

### Requirement: Sketch trim, mirror, project_picked commands and sketch:bar controls

The registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `sketch.trim`, `sketch.mirror`, and `sketch.project_picked`, and `sketch:bar` SHALL expose `Trim` (`sketch:tool:trim`), `Mirror` (`sketch:tool:mirror`), and `Proj` (`sketch:project_pick`) preserving `1280×720` / `3840×2160` zero HUD overlap and `112 px` / `66 px` fixed chrome.

#### Scenario: Trim, mirror, and project picked 3D feature edges/faces inside active sketch

- **WHEN** a user invokes `sketch.trim`, `sketch.mirror`, or `sketch.project_picked` (or activates `sketch:tool:trim`, `sketch:tool:mirror`, `sketch:project_pick` on `sketch:bar`)
- **THEN** `sketch.trim` splits/trims the targeted segment at intersections, `sketch.mirror` reflects selected sketch geometry across the reference segment, and `sketch.project_picked` projects picked 3D feature faces/edges as dashed reference geometry excluded from extrusion
- **AND** invalid targets or non-projectable picks refuse cleanly without mutating active sketch points or document history

#### Scenario: Extended sketch:bar preserves multi-resolution HUD isolation and fixed chrome

- **WHEN** `sketch:bar` renders `sketch:tool:trim`, `sketch:tool:mirror`, and `sketch:project_pick` at `1280×720` (`1×`) and `3840×2160` (`2×`)
- **THEN** `sketch:bar`, `viewport:compass`, and `viewport:nav` maintain zero pairwise bounding-box overlap and fixed top (`112 px`) and bottom (`66 px`) chrome heights stay unchanged

### Requirement: Formula strings in sketch dimension and radius inputs binding parameters

Sketch dimension and radius inputs (`sketch.input` / `sketch:typed`) SHALL accept `=<expr>` formula strings (such as `=plate_w / 2`), resolve them against `Session::evaluated_parameters()`, apply the evaluated value, and record `! bind` upon `sketch.close`.

#### Scenario: Resolve sketch formula input via evaluated_parameters and persist ! bind on close

- **WHEN** a user enters `=plate_w / 2` into a sketch distance or radius input where `plate_w` exists in `evaluated_parameters` and commits via `sketch.close`
- **THEN** the sketch dimension/radius immediately evaluates to `plate_w / 2`, `sketch.close` records `! bind` targeting that parameter in the Document Program alongside the created/edited profile, and subsequent parameter updates recompute the geometry
- **AND** unknown parameter names, malformed formulas, or non-positive/non-finite results refuse cleanly without losing the open sketch

### Requirement: Multi-line cursor, selection, clipboard, and hot-reload in source:rust:edit

`source:rust:edit` SHALL track UTF-8 safe `rust_cursor` and `rust_anchor` selection, supporting `ArrowLeft/Right/Up/Down`, `Home/End`, `Shift+Arrow/Home/End`, `Backspace/Delete`, auto-indent `Enter`, `Tab` (4 spaces), `Ctrl+A/C/X/V`, `Ctrl+Enter` apply + hot reload, and click-to-position cursor.

#### Scenario: Navigate, select, indent, copy/paste, click-position, and Ctrl+Enter hot-reload Rust DSL

- **WHEN** `source:rust:edit` is active and the user clicks line `(L, col)`, navigates with `Arrow*`/`Home`/`End` or `Shift+` range selection, types `Enter`/`Tab`/`Backspace`/`Delete` or `Ctrl+A/C/X/V`, and triggers `Ctrl+Enter`
- **THEN** `rust_cursor` and `rust_anchor` update cleanly on UTF-8 boundaries, `Enter` preserves leading indentation, `Tab` inserts 4 spaces, clipboard shortcuts copy/cut/paste the selected span, and `Ctrl+Enter` runs `doc.apply_rust_dsl` hot reload atomically without dropping diagnostics on error

### Requirement: Token-based Rust DSL syntax highlighting preserving AST literal and lock badges

`source:rust` SHALL render syntax-highlighted Rust DSL tokens derived strictly from `Tokens` fields (zero hardcoded colors) while preserving `source:rust:literal:*` scrub pills, `source:rust:lock:*` badges, and Strict AST Ownership enforcement.

#### Scenario: Render theme-tokenized Rust syntax highlighting alongside AST literal/lock badges

- **WHEN** the `Rust DSL` pane renders L1/L2/L3 source in dark or light theme (`Tokens`)
- **THEN** keywords, types/builders, numeric literals, strings, comments, and operators color exclusively from `Tokens` with zero raw color literals (`just ui-tokens` passes)
- **AND** `source:rust:literal:*` writable scrub pills, `source:rust:lock:*` read-only badges, and Strict AST Ownership refusals on `FormulaLocked`/`LoopLocked` targets remain intact

# Cad desktop shell

## Purpose

Define observable Wave 13 persistent parametric 2D sketch constraints strictly
scoped to `crates/cadio-app/` (`src/session/`, `src/shell/`, `tests/`): promoting
a pure-Rust 9-constraint solver to `session::sketch_constraints`, persisting
constraints in the Document Program via recorded closed-schema `.off_tile()`
`doc.set_constraints` (integrated with replay, `ui.rebuild_async`,
`doc.compare`, `doc.patch`, and `observe.document`), eliminating ephemeral
`Shell::sketch_constraints` with 1-step `sketch.close` undo coalescing,
extending `sketch:bar` and canvas glyphs while keeping `1280×720`
zero-HUD-overlap and `112 px` / `66 px` fixed chrome, linking
`doc.set_constraints` lines bidirectionally in `text_pane` with live
non-mutating `ui.source_scrub`, and closing with live visual QA across
`1280×720` and `3840×2160`, while leaving `cadio-model`, `cadio-kernel`,
`cadio-exchange`, `cadio-viewer`, `cadio-design`, `theme.rs`, and
`scoped_commands` untouched.

## MODIFIED Requirements

### Requirement: Lightweight 2D Geometric Constraints with Iterative Projection Solver, Glyphs, and Status Badge

Within `crates/cadio-app/` (without modifying `cadio-model`, `cadio-kernel`,
`cadio-exchange`, `cadio-viewer`, or `cadio-design`), the sketch HUD and
`sketch.constrain` SHALL support all nine 2D constraints — `Horizontal`,
`Vertical`, `Equal`, `Concentric`, `Distance(f64)`, `Parallel`, `Perpendicular`,
`Fixed`, and `Tangent` — enforced by a pure-Rust iterative projection solver
during vertex drags and edits, displaying on-canvas glyphs (`H`, `V`, `=`, `◉`,
distance value, `∥`, `⊥`, `Fix`, `T`) and an under-/fully-/over-constrained
status badge in `sketch:bar`.

#### Scenario: Assigning 2D constraints enforces invariants during vertex drags and updates glyphs and DOF badge

- **WHEN** constraints (`Horizontal`, `Vertical`, `Equal`, `Concentric`, `Distance(f64)`, `Parallel`, `Perpendicular`, `Fixed`, `Tangent`) are assigned via `sketch:bar` controls or `sketch.constrain` and a vertex is subsequently dragged or moved via `sketch.move_vertex`
- **THEN** the iterative projection solver converges constrained vertices/arcs within `1e-6` tolerance (or surfaces `"Over-constrained"` cleanly without `NaN` when contradictory), preserves Wave 10 DOF assertions in `shell_ux_wave10.rs` (where unpinned `H+V+H+V+Distance(w)+Distance(h)` retains 2 translational DOF as `UnderConstrained(2)` while adding `Fixed` eliminates translation to `FullyConstrained` / `0 DOF`), on-canvas constraint glyphs (`sketch:constraint:{idx}` rendering `H`, `V`, `=`, `◉`, distance value, `∥`, `⊥`, `Fix`, or `T`) track the updated geometry anchors, and `sketch:constraint_status` updates deterministically between `"Under-constrained"`, `"Fully constrained"`, and `"Over-constrained"` based on constraint Jacobian rank (`2 * V - rank(J)`)

#### Scenario: Extended sketch:bar controls and canvas glyphs preserve 1280x720 zero-HUD-overlap and fixed chrome invariants

- **WHEN** `sketch:bar` mounts all 9 constraint controls (`sketch:constrain:{h,v,eq,concentric,dist,parallel,perpendicular,fixed,tangent}`) with active `∥`, `⊥`, `Fix`, and `T` canvas glyphs at `1280×720` (`1×`) and `3840×2160` (`2×`)
- **THEN** `sketch:bar`, `viewport:compass`, and `viewport:nav` remain pairwise disjoint inside the viewport and fixed top (`112 px` token sum) and bottom (`66 px`) shell chrome heights do not grow

#### Scenario: Invalid constraint assignments refuse clearly without altering sketch geometry

- **WHEN** `sketch.constrain` specifies an out-of-range segment/vertex index, non-positive or non-finite `Distance`, non-finite or half-specified `Fixed` coordinates, `Equal`/`Parallel`/`Perpendicular` across mismatched straight/arc geometry or identical segments, `Concentric` on non-arc segments, or `Tangent` without one straight `line` and one non-collinear `arc` segment
- **THEN** `sketch.constrain` returns a clear refusal naming the incompatibility and leaves existing sketch vertices, arcs, and constraints unchanged

## ADDED Requirements

### Requirement: Pure-Rust 9-constraint 2D solver promoted to session::sketch_constraints

`crates/cadio-app/src/session/sketch_constraints.rs` SHALL own the pure-Rust 2D
constraint types and solver with zero `gpui`, `winit`, `wgpu`, or `raw_window`
dependencies (`just ui-layering`), retaining
`crates/cadio-app/src/shell/sketch_constraints.rs` as a thin re-export during
transition.

#### Scenario: session::sketch_constraints compiles free of windowing dependencies and solves all 9 kinds

- **WHEN** `just ui-layering` and `session::sketch_constraints` unit tests inspect module dependencies and evaluate `Parallel`, `Perpendicular`, `Fixed`, `Tangent`, and all 5 Wave 10 constraints
- **THEN** `crates/cadio-app/src/session/` contains zero `gpui`, `winit`, `wgpu`, or `raw_window` references, `shell::sketch_constraints` re-exports `session::sketch_constraints`, unpinned `H+V+H+V+Distance(w)+Distance(h)` reports `UnderConstrained(2)` while adding `Fixed` reaches `FullyConstrained (0 DOF)`, explicit `anchored_vertices` tests continue passing unchanged, and `Parallel`/`Perpendicular`/`Tangent` converge within `1e-6` (and report `OverConstrained` with finite coordinates on conflicts)

### Requirement: First-class Document Program persistence via recorded doc.set_constraints

Without modifying `cadio-model`, `session::Feature` SHALL persist
`sketch_constraints` (`Session::sketch_constraints`, `Session::set_constraints`),
and the registry SHALL register closed-schema `.recorded()`,
`.on_selection("id")`, `.off_tile()` command `doc.set_constraints` storing
tagged JSON constraint objects in canonical `.cadio` text across replay,
`doc.compare`, `doc.patch`, and `observe.document`.

#### Scenario: doc.set_constraints persists tagged constraints, drives 3D geometry, replays, diffs, patches, and clears cleanly

- **WHEN** `doc.set_constraints { id, constraints }` attaches valid constraints (`{"kind":"distance","a":0,"b":1,"value":40.0}`, `{"kind":"fixed","vertex":0,"x":0.0,"y":0.0}`, `{"kind":"concentric","a":...,"b":...}`, `{"kind":"tangent","line":...,"arc":...}`, etc.) to a `doc.create_profile` feature, followed by `doc.save` -> `doc.open` / `doc.load_text` / `program::replay` / `ui.rebuild_async`, `doc.compare`, `doc.patch` / `doc.apply_patch`, `observe.document`, and `doc.set_constraints { id, constraints: [] }`
- **THEN** `.cadio` canonical text records readable tagged JSON constraint objects, `Session::set_constraints` re-solves the profile and rebuilds the 3D `Body` (so changing a constraint via `doc.set_constraints` or accepting a `doc.patch` drives 3D geometry and volume deltas), `doc.compare` surfaces `"constraints"` changes, `observe.document` publishes `FeatureInfo::constraints` (`skip_serializing_if = "Vec::is_empty"`), clearing with `constraints: []` removes stored constraints cleanly, and `the_scoped_commands_are_the_reviewed_ones` + closed schemas hold

#### Scenario: Over-constrained, invalid-geometry, or non-profile doc.set_constraints calls refuse without mutation

- **WHEN** `doc.set_constraints` targets an unknown feature ID, a non-profile feature (`doc.create_body`, `doc.create_cylinder`, or fixture), `OverConstrained` constraints, out-of-range/incompatible constraints, or solved vertices producing an invalid/self-crossing profile
- **THEN** `doc.set_constraints` refuses with an explanatory error leaving `Session::features()`, `Session::sketch_constraints(id)`, `revision()`, `undo_depth()`, `is_dirty()`, and `program()` completely unchanged

### Requirement: Persistent sketch constraints across sketch.edit, sketch.close, and 1-step undo coalescing

`Shell` SHALL remove ephemeral `Shell::sketch_constraints`, `sketch.edit` SHALL
load persisted constraints from `Session::sketch_constraints(id)`, and
`sketch.close` SHALL persist or clear constraints via `doc.set_constraints`
grouped with `doc.create_profile` or `doc.set_params` through
`Session::coalesce_last_undo_step` as a single undoable step.

#### Scenario: Closing a constrained sketch and re-editing persists across reopen and reverts in one undo step

- **WHEN** a user draws or edits a profile with constraints, commits via `sketch.close`, opens a new session from `doc.save` -> `doc.open`, re-enters `sketch.edit { id }`, and later invokes `doc.undo` followed by `doc.redo`
- **THEN** `sketch.close` commits geometry and `doc.set_constraints` in **one** undo step (`undo_depth` increases by `1`), `sketch.edit` loads all persisted constraints (without relying on `Shell::sketch_constraints`) across both in-session re-edit and saved-file reopen, clearing all constraints and closing updates `doc.set_constraints` with `[]`, `doc.undo` reverts both the geometry edit/creation and persisted constraints in one step, and `doc.redo` restores both geometry and persisted constraints cleanly

### Requirement: Bidirectional text_pane feature linking and live source scrub for doc.set_constraints

`text_pane` SHALL bidirectionally link `doc.set_constraints` lines
(`source:line:{n}`) with their owning feature and SHALL expose live
non-mutating `ui.source_scrub` on `Distance` (`value`) and `Fixed` (`x`, `y`)
scalar numeric literals (`source:literal:{line}:{nth}`) driving the 3D preview
solid live via `TaskPreviewCache`.

#### Scenario: Selecting feature highlights doc.set_constraints line, hovering highlights body, and scrubbing Distance/Fixed drives 3D preview

- **WHEN** `text_pane` is open on a Document Program containing a `doc.create_profile` feature and its `doc.set_constraints` record, the user selects the feature in the 3D viewport, hovers the `doc.set_constraints` `source:line:{n}`, and scrubs a `Distance` (`value`) or `Fixed` (`x`/`y`) `source:literal:{line}:{nth}` pill via `ui.source_scrub { commit: false }` vs. `commit: true` or `Escape`
- **THEN** selecting the feature highlights both the creating line and its `doc.set_constraints` line in `text_pane`, hovering the `doc.set_constraints` line highlights the owning 3D body non-mutatingly without changing selection/revision/undo, scrubbing `Distance` or `Fixed` literals updates the 3D preview solid live while keeping `session.revision()`, `session.undo_depth()`, and `session.is_dirty()` untouched (excluding topology index integers from scrub pills), an `OverConstrained` or invalid scrub surfaces `source:preview_status` with `Tokens::axis_x` highlights, `commit: true` commits in one undo step, and `Escape` (`ui.source_scrub_cancel`) reverts cleanly

### Requirement: Wave 13 live visual QA verification across 1280x720 and 3840x2160

Before closing Wave 13, live `CADIO_AGENT=1` desktop smoke sessions at
`1280×720` (`1×`) and `3840×2160` (`2×`) SHALL visually verify the 9-constraint
`sketch:bar` controls, crisp `∥`, `⊥`, `Fix`, `T` canvas glyphs, persisted
constraints surviving `doc.save` → `doc.open`, 1-step `doc.undo`/`doc.redo`,
and live `text_pane` `ui.source_scrub` on a `doc.set_constraints` literal with
zero HUD overlap and invariant `112 px` / `66 px` chrome.

#### Scenario: Live multi-resolution visual QA records executed build, GPU, compositor, and screenshot inspection

- **WHEN** Wave 13 QA builds `cadio` from the Wave 13B commit and executes driver-driven and manual-interaction sessions at `1280×720` and `3840×2160`
- **THEN** visually inspected screenshots confirm crisp `∥`, `⊥`, `Fix`, `T` glyphs, zero HUD/chrome overlap, `doc.save` → `doc.open` constraint persistence, 1-step undo/redo, and live constraint literal scrub 3D preview, with exact build SHA, GPU adapter, compositor, and session results recorded in the change tasks and test suites

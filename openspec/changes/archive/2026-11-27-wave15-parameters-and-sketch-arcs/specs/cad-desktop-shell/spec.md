## ADDED Requirements

### Requirement: Sketch ConstraintKind::Radius solver, glyph, and sketch:bar control

`session::sketch_constraints` SHALL implement `ConstraintKind::Radius { arc, value }` as the tenth 2D constraint with `R{value:.1}` canvas glyphs, Jacobian DOF accounting, and iterative circumcircle convergence, exposed on `sketch:bar` without breaking `112 px` / `66 px` chrome.

#### Scenario: Apply Radius constraint to an arc and verify convergence, DOF, and persistence

- **WHEN** `ConstraintKind::Radius { arc, value }` is applied via `sketch.constrain` or `sketch:bar` and committed via `sketch.close`
- **THEN** the solver adjusts the arc circumcircle to radius `value` within `1e-6`, updates Jacobian DOF rank, renders `R{value:.1}` on the canvas, and persists `{"kind":"radius","arc":...,"value":...}` via `doc.set_constraints` across `doc.save` / `doc.open` and 1-step `doc.undo`

#### Scenario: Refuse invalid or geometrically impossible Radius constraints

- **WHEN** `Radius` specifies a non-positive or non-finite value, an out-of-range or non-arc segment, or `2 * radius < chord` while arc endpoints are pinned
- **THEN** the solver or command refuses cleanly with a diagnostic reason and leaves sketch points, arcs, and document untouched

### Requirement: 3D edge reference projection and sketch trim/mirror utilities

The shell SHALL provide closed-schema, path-free `sketch.project_reference` projecting 3D linear and circular edges onto the active sketch plane as dashed reference geometry, a `Project 3D` control on `sketch:bar`, and pure-Rust segment trim and point-mirror sketch utilities.

#### Scenario: Project 3D linear and circular edges as sketch reference geometry

- **WHEN** `sketch.project_reference` or `Project 3D` on `sketch:bar` projects a visible 3D linear edge or coplanar circular edge onto the active sketch plane
- **THEN** linear edges project to `ProjectedSegment` and coplanar circles project to `ProjectedCircle` dashed reference geometry usable for snapping and `Concentric` constraints without extruding solid walls

#### Scenario: Trim intersecting segments and mirror sketch points cleanly

- **WHEN** the trim utility splits or trims a sketch segment at intersections or the mirror utility reflects points across a reference line
- **THEN** resulting coordinates are finite and geometrically exact, while unknown projection targets or invalid trim/mirror inputs refuse without mutating the sketch

#### Scenario: Extended sketch:bar Radius and Project 3D controls preserve chrome and HUD layout

- **WHEN** `sketch:bar` renders `Radius` and `Project 3D` controls alongside existing constraint controls at `1280×720` (`1×`) and `3840×2160` (`2×`)
- **THEN** `sketch:bar`, `viewport:compass`, and `viewport:nav` have zero pairwise bounding-box overlap and fixed top (`112 px` token sum) and bottom (`66 px`) chrome heights remain invariant

### Requirement: Closed-schema parameter commands and Unified Inspector parameters section

The registry SHALL expose `.off_tile()`, closed-schema, path-free `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, and `observe.parameters`, and the Unified Inspector Dock SHALL display `inspector:parameters` with evaluated values and formula badges on bound parameters.

#### Scenario: Set, bind, observe, and remove parameters with undo and formula badges

- **WHEN** `doc.set_parameter`, `doc.bind_parameter`, and `doc.remove_parameter` manage document parameters and bindings
- **THEN** each `doc.*` call records an undoable edit updating evaluated geometry, `observe.parameters` reports raw expressions, evaluated `f64` values, and bindings read-only, `inspector:parameters` lists parameters in the Unified Inspector Dock, and bound feature parameters show formula badges

#### Scenario: Parameter commands enforce closed schemas, zero paths, and clean refusals

- **WHEN** `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, or `observe.parameters` schemas are inspected or given cyclic expressions or missing targets
- **THEN** all four commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields (preserving `the_scoped_commands_are_the_reviewed_ones`), and invalid inputs refuse without mutating the document

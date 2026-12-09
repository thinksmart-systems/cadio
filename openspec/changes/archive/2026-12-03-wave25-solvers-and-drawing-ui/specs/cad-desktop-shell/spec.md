## ADDED Requirements

### Requirement: Closed-loop mate dragging (doc.drag_dof) and read-only observe.assembly_dof

The command registry SHALL expose path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.drag_dof` (`DRAG_DOF`, articulating an assembly occurrence or joint within active `AssemblySystem3` constraints) and read-only `observe.assembly_dof` returning free DOF count, Jacobian rank, residual, cycle presence, and `ConstraintStatus`.

#### Scenario: Drag an assembly DOF within closed-loop constraints and inspect observe.assembly_dof

- **WHEN** `observe.assembly_dof` and `doc.drag_dof` execute on an assembly with open or closed kinematic chains (such as a four-bar linkage)
- **THEN** `observe.assembly_dof` reports `dof`, `rank`, `residual`, `has_cycles`, and `status` without mutating `Session::revision()`, `undo_depth()`, or `is_dirty()`, `doc.drag_dof` moves connected occurrences consistently while maintaining loop residuals within tolerance (committing in one undoable step when committed), and unreachable or conflicting targets refuse without mutating placements
- **AND** both commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields without breaking `the_scoped_commands_are_the_reviewed_ones`

### Requirement: Reviewed path-scoped doc.import_subassembly command

The command registry SHALL register `#[serde(deny_unknown_fields)]` recorded command `doc.import_subassembly` (`IMPORT_SUBASSEMBLY`, declaring `"format": "path"` on `path`, added to `the_scoped_commands_are_the_reviewed_ones`) importing an external `.cadio` Document Program or `.step`/`.stp` assembly file as a reusable assembly definition and placed `Occurrence`, enforcing channel `allow_paths` policy before reading disk.

#### Scenario: Import external .cadio or STEP sub-assembly within allow_paths and refuse out-of-scope paths

- **WHEN** `doc.import_subassembly` executes with an allowed `.cadio` or `.step`/`.stp` path (and optional placement) vs. a disallowed/relative path or unknown JSON field
- **THEN** allowed sub-assemblies instantiate one reusable definition plus placed `Occurrence` counted cleanly by `observe.bom` in one undoable step (`doc.undo` / `doc.redo`), `the_scoped_commands_are_the_reviewed_ones` includes `"doc.import_subassembly"`, and disallowed paths, unit mismatches, or invalid files refuse cleanly without reading outside scope or mutating `Session`

### Requirement: Toggleable interactive 2D engineering drawing preview view (ui.drawing_view)

The desktop shell SHALL provide a toggleable 2D drawing canvas (`ui.drawing_view` + `View` tab `Drawing` tile `toolbar:ui.drawing_view`) rendering `cadio_kernel::hlr::build_engineering_drawing` with zoom/pan controls, optional hatched section view, and one-click PDF/SVG/DXF export while preserving `112 px` / `66 px` chrome (`1280×720`–`3840×2160`), zero `IconName`, and theme-token/type-scale hygiene.

#### Scenario: Toggle Drawing view from View ribbon, zoom/pan, toggle section, and export PDF/SVG/DXF within fixed chrome

- **WHEN** a user invokes `ui.drawing_view` or activates `toolbar:ui.drawing_view` on the `View` ribbon tab at `1280×720`, `1440×900`, or `3840×2160` in dark or light theme, adjusts zoom/pan or section toggle, and triggers one-click PDF/SVG/DXF export
- **THEN** the center viewport switches cleanly between the 3D scene and the interactive 2D `EngineeringDrawing` sheet showing orthographic/iso views, optional 45° hatched section view, `Linear`/`Ø` annotations, and `TitleBlock`, zoom/pan controls update the sheet transform cleanly, export buttons route to `doc.export_pdf`/`doc.export_svg`/`doc.export_dxf`, and `just ui-tokens`, `just ui-type`, zero `IconName`, and fixed `112 px` top / `66 px` bottom chrome invariants hold without clipping or overlap

### Requirement: 2D sketch closure commands (sketch.solve, sketch.add_spline, sketch.pattern_linear, sketch.pattern_circular, sketch.project_edge)

The command registry SHALL provide path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `sketch.solve` (solving mixed lines, arcs, and circles via `cadio_kernel::constraint::SketchSystem2`), `sketch.add_spline` (adding a spline curve by control points/degree), `sketch.pattern_linear`, `sketch.pattern_circular`, and `sketch.project_edge` (projecting a 3D feature edge onto the active sketch plane as associative dashed reference geometry).

#### Scenario: Solve mixed sketch via SketchSystem2, add spline, pattern 2D entities, and project associative 3D edge

- **WHEN** an active sketch executes `sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, `sketch.project_edge`, and `sketch.solve`
- **THEN** `sketch.add_spline` appends a valid spline curve, `sketch.pattern_linear` and `sketch.pattern_circular` replicate sketch entities deterministically in `(u, v)`, `sketch.project_edge` projects the targeted 3D edge onto the active sketch plane as associative dashed reference geometry excluded from solid extrusion, `sketch.solve` solves mixed lines/arcs/circles via `SketchSystem2` reporting `dof`, `rank`, `residual`, and `status`, and invalid/non-finite parameters or unknown edge targets refuse without mutating sketch state

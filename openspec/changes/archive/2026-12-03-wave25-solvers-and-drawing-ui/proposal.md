# Change: Wave 25 Closed-Loop SO(3) Assembly Solver, Interactive 2D Drawing View, and 2D Sketch Closure

## Why

Waves 17–22 delivered tree-structured assembly mates (`cadio_model::mate::solve_mate_tree`), exact HLR section/annotation/title-block generation (`cadio_kernel::hlr::build_engineering_drawing`), pure-Rust PDF/SVG/DXF drawing export, and interactive planar sketching. Three capability gaps remain to close parametric assemblies, interactive 2D engineering drawing inspection, and 2D sketch authoring:

1. **Closed-loop SO(3) assembly solver & multi-file sub-assemblies (`cadio-model`, `cadio-app`)**: `cadio_model::mate::solve_mate_tree` only resolves acyclic mate trees and refuses cycles (`MateError::Cycle`) and multi-parent links (`MateError::MultipleParents`). Engineers cannot solve closed kinematic chains (such as four-bar linkages or triangular trusses), interactively drag a degree of freedom within solved constraints (`doc.drag_dof` / `observe.assembly_dof`), or compose reusable external `.cadio`/STEP sub-assemblies (`doc.import_subassembly`). Meanwhile `cadio_kernel::constraint::AssemblySystem3` already provides damped least-squares SO(3) solving and Jacobian rank/DOF diagnostics.
2. **Interactive 2D engineering drawing preview view (`cadio-app`)**: `build_engineering_drawing` and `observe.drawing_sheet` compute orthographic + isometric views, optional hatched section views, linear/`Ø` dimensions, and title blocks headlessly, but the desktop shell has no interactive 2D sheet canvas (`ui.drawing_view`) with zoom/pan controls and one-click PDF/SVG/DXF export triggered from the `View` ribbon tab.
3. **2D sketch closure (`cadio-app`, `cadio-model`)**: The desktop sketcher uses a local Gauss-Seidel constraint loop rather than `cadio_kernel::constraint::SketchSystem2`, and lacks explicit `sketch.solve`, spline creation (`sketch.add_spline`), 2D sketch linear/circular patterns (`sketch.pattern_linear`, `sketch.pattern_circular`), and associative single-edge 3D projection (`sketch.project_edge`).

## What Changes

- **3D Closed-Loop SO(3) Assembly Constraint Solver & Multi-File Sub-Assemblies**:
  - Add `DRAG_DOF` (`"doc.drag_dof"`), `IMPORT_SUBASSEMBLY` (`"doc.import_subassembly"`), and closed-schema contract types (`DragDofParams`, `ImportSubassemblyParams`, sub-assembly definition/occurrence metadata) in `cadio-model`.
  - Add `crates/cadio-app/src/session/mate_solver.rs` integrating `cadio_kernel::constraint::AssemblySystem3` alongside `cadio_model::mate::solve_mate_tree` to solve both acyclic trees and cyclic closed kinematic chains (four-bar, triangular, and multi-parent mate graphs) with residual, rank, and DOF diagnostics.
  - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.drag_dof` (interactive DOF dragging within solved assembly constraints) and read-only `observe.assembly_dof` (free DOF count, Jacobian rank, residual, and constraint status).
  - Register reviewed path-scoped `doc.import_subassembly` (`#[serde(deny_unknown_fields)]`, `"format": "path"` on `path`, added to `the_scoped_commands_are_the_reviewed_ones` and enforcing channel `allow_paths` policy) importing external `.cadio` or `.step`/`.stp` sub-assemblies as one reusable definition plus placed `Occurrence`(s).
- **Interactive 2D Engineering Drawing Preview View (`ui.drawing_view`)**:
  - Add `crates/cadio-app/src/shell/drawing_view.rs` implementing a toggleable 2D drawing sheet canvas inside the desktop shell viewport area rendering `cadio_kernel::hlr::build_engineering_drawing` (orthographic `Front`/`Top`/`Right` + `Iso` views, optional 45°-hatched `SectionPlane` view, linear and `Ø` diameter dimensions, centerlines, and bordered `TitleBlock`), complete with zoom/pan controls and one-click PDF/SVG/DXF export actions.
  - Register path-free `#[serde(deny_unknown_fields)]` command `ui.drawing_view` and mount a `Drawing` tile (`toolbar:ui.drawing_view`) on the `View` ribbon tab using curated inline SVG `CadioIcon` (zero `IconName`), theme tokens (`just ui-tokens`), type-scale typography (`just ui-type`), and invariant `112 px` top / `66 px` bottom chrome across `1280×720`–`3840×2160`.
- **2D Sketch Closure**:
  - Upgrade 2D sketch solving (`sketch.solve` and live `re_solve`) to evaluate mixed lines, arcs, and circles through `cadio_kernel::constraint::SketchSystem2` alongside existing constraints, reporting kernel DOF, rank, residual, and `ConstraintStatus`.
  - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `sketch.solve`, `sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, and `sketch.project_edge` (projecting 3D edge geometry onto the active sketch plane as associative dashed reference geometry).

## Impact

- Affected specs: `cadio-architecture`, `cad-desktop-shell`.
- Affected crates: `cadio-model`, `cadio-app` (consuming existing `cadio-kernel::constraint` and `cadio-kernel::hlr` APIs without bypassing `docs/architecture.md` dependency direction).
- Preserves zero new external crates (`--offline --locked`), `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, explicitly reviewed `the_scoped_commands_are_the_reviewed_ones`, channel `allow_paths` enforcement, and fixed `112 px` / `66 px` shell chrome.

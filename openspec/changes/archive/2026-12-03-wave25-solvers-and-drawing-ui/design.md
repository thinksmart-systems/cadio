# Design: Wave 25 Closed-Loop SO(3) Assembly Solver, Interactive 2D Drawing View, and 2D Sketch Closure

## 1. Engineering Model Contracts (`crates/cadio-model`)

1. **Command Vocabulary & Parameter Contracts (`crates/cadio-model/src/commands.rs`)**:
   - Add `pub const DRAG_DOF: &str = "doc.drag_dof";` and `pub const IMPORT_SUBASSEMBLY: &str = "doc.import_subassembly";`, including `DRAG_DOF` in `ASSEMBLY`.
   - Define `#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)] #[serde(deny_unknown_fields)] pub struct DragDofParams` carrying the target occurrence or mate identifier (`target: String`), optional mate/joint axis or world delta `[f64; 3]` / scalar `value: Option<f64>`, and optional `commit: bool` (so callers can either drag interactively or commit in one undoable step).
   - Define `#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)] #[serde(deny_unknown_fields)] pub struct ImportSubassemblyParams` with `#[schemars(extend("format" = "path"))] pub path: String`, optional `name: Option<String>`, and optional placement fields (`x`, `y`, `z`, `spin`, `tilt`, `roll` defaulting to `0.0`).
   - Add `SubassemblyRef` / `SubassemblyManifest` pure model metadata in `cadio-model` (`occurrence.rs` or `document.rs`) representing a reusable sub-assembly definition identity, source path provenance, child occurrence count, and unit, preserving `cadio-model`'s zero-workspace-dependency invariant.
2. **2D Sketch Spline & Pattern Contracts (`crates/cadio-model/src/sketch.rs` / `commands.rs`)**:
   - Define pure-model spline and associative edge-reference descriptors (`SketchSpline` with degree, control points, weights/knots backed by `NurbsCurve`, and `ProjectedEdgeLink` recording `(entity, edge)` provenance) without introducing geometric solver algorithms into `cadio-model`.

## 2. New Session & Shell Modules (`mate_solver` & `drawing_view`)

1. **Closed-Loop SO(3) Assembly Solver (`crates/cadio-app/src/session/mate_solver.rs`)**:
   - Located inside `session/` (zero `gpui`, `winit`, `wgpu`, or `raw_window` imports per `just ui-layering`).
   - Bridges `cadio_model::mate::{AssemblyMate, MateKind, TopologyAnchor, OccurrencePlacement, solve_mate_tree}` with `cadio_kernel::constraint::{AssemblySystem3, AssemblyConstraint3, RigidBody3, SolveOptions, SolveReport, ConstraintStatus}`.
   - **Graph Dispatch & Closed-Loop Lowering**:
     - Validates all mate IDs, finite anchors, and occurrence existence up front.
     - Detects whether the mate graph is a directed forest (no cycles, at most one parent per child) or contains cyclic / multi-parent closed kinematic loops.
     - For acyclic trees, preserves fast closed-form evaluation via `solve_mate_tree` and evaluates `AssemblySystem3` Jacobian rank/DOF diagnostics cleanly so `observe.assembly_dof` works uniformly for both trees and loops.
     - For closed kinematic loops (e.g. four-bar linkages, triangular trusses, slider-crank chains), constructs an `AssemblySystem3` seeding each occurrence as a `RigidBody3` from its current/base `OccurrencePlacement` (converting Cadio's `spin (Z) -> tilt (X) -> roll (Y)` Euler angles to axis-angle SO(3) vectors via rotation matrices), pins root/grounded occurrences with `AssemblyConstraint3::fixed_body`, and lowers each `AssemblyMate` into exact `AssemblyConstraint3` equations:
       - `Fastened`: `coincident_point` + locked orientation axes (`parallel_axis` on normal and ref-axis, or relative frame target).
       - `Coincident`: `coplanar(..., offset: 0.0, aligned: Some(true))` + `coincident_point` when vertex/anchor coincidence applies.
       - `Concentric`: `coaxial`.
       - `Parallel` / `Perpendicular` / `Angle`: `parallel_axis` / `perpendicular_axis` / `angle`.
       - `Distance`: `coplanar` or `distance` along the anchor normal.
       - `Revolute { angle }` / `Slider { offset }`: `coaxial` + axial `angle` / `coplanar` offset equations.
     - Calls `AssemblySystem3::solve(&SolveOptions::default())`, extracts each solved `RigidBody3::rotation_matrix()` back into `(spin, tilt, roll)` and `(x, y, z)` `OccurrencePlacement`, and returns a structured `AssemblySolveOutcome` (`placements`, `residual`, `rank`, `dof`, `status`, `has_cycles`).
     - Refuses `ConstraintStatus::Inconsistent` loops before mutating any session state, reporting the conflicting mate indices and residual.
   - **Interactive DOF Dragging (`drag_dof`)**:
     - Given a target occurrence/mate and requested displacement delta (or scalar DOF value), solves a candidate `AssemblySystem3` system keeping all existing loop constraints active while biasing the dragged body/DOF toward the requested target (soft-weighted target residual or scalar constraint step), producing updated loop-consistent `OccurrencePlacement`s or refusing cleanly if the target exceeds kinematic reachability (`Inconsistent`).

2. **Interactive 2D Drawing Preview Canvas (`crates/cadio-app/src/shell/drawing_view.rs`)**:
   - Located inside `shell/` and toggled via `ui.drawing_view` (mutating `Shell::drawing_view_open: bool` and `Shell::drawing_view_state`).
   - Evaluates `cadio_kernel::hlr::build_engineering_drawing` from the active document's built scene bodies, placements, and `TitleBlock` (respecting optional `SectionPlane` toggle/axis, e.g., `XY`/`XZ`/`YZ` mid-plane).
   - Renders the 2D sheet inside the center viewport container (mutually exclusive with 3D WebGPU canvas / sketch HUD while active, leaving Browser, Properties, Ribbon, History, and Status bar intact at `112 px` top / `66 px` bottom chrome):
     - Crisp paper sheet border and bordered engineering `TitleBlock` box (`title`, `part_number`, `author`, `revision`, `unit_label`, `scale_label`).
     - Four third-angle view frames (`Front`, `Top`, `Right`, `Iso`) plus optional `Section` view panel.
     - Distinct stroke styling derived exclusively from `Tokens` (`just ui-tokens`): solid primary ink for `Visible`/`Silhouette`, dashed muted ink for `Hidden`, dash-dot accent for `Centerline`, 45° `Hatch` lines, and `DrawingDimension::{Linear, Diameter}` callouts with `Ø` symbols at `Tokens` type scale (`just ui-type`).
   - Exposes named interactive controls (`drawing:canvas`, `drawing:zoom_in`, `drawing:zoom_out`, `drawing:zoom_fit`, `drawing:toggle_section`, `drawing:export_pdf`, `drawing:export_svg`, `drawing:export_dxf`, `drawing:close`), supporting mouse wheel zoom and drag pan (`zoom`, `pan: [f32; 2]`) and triggering one-click PDF/SVG/DXF export via `doc.export_pdf`, `doc.export_svg`, and `doc.export_dxf` (using `ui.picker` / default document output path).

## 3. Session State, Commands & Security Policy (`crates/cadio-app/src/session/`)

1. **Assembly Loop Solving, `doc.drag_dof`, and `observe.assembly_dof`**:
   - Update `Session::resolve_mates`, `add_mate`, `remove_mate`, `set_mate_value`, and `preview_mate_value` to route through `session::mate_solver` so closed kinematic loops and multi-parent mates resolve cleanly alongside acyclic mate trees and persist in `.cadio` Document Programs (`doc.mate`, `doc.remove_mate`, `doc.set_mate_value`, `doc.drag_dof`).
   - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.drag_dof` (`DRAG_DOF`, recorded when `commit: true`) and read-only `observe.assembly_dof` returning `{ dof, rank, residual, status, has_cycles, mate_count }` without mutating `Session` revision, undo depth, or dirty flag.
2. **Reviewed Path-Scoped `doc.import_subassembly`**:
   - Register `#[serde(deny_unknown_fields)]` recorded command `doc.import_subassembly` (`IMPORT_SUBASSEMBLY`, `.off_tile()`, `"format": "path"` on `path`).
   - Update `the_scoped_commands_are_the_reviewed_ones` in both `crates/cadio-app/tests/agent_channel.rs` and `crates/cadio-app/src/session/command/tests.rs` to include `"doc.import_subassembly"`.
   - Enforce channel `allow_paths` policy before reading disk: relative or out-of-scope paths refuse cleanly with zero side effects.
   - Supports `.cadio` Document Programs (replaying the sub-assembly into an isolated `Session` to extract its evaluated solid bodies as one reusable definition + placed `Occurrence`) and `.step`/`.stp` assembly files (via `cadio_exchange::read_assembly_with_report`, verifying unit compatibility and `StepImportReport` diagnostics without silent tolerance inflation).
3. **2D Sketch Closure (`sketch.solve`, `sketch.add_spline`, `sketch.pattern_*`, `sketch.project_edge`)**:
   - Upgrade `session::sketch_constraints::solve_constraints` and register `sketch.solve` (`#[serde(deny_unknown_fields)]`, `.off_tile()`) to construct and solve a `cadio_kernel::constraint::SketchSystem2` supporting mixed lines, circular arcs (mapped via center/radius + endpoint `PointOnCircle2` / `EqualRadius2` / `TangentLineCircle2` / `TangentCircleCircle2`), and circles alongside all existing 10 constraint kinds, returning `{ status, dof, rank, residual, iterations }`.
   - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands:
     - `sketch.add_spline`: validates finite control points (`>= 2`) and degree (`1..=3`), adds a cubic/NURBS spline curve to the active sketch state, and renders smooth sampled spans.
     - `sketch.pattern_linear`: validates positive `count >= 2`, finite non-zero `spacing`, and `direction`, duplicating targeted sketch entities linearly within the active sketch.
     - `sketch.pattern_circular`: validates `count >= 2`, non-zero finite `angle_degrees`, and `center`, rotating copies around `center` within the active sketch.
     - `sketch.project_edge`: projects a specific 3D edge (`entity`, `edge`) onto the active sketch plane as associative dashed reference geometry (`ProjectedReference` linked to `(entity, edge)`), usable for snaps and geometric constraints without extruding solid walls.

## 4. Desktop Shell Ribbon & Multi-Resolution Layout (`crates/cadio-app/src/shell/`)

- Mount `Drawing` (`toolbar:ui.drawing_view`) in `VIEW_SECTIONS` on the `View` ribbon tab using a curated inline SVG `CadioIcon` (zero `IconName`).
- Ensure `ui.drawing_view` toggles smoothly between 3D viewport mode and 2D drawing sheet preview mode across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) in dark and light themes with invariant `112 px` top / `66 px` bottom chrome, zero ribbon clipping, and zero pairwise HUD overlap.

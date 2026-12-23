# Design: Fabrication DFM Rules and 3MF / 2D Profile Exchange

## Architecture & Dependency Direction

Preserves `docs/architecture.md` strictly:
- `cadio-exchange` owns 3MF serialization and SVG/DXF parsing (pure safe Rust, zero windowing/GPU deps; reuse existing `zip` / `xmlwriter` / `roxmltree` or minimal pure-Rust OPC/XML codecs under `deny.toml` license audit).
- `cadio-kernel` owns deterministic overhang-angle evaluation (`evaluate_overhang`), CNC machinability checks (`evaluate_cnc_machinability`: 3-axis undercut ray/visibility test, concave internal edge radius inspection, pocket depth-to-radius aspect ratio, reusing existing `wall::min_wall`), and watertight mesh validation before export.
- `cadio-design` exposes `Rule::max_overhang`, `Rule::print_clearance(Process::{Fdm, Sla, Sls})`, `Rule::min_internal_fillet`, `Rule::no_undercuts`, and `Rule::max_pocket_aspect_ratio` in both Rust API and `syn` DSL evaluator, integrating into `rules::check_with_assembly`.
- `cadio-app` exposes `doc.export_3mf`, `cadio eval --export-3mf <out.3mf>`, `cadio eval --strict-dfm`, `observe.lint` DFM findings, and a lightweight desktop Z-sweep layer preview with overhang/DFM face highlighting.

## Key Design Decisions

### 1. 3MF Export Fidelity & Negative Controls
- Tessellate each visible placed occurrence using the kernel's deterministic watertight triangulator, verify manifold closure and positive enclosed volume, and write `3D/3dmodel.model` with `<basematerials>` mapped from Cadio's `Material` / PBR base colors.
- Refuse export with a named diagnostic if any target body is non-manifold, open, or has zero volume; never emit broken meshes silently.

### 2. SVG / DXF Profile Import Provenance
- Map exact `LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE` (DXF) and `M/L/H/V/A/Z` (SVG) commands directly into exact `Profile` line/arc segments with zero approximation.
- When encountering cubic/quadratic Beziers or splines, report explicit approximation status (`approximated: true`, chord tolerance) in the Exchange import report per `CONTEXT.md`'s **Exchange** definition; refuse open or self-crossing loops by name.

### 3. Deterministic Overhang Evaluation
- For each face of a body, evaluate outward unit normals against `-build_dir` (sampling analytic faces closed-form and NURBS faces on a deterministic parameter grid) to compute the maximum overhang angle from vertical, ignoring build-plate contact faces whose projection onto the unit `build_dir` equals the body's minimum projection (`dot(p, build_dir) == min_proj` within tolerance).
- Report `{ worst_overhang_deg, offending_faces: Vec<FaceId>, build_dir, limit_deg }` deterministically (`BTreeMap`/`BTreeSet`).

### 4. Deterministic CNC Machinability DFM (`cadio-kernel`)
- **Internal vertical corner radius (`min_internal_fillet`)**: Identify concave edges parallel to `tool_axis` (sharp internal corners report `measured_radius = 0.0`) and concave cylindrical fillet faces parallel to `tool_axis` whose radius `< min_radius`; report persistent `EdgeId` / `FaceId`s and required minimum tool radius.
- **3-Axis Undercuts (`no_undercuts`)**: For each non-datum face, classify it as an undercut if its outward normal is back-facing relative to the tool approach (`dot(n, +tool_axis) < -tol`) OR if deterministic sample points on the face are occluded from `+tool_axis` by the body's own BVH; flag inaccessible undercut regions with exact `FaceId`s and approach axis. Support multi-setup axis lists (`[Axis::Z, Axis::NegZ]`) so 2-sided milled parts pass when every non-datum face is accessible from at least one setup.
- **Pocket aspect ratio (`max_pocket_aspect_ratio`)**: Measure enclosed cavity depth along `tool_axis` against the minimum internal corner radius or narrowest slot width, reporting exact `depth / diameter` ratios exceeding `max_ratio`.

### 5. Lightweight Z-Sweep Layer Preview (`cadio-app`)
- Drive the existing live section plane along the declared `build_axis` from `min_proj` to `max_proj` (with play/pause/scrub controls in the viewport) while overlaying `evaluate_overhang` offending faces in a semantic warning tint—zero slicer/G-code complexity and instant 120fps feedback.

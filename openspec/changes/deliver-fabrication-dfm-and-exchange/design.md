# Design: Fabrication DFM Rules and 3MF / 2D Profile Exchange

## Architecture & Dependency Direction

Preserves `docs/architecture.md` strictly:
- `cadio-exchange` owns 3MF serialization and SVG/DXF parsing (pure safe Rust, zero windowing/GPU deps; reuse existing `zip` / `xmlwriter` / `roxmltree` or minimal pure-Rust OPC/XML codecs under `deny.toml` license audit).
- `cadio-kernel` owns deterministic overhang-angle evaluation against a unit build vector (`evaluate_overhang(body, build_dir, max_angle_deg)`) and watertight mesh validation before export.
- `cadio-design` exposes `Rule::max_overhang` and `Rule::print_clearance(Process::{Fdm, Sla, Sls})` in both Rust API and `syn` DSL evaluator, integrating into `rules::check_with_assembly`.
- `cadio-app` exposes `doc.export_3mf`, `cadio eval --export-3mf <out.3mf>`, and optional viewport overhang face highlighting.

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

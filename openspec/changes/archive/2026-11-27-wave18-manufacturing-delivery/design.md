# Design: Wave 18 Manufacturing Delivery

## 1. Exact Kernel HLR Projection (`crates/cadio-kernel/src/hlr.rs`)

1. **Public Types & Entry Points**:
   - `ProjectionView` enum: `Front`, `Top`, `Right`, `Back`, `Bottom`, `Left`, `Iso`, `Custom { direction: [f64; 3], up: [f64; 3] }`.
   - `ProjectedEdgeKind` enum: `Visible`, `Hidden`, `Silhouette`.
   - `ProjectedCurve2D` enum: `Line { start: [f64; 2], end: [f64; 2] }`, `Arc { center: [f64; 2], radius: f64, start_angle: f64, end_angle: f64, ccw: bool }`, `Circle { center: [f64; 2], radius: f64 }`.
   - `ProjectedSegment` (`curve`, `kind`, `source_body`, `source_edge: Option<String>`), `DrawingProjection` (`view`, `bounds_min`, `bounds_max`, `segments`), and `OrthographicSheet` (`front`, `top`, `right`, `iso`).
   - `project_body(body, body_id, view, tol)`, `project_scene(bodies, view, tol)`, and `orthographic_sheet(bodies, tol)`.

2. **Camera Basis, Analytic Silhouettes, and Deterministic 2D Occlusion**:
   - Define deterministic right-handed orthographic camera bases `(right, up, view_forward)` for every `ProjectionView` (third-angle mechanical axes for `Front`/`Top`/`Right`, normalized `[-1, -1, -1]` for `Iso`).
   - Project B-Rep topological edges as exact `Line`/`Arc`/`Circle` when planar/coplanar perpendicular to the view ray, and sample curved/foreshortened edges within `tol`.
   - Extract analytic cylinder, cone, and sphere silhouette generators (`dot(normal, view_dir) == 0`) tagged `ProjectedEdgeKind::Silhouette`.
   - Split segments deterministically at 2D crossings against front-facing tessellation triangle edges, classify midpoint depths into `Visible`/`Hidden`/`Silhouette`, merge adjacent collinear spans, and deduplicate without `HashMap` iteration order (preferring `Visible` over `Hidden`).

## 2. Pure-Rust Zero-Dep Exchange Formats (`crates/cadio-exchange`)

1. **3MF Core 1.2.3 (`src/threemf.rs`)**:
   - Pure-Rust OPC/ZIP `STORE` container writer/reader with IEEE 802.3 CRC-32 (`[Content_Types].xml`, `_rels/.rels`, `3D/3dmodel.model`).
   - Encodes document `Unit` (`millimeter`, `centimeter`, `meter`, `inch`), `<resources><basematerials>` sRGB display colors, multi-body `<object type="model"><mesh>` vertex/triangle tables, and `<build><item objectid=... transform=.../>` rigid 3×4 affine transforms.
   - `read_3mf` parses OPC/ZIP entries, verifies CRC-32 and XML structure, and recovers bodies/meshes, units, materials, and build transforms cleanly, refusing malformed archives by name.

2. **DXF R12 (`src/dxf.rs`)**:
   - Writes and parses ASCII DXF `AC1009` with `HEADER` (`$ACADVER`, `$INSUNITS`), `TABLES` (`LAYER` definitions for `VISIBLE`, `HIDDEN` dashed, `SILHOUETTE`, `PROFILE`), and `ENTITIES` (`LINE`, `ARC`, `CIRCLE`) mapped directly from `DrawingProjection` and planar `Profile` loops.
   - `read_dxf` recovers entities, layers, and units deterministically and refuses unsupported or malformed records clearly.

3. **SVG 1.1 (`src/svg.rs`)**:
   - Writes standalone SVG 1.1 with exact millimetre `width`/`height`/`viewBox`, layered `<g id="VISIBLE"|"HIDDEN"|"SILHOUETTE"|"PROFILE">` groups with `<line>`, `<path>`, `<circle>` primitives, and a 4-view third-angle orthographic engineering sheet (`Front` bottom-left, `Top` top-left, `Right` bottom-right, `Iso` top-right) plus a structured title block (document/part name, unit, scale, projection standard).

## 3. Design Source Rule-Gated Delivery (`crates/cadio-design`)

1. **`Manifest` `[export]` & `Checked` Exports (`src/manifest.rs`, `src/export.rs`)**:
   - Extend `Exports` in `[export]` to declare requested formats (`formats = ["step", "stl", "3mf", "dxf", "svg"]`, defaulting safely for existing manifests) alongside `dir`.
   - Add `Checked::export_3mf`, `Checked::export_dxf`, and `Checked::export_svg` gated behind `Checked::new` (failing rules or unclosed meshes block all writes atomically before touching disk).
   - Keep `DESIGN_BIN` check-then-export flow executing configured formats identically under `fail_on` policy.

## 4. Desktop Shell Commands, Observation, and Ribbon (`crates/cadio-app`)

1. **Commands & Scoped Path Policy (`src/session/builtin.rs`, `src/agent/policy.rs`)**:
   - Register `#[serde(deny_unknown_fields)]` recorded export commands `doc.export_3mf`, `doc.export_dxf`, and `doc.export_svg`, and add them to the explicitly reviewed `scoped_commands` allow-list (`the_scoped_commands_are_the_reviewed_ones`).
   - Register path-free, read-only `.off_tile()` observation verb `observe.hlr_projection` accepting `ProjectionView` and optional body filter, returning projected segments, bounds, and counts without mutating `Session`.

2. **Ribbon `File` Controls & Chrome Invariants (`src/shell/{ribbon.rs,icons.rs,mod.rs}`)**:
   - Add `3MF`, `DXF`, and `SVG` tiles inside `ribbon:section:File` on the `Model` tab using curated inline SVG `CadioIcon` variants (`zero IconName`), preserving `112 px` top token sum and `66 px` bottom chrome across `1280×720`, `1440×900`, and `3840×2160`.

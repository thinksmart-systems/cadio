## ADDED Requirements

### Requirement: Deterministic exact B-Rep HLR projection in cadio-kernel::hlr

`cadio-kernel::hlr` SHALL project B-Rep bodies and multi-body scenes into `DrawingProjection` and `OrthographicSheet` via `project_body`, `project_scene`, and `orthographic_sheet`, classifying `ProjectedCurve2D::{Line, Arc, Circle}` segments deterministically as `ProjectedEdgeKind::{Visible, Hidden, Silhouette}` with analytic silhouettes and 2D edge-vs-face occlusion splitting.

#### Scenario: Project single-body and multi-body scenes with deterministic occlusion and silhouettes

- **WHEN** `project_body`, `project_scene`, or `orthographic_sheet` evaluates a box, cylinder, bored block, or multi-body scene across `ProjectionView::{Front, Top, Right, Back, Bottom, Left, Iso, Custom}`
- **THEN** planar boundary edges project as exact `Line`/`Arc`/`Circle` primitives, curved lateral boundaries emit `Silhouette` generators, occluded spans split deterministically into `Hidden` and `Visible` segments, and repeated runs produce identical output

### Requirement: Pure-Rust 3MF Core 1.2.3 exchange in cadio-exchange

`cadio-exchange` SHALL write and read **3MF** Core 1.2.3 archives using zero external crates via OPC/ZIP `STORE` with IEEE CRC-32, encoding document units, `<basematerials>` sRGB colors, multi-body meshes, and `<build><item transform=...>`, with `read_3mf` recovering geometry, materials, units, and build transforms.

#### Scenario: Round-trip multi-body 3MF archive with units, basematerials, and transforms

- **WHEN** `cadio-exchange` writes a multi-body scene with sRGB `<basematerials>` and rigid `<build><item transform=...>` matrices and `read_3mf` parses the resulting bytes
- **THEN** CRC-32 checksums, unit metadata, sRGB colors, multi-body meshes, and rigid transforms round-trip cleanly, while corrupted CRC-32 or invalid OPC/XML entries refuse by name

### Requirement: Pure-Rust DXF R12 exchange in cadio-exchange

`cadio-exchange` SHALL write and read **DXF R12** (`AC1009`) ASCII drawings using zero external crates with `$INSUNITS`, `VISIBLE`, `HIDDEN`, `SILHOUETTE`, and `PROFILE` layers, and `LINE`, `ARC`, and `CIRCLE` entities, with `read_dxf` recovering layered 2D geometry and units.

#### Scenario: Round-trip layered DXF R12 projection and profile entities

- **WHEN** `cadio-exchange` writes a `DrawingProjection` or `Profile` to DXF R12 (`AC1009`) and `read_dxf` reads the output
- **THEN** `$INSUNITS`, layer names (`VISIBLE`, `HIDDEN`, `SILHOUETTE`, `PROFILE`), and `LINE`/`ARC`/`CIRCLE` entities round-trip deterministically without external dependencies

### Requirement: Pure-Rust SVG 1.1 engineering sheet exchange in cadio-exchange

`cadio-exchange` SHALL write **SVG 1.1** drawings using zero external crates with an exact millimetre `viewBox`, layered `<g>` groups (`VISIBLE`, `HIDDEN`, `SILHOUETTE`, `PROFILE`), and a 4-view third-angle orthographic engineering sheet (`Front`, `Top`, `Right`, `Iso`) with a structured title block.

#### Scenario: Emit 4-view third-angle orthographic SVG 1.1 sheet with title block

- **WHEN** `cadio-exchange` writes an `OrthographicSheet` to SVG 1.1 with document metadata
- **THEN** the SVG declares exact millimetre dimensions and `viewBox`, groups primitives by visibility layer inside `<g>` elements, places third-angle `Front`/`Top`/`Right`/`Iso` views cleanly, and renders the title block

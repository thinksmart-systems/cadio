## ADDED Requirements

### Requirement: Kernel-owned section views, deterministic hatching, and automatic 2D drawing annotations

`cadio-kernel::hlr` SHALL own section-plane clipping (`SectionPlane`, `project_section_view`), `ProjectedEdgeKind::{Centerline, Hatch}`, automatic engineering annotations (`DrawingDimension::{Linear, Diameter, Centerline}`, `DrawingAnnotations`, `auto_annotate_projection`), and engineering drawing assembly (`TitleBlock`, `EngineeringDrawing`, `build_engineering_drawing`), keeping all geometric computation inside `cadio-kernel` without format-specific encoding.

#### Scenario: Compute section views, 45-degree hatching, and auto-annotations deterministically in Kernel

- **WHEN** `project_section_view`, `auto_annotate_projection`, or `build_engineering_drawing` evaluates a B-Rep solid or scene with bores/bosses and a valid `SectionPlane`
- **THEN** `project_section_view` clips geometry deterministically and emits cut boundaries, 45° `Hatch` segments, and remaining HLR curves, `auto_annotate_projection` emits overall width/height `Linear` dimensions, circular `Diameter` (`Ø`) callouts, and orthogonal `Centerline` markers, and `build_engineering_drawing` packages views, annotations, and `TitleBlock` with zero exchange/UI dependencies

### Requirement: Zero-dependency pure-Rust vector PDF 1.4, layered DXF, and annotated SVG exchange

`cadio-exchange` SHALL translate `EngineeringDrawing` and `OrthographicSheet` into layered DXF R12 (`CENTER`, `HATCH`), annotated SVG 1.1 (`svg_engineering_drawing`), and zero-external-dependency vector `%PDF-1.4` (`cadio-exchange::pdf`: `pdf_drawing_bytes`, `write_pdf_drawing`, `pdf_sheet_bytes`, `PdfError`) while preserving `docs/architecture.md` dependency direction and offline `--locked` builds.

#### Scenario: Emit layered DXF, annotated SVG, and vector PDF 1.4 without external crates

- **WHEN** `cadio-exchange` writes an `EngineeringDrawing` or `OrthographicSheet` to DXF, SVG (`svg_engineering_drawing`), or PDF 1.4 (`pdf_drawing_bytes` / `write_pdf_drawing` / `pdf_sheet_bytes`)
- **THEN** `dxf.rs` and `svg.rs` emit `CENTER` and `HATCH` layers cleanly, `pdf.rs` emits `%PDF-1.4` with exact `xref` offsets and `%%EOF` using zero external PDF crates, and Cargo builds offline with no proprietary runtime or windowing dependency

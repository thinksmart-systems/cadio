# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave22-drawing-pdf-and-ui/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cadio-architecture/spec.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. 2D Engineering Drawings: Section Views, Annotations & Title Block (`crates/cadio-kernel`, `crates/cadio-exchange`)

- [x] 2.1 Add `ProjectedEdgeKind::{Centerline, Hatch}`, `SectionPlane`, and `project_section_view` (plane clipping, cut boundaries, deterministic 45° `Hatch` segments, and remaining HLR) in `crates/cadio-kernel/src/hlr.rs`.
- [x] 2.2 Add `DrawingDimension::{Linear, Diameter, Centerline}`, `DrawingAnnotations`, `auto_annotate_projection` (overall width/height linear dimensions, circular `Ø` callouts, orthogonal centerlines), `TitleBlock`, `EngineeringDrawing`, and `build_engineering_drawing` in `crates/cadio-kernel/src/hlr.rs`.
- [x] 2.3 Extend `crates/cadio-exchange/src/dxf.rs` and `crates/cadio-exchange/src/svg.rs` to support `Centerline` / `Hatch` layers (`CENTER` / `HATCH`) and `svg_engineering_drawing`.
- [x] 2.4 Add public-interface tests in `crates/cadio-kernel/tests/` and `crates/cadio-exchange/tests/` covering `project_section_view`, 45° hatching, `auto_annotate_projection`, `build_engineering_drawing`, `CENTER`/`HATCH` DXF round-trips, and `svg_engineering_drawing`.

## 3. Zero-Dependency Vector PDF 1.4 Export (`crates/cadio-exchange`, `crates/cadio-design`)

- [x] 3.1 Implement `crates/cadio-exchange/src/pdf.rs` (`pdf_drawing_bytes`, `write_pdf_drawing`, `pdf_sheet_bytes`, `PdfError`) emitting `%PDF-1.4`, ISO A4/A3 landscape page, `/Helvetica` + `/Helvetica-Bold`, exact lines, 4-segment cubic Bezier arcs/circles, dashed hidden/centerline styles, 45° hatch, linear/`Ø` dimensions, bordered title block, accurate `xref` offsets, and `%%EOF` with zero external crates.
- [x] 3.2 Add `ExportFormat::Pdf` and `Checked::export_pdf` wired into `export_formats` and atomic rule-gated `export_configurations` in `crates/cadio-design`.
- [x] 3.3 Add public-interface tests in `crates/cadio-exchange/tests/` and `crates/cadio-design/tests/` verifying PDF 1.4 structural validity (`%PDF-1.4`, `xref` offsets, `%%EOF`, Bezier arcs, layers, title block) and rule-gated/all-or-nothing `ExportFormat::Pdf` delivery.

## 4. Desktop Shell PDF Export, Interactive Mirror/Pattern & Inline Config UI (`crates/cadio-app`)

- [x] 4.1 Register reviewed scoped command `doc.export_pdf` (`#[serde(deny_unknown_fields)]`, `"format": "path"`) and path-free `.off_tile()` `doc.set_title_block` and `observe.drawing_sheet`, updating the reviewed `scoped_commands` allow-list (`the_scoped_commands_are_the_reviewed_ones`).
- [x] 4.2 Add `PDF` (`toolbar:doc.export_pdf`) in `MODEL_SECTIONS` `File` right beneath `SVG` using curated inline SVG `CadioIcon` (zero `IconName`), preserving `112 px` / `66 px` chrome.
- [x] 4.3 Register path-free `.off_tile()` `ui.begin_mirror` (`task:mirror` card: plane `XY`/`XZ`/`YZ` + offset -> `doc.mirror`) and `ui.begin_pattern` (`task:pattern` card: `Linear`/`Circular` toggle, count, spacing/angle, axis -> `doc.pattern_linear`/`doc.pattern_circular`), plus Ribbon triggers fitting within `1280×720` with zero overflow or clipping.
- [x] 4.4 Add inline `+ Config` (`inspector:config:add`) button + name input in `CONFIGURATIONS` header (`doc.set_configuration` snapshotting active parameters) and per-SKU remove control (`inspector:config:remove:{name}` -> `doc.remove_configuration`).
- [x] 4.5 Add public-interface tests in `crates/cadio-app/tests/` covering `doc.export_pdf`, `the_scoped_commands_are_the_reviewed_ones`, `doc.set_title_block`, `observe.drawing_sheet`, `PDF` Ribbon tile, `ui.begin_mirror`/`task:mirror`, `ui.begin_pattern`/`task:pattern`, `1280×720` zero-overflow Ribbon layout, `inspector:config:add`, and `inspector:config:remove:{name}`.

## 5. Verification

- [x] 5.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and workspace tests.

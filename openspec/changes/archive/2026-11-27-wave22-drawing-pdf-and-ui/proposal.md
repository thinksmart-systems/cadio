# Change: Wave 22 2D Engineering Drawings, Zero-Dependency Vector PDF 1.4 Export, and Interactive Mirror/Pattern/Config UI

## Why

Waves 18 and 20 delivered exact HLR projection (`DXF R12`, `SVG 1.1`), exact B-Rep mirror (`Body::mirrored`), linear/circular assembly patterns (`doc.pattern_linear`, `doc.pattern_circular`), and multi-SKU configurations (`! config`, `[configurations.<name>]`). Three workflow and manufacturing delivery gaps remain before engineers can generate complete shop-ready 2D documentation and drive mirror/pattern/configuration authoring directly from the desktop shell:

1. **Section views, automatic engineering annotations, and title blocks (`cadio-kernel::hlr`, `cadio-exchange`)**: `cadio-kernel::hlr` supports `Visible`, `Hidden`, and `Silhouette` edges, but lacks section-plane clipping with deterministic 45° cross-hatching (`ProjectedEdgeKind::{Centerline, Hatch}`, `SectionPlane`, `project_section_view`), automatic engineering dimensions (`DrawingDimension::{Linear, Diameter, Centerline}`, `DrawingAnnotations`, `auto_annotate_projection`), and structured `TitleBlock` / `EngineeringDrawing` composition across `dxf.rs` and `svg.rs` (`CENTER` / `HATCH` layers, `svg_engineering_drawing`).
2. **Zero-dependency Vector PDF 1.4 deliverable (`cadio-exchange`, `cadio-design`, `cadio-app`)**: Fabrication shops and review packets require a standalone vector `%PDF-1.4` engineering sheet (`cadio-exchange::pdf`) with ISO A4/A3 landscape framing, built-in `/Helvetica` and `/Helvetica-Bold` typography, exact lines and 4-segment cubic Bezier arcs/circles, dashed hidden/centerline styles, 45° hatch, linear/`Ø` dimensions, and a bordered title block—wired through `ExportFormat::Pdf` / `Checked::export_pdf` (including `export_formats` and rule-gated `export_configurations`), reviewed scoped `doc.export_pdf`, path-free `doc.set_title_block` / `observe.drawing_sheet`, and a `PDF` tile beneath `SVG` in `MODEL_SECTIONS` `File`.
3. **Interactive desktop workflows for Mirror, Pattern, and inline Configurations (`cadio-app`)**: `doc.mirror`, `doc.pattern_linear`, `doc.pattern_circular`, `doc.set_configuration`, and `doc.remove_configuration` exist as headless commands, but lack dedicated Ribbon triggers and interactive property cards (`ui.begin_mirror` -> `task:mirror`, `ui.begin_pattern` -> `task:pattern`) or inline `+ Config` (`inspector:config:add`) and per-SKU remove (`inspector:config:remove:{name}`) controls in the `CONFIGURATIONS` header.

## What Changes

- **2D Engineering Drawings (`cadio-kernel::hlr`, `cadio-exchange`)**:
  - Extend `ProjectedEdgeKind` with `Centerline` and `Hatch`, and add `SectionPlane` and `project_section_view` (clips bodies against `SectionPlane`, emitting cut boundaries, deterministic 45° `Hatch` segments, and remaining HLR).
  - Add `DrawingDimension::{Linear, Diameter, Centerline}`, `DrawingAnnotations`, `auto_annotate_projection` (overall width/height linear dimensions, circular bore/boss `Ø` callouts, and orthogonal centerlines), `TitleBlock`, `EngineeringDrawing`, and `build_engineering_drawing`.
  - Extend `dxf.rs` and `svg.rs` to support `Centerline` / `Hatch` layers (`CENTER` / `HATCH`) and add `svg_engineering_drawing`.
- **Zero-Dependency Vector PDF 1.4 Export (`cadio-exchange`, `cadio-design`, `cadio-app`)**:
  - Add `crates/cadio-exchange/src/pdf.rs` (`pdf_drawing_bytes`, `write_pdf_drawing`, `pdf_sheet_bytes`, `PdfError`) emitting `%PDF-1.4`, ISO A4/A3 landscape pages, `/Helvetica` + `/Helvetica-Bold`, exact line segments, 4-segment cubic Bezier arcs/circles, dashed hidden/centerline styles, 45° hatch, linear/`Ø` dimensions, bordered engineering title block, accurate `xref` byte offsets, and `%%EOF` using zero external dependencies.
  - Add `ExportFormat::Pdf` and `Checked::export_pdf` wired into `export_formats` and all-or-nothing `export_configurations` in `cadio-design`.
  - Register closed-schema reviewed scoped command `doc.export_pdf` and path-free `.off_tile()` commands `doc.set_title_block` and `observe.drawing_sheet`; mount `PDF` (`toolbar:doc.export_pdf`) in `MODEL_SECTIONS` `File` right beneath `SVG` using curated inline SVG `CadioIcon` (zero `IconName`), preserving `112 px` / `66 px` chrome.
- **Interactive Mirror, Pattern & Inline Config UI (`cadio-app`)**:
  - Register path-free `.off_tile()` `ui.begin_mirror` (opening `task:mirror`: `XY`/`XZ`/`YZ` plane + offset -> `doc.mirror`) and `ui.begin_pattern` (opening `task:pattern`: `Linear`/`Circular` toggle, count, spacing/angle, axis -> `doc.pattern_linear` / `doc.pattern_circular`) with Ribbon triggers fitting cleanly within `1280×720` with zero overflow or clipping.
  - Add inline `+ Config` (`inspector:config:add`) button + name input in the `CONFIGURATIONS` header (`doc.set_configuration` snapshotting active parameters) and per-SKU remove control (`inspector:config:remove:{name}` -> `doc.remove_configuration`).

## Impact

- Affected specs: `cadio-architecture`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-kernel`, `cadio-exchange`, `cadio-design`, `cadio-app`.
- Preserves `docs/architecture.md` dependency direction, zero new external crates (`--offline --locked`), `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, explicitly reviewed `scoped_commands`, and fixed chrome heights (`112 px` top token sum, `66 px` bottom).

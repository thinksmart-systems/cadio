# Design: Wave 22 2D Engineering Drawings, Vector PDF 1.4 Export, and Interactive Mirror/Pattern/Config UI

## 1. 2D Engineering Drawings (`cadio-kernel::hlr`, `cadio-exchange`)

1. **Section Views & Cut Hatching (`crates/cadio-kernel/src/hlr.rs`)**:
   - Extend `ProjectedEdgeKind` with `Centerline` and `Hatch` alongside `Visible`, `Hidden`, and `Silhouette`.
   - Define `SectionPlane` (plane origin and unit normal, rejecting degenerate zero-length normals cleanly) and `project_section_view`, which clips solids against `SectionPlane`, extracts closed cut-boundary contours on the section plane, fills cut-face interiors with deterministic 45° `Hatch` segments clipped cleanly to the cut loops without `HashMap` iteration order, and projects the unclipped remainder with HLR occlusion.
2. **Automatic Annotations & Engineering Sheet Model (`crates/cadio-kernel/src/hlr.rs`)**:
   - Define `DrawingDimension::{Linear, Diameter, Centerline}` and `DrawingAnnotations` (`dimensions`, `bounds`) constructed deterministically by `auto_annotate_projection`:
     - Overall horizontal (width) and vertical (height) `Linear` dimensions derived from projected outer bounds.
     - Circular bore and boss `Diameter` (`Ø`) callouts derived from projected `Circle` / paired semicircle `Arc` primitives.
     - Orthogonal `Centerline` crosshairs through circular centers (`ProjectedEdgeKind::Centerline`).
   - Define `TitleBlock` (document/part title, drawing number, revision, author, unit, scale, projection standard, notes) and `EngineeringDrawing` / `build_engineering_drawing` combining orthographic/section projections, annotations, and `TitleBlock` metadata in the kernel/model domain without exchange formatting logic.
3. **DXF & SVG Layer Support (`crates/cadio-exchange/src/{dxf,svg}.rs`)**:
   - Add `LAYER_CENTER` (`"CENTER"`) and `LAYER_HATCH` (`"HATCH"`) in `dxf.rs` and map `ProjectedEdgeKind::Centerline` and `ProjectedEdgeKind::Hatch` deterministically in both DXF writers and `read_dxf`.
   - Extend `svg.rs` with `CENTER` (dash-dot stroke) and `HATCH` `<g>` layers and expose `svg_engineering_drawing` (plus file writer helper) rendering views, `Linear`/`Diameter` dimensions with `Ø` callouts, centerlines, 45° hatch lines, and the structured title block in physical millimetre coordinates.

## 2. Zero-Dependency Vector PDF 1.4 Export (`cadio-exchange`, `cadio-design`, `cadio-app`)

1. **Pure-Rust Vector PDF 1.4 Writer (`crates/cadio-exchange/src/pdf.rs`)**:
   - Expose `pdf_drawing_bytes`, `write_pdf_drawing`, `pdf_sheet_bytes`, and `PdfError` using zero external crates (`pub mod pdf;`).
   - Emit `%PDF-1.4` with ISO A4 (`297 × 210 mm`, `841.89 × 595.28 pt`) or ISO A3 (`420 × 297 mm`, `1190.55 × 841.89 pt`) landscape `/MediaBox`, built-in Type1 `/Helvetica` and `/Helvetica-Bold` font dictionaries, exact PDF path strokes (`m`, `l`, `S`), 4-segment cubic Bezier (`c`) approximations for arcs and full circles (`κ = 4/3 * tan(π/8)` per quadrant), dashed `/d` patterns for `Hidden` and dash-dot patterns for `Centerline`, 45° `Hatch` strokes, `Linear` and `Ø` `Diameter` dimension lines/arrows/text, and a bordered engineering title block.
   - Compute exact 10-digit byte offsets in the `xref` table for every indirect object, emit `trailer`, `startxref`, and `%%EOF` cleanly, and return structured `PdfError` on invalid paths or non-writable destinations.
2. **Rule-Gated Design Export (`crates/cadio-design/src/{manifest,export}.rs`)**:
   - Add `ExportFormat::Pdf` (`"pdf"` in `Cadio.toml` `[export].formats`) and `Checked::export_pdf`.
   - Wire `ExportFormat::Pdf` into `export_formats` and `export_configurations` so PDF sheets share the exact rule-gating and atomic pre-write mesh-closure guarantees (zero files written on disk if any SKU fails any rule or produces an unclosed mesh).
3. **Desktop Shell Export, Title Block & Ribbon (`crates/cadio-app`)**:
   - Register `#[serde(deny_unknown_fields)]` recorded export command `doc.export_pdf` declaring `"format": "path"` and add it to the explicitly reviewed `scoped_commands` allow-list (`the_scoped_commands_are_the_reviewed_ones`).
   - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.set_title_block` (updates session `TitleBlock` metadata in one undoable step or cleanly persisted session state) and read-only `observe.drawing_sheet` (returns views, annotations, dimensions, and title block telemetry without mutating `Session` or requiring `allow_paths`).
   - Place `toolbar:doc.export_pdf` (`PDF`) in `MODEL_SECTIONS` `File` right beneath `toolbar:doc.export_svg` (`SVG`) inside the paired 2-row compact stack (`stack(cmd("doc.export_svg"), cmd("doc.export_pdf"))`), backed by a curated inline SVG `CadioIcon` (zero `IconName`) while preserving `112 px` top token sum and `66 px` bottom chrome.

## 3. Interactive Mirror, Pattern & Inline Config UI (`cadio-app`)

1. **Interactive Mirror & Pattern Task Cards (`ui.begin_mirror`, `ui.begin_pattern`)**:
   - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `ui.begin_mirror` opening `task:mirror` in `panel:properties` with `plane` (`XY`, `XZ`, `YZ`) and `offset` fields, committing atomically via `doc.mirror` on `ui.task_commit` (or cancelling cleanly on `Escape` / `ui.task_cancel`).
   - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `ui.begin_pattern` opening `task:pattern` in `panel:properties` with `Linear` / `Circular` mode toggle, `count`, `spacing` (for `Linear`) / `angle` (for `Circular`), and `axis` selector, committing atomically via `doc.pattern_linear` or `doc.pattern_circular` without duplicating solid geometry.
   - Add compact Ribbon triggers for `ui.begin_mirror` and `ui.begin_pattern` in `MODEL_SECTIONS` that fit cleanly within `1280×720` (and `1440×900`, `3840×2160`) with zero horizontal overflow, zero ribbon clipping, and invariant `112 px` / `66 px` chrome.
2. **Inline `+ Config` Creation & Per-SKU Removal (`panel:properties`)**:
   - Mount an inline `+ Config` (`inspector:config:add`) button + name input directly in the `CONFIGURATIONS` section header; submitting a valid SKU name calls `doc.set_configuration` snapshotting the session's active evaluated/declared parameters, while empty/invalid names refuse without mutating configurations.
   - Mount a compact per-SKU remove control (`inspector:config:remove:{name}`) beside each `inspector:config:{name}` pill wired to `doc.remove_configuration`, updating active configuration state cleanly with full 1-step `doc.undo` / `doc.redo` support.

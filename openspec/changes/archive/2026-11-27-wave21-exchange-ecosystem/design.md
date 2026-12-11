# Design: Wave 21 Exchange Ecosystem

## 1. DXF & SVG 2D Profile Import (`cadio-exchange`, `cadio-app`)

1. **DXF 2D Contour Chaining & `$INSUNITS` Scaling (`crates/cadio-exchange/src/dxf.rs`)**:
   - Extend DXF R12/ASCII parsing to handle `LWPOLYLINE` (vertices with optional bulge converted to circular `Segment::Arc` or `Segment::Line`, closed via flag bit `1`) and `POLYLINE` / `VERTEX` / `SEQEND` sequences alongside `LINE`, `ARC`, and `CIRCLE`.
   - Honor `$INSUNITS` header scaling into the target `Unit` (or explicit source unit fallback when `$INSUNITS` is absent/unitless) without silently discarding unit mismatches.
   - Implement `dxf_to_profiles(drawing: &DxfDrawing, target_unit: Unit) -> Result<Vec<Profile>, DxfError>` and `read_dxf_profiles(path: &Path, target_unit: Unit) -> Result<Vec<Profile>, DxfError>`:
     - Chain open segments deterministically by endpoint proximity within declared geometric tolerance into closed loops, convert circles into exact two-semicircle loops, orient outer boundaries counter-clockwise (`CCW`) and nested hole loops clockwise (`CW`), nest holes inside enclosing outer loops, and validate each `Profile` via `Profile::check()`.
     - Refuse open chains, zero-length/zero-radius degenerate entities, self-crossing contours, or unmatched holes with descriptive `DxfError` diagnostics rather than auto-closing gaps silently.
2. **SVG 1.1 Reader & Profile Extraction (`crates/cadio-exchange/src/svg.rs`)**:
   - Add pure-Rust XML/SVG attribute and path parser exposing `SvgDrawing`, `SvgEntity`, `read_svg_str`, `read_svg`, `svg_to_profiles`, and `read_svg_profiles` with zero external XML/regex crates.
   - Parse `<line>`, `<rect>` (including rounded `rx`/`ry` corners when present or sharp 4-edge rectangles), `<circle>`, `<polyline>`, `<polygon>`, and `<path d="...">` supporting absolute and relative commands `M/m`, `L/l`, `H/h`, `V/v`, `A/a` (SVG endpoint-to-center arc conversion), and `Z/z`.
   - Convert SVG coordinates from Y-down screen space to Y-up engineering 2D space (`y_up = -y_down`, or relative to document `viewBox` height) and scale physical units (`mm`, `cm`, `m`, `in`, `pt`, `pc`, `px` at 96 DPI / `viewBox` ratio) into the requested `Unit`.
   - Chain/orient closed contours into outer CCW + nested CW hole `Profile`s, refusing open paths (when unclosed without `Z`/`z` or non-matching endpoints), unsupported Bezier curve commands if outside subset, or self-crossing geometry explicitly via `SvgError`.
3. **Desktop Profile Import Commands (`crates/cadio-app`)**:
   - Register reviewed `#[serde(deny_unknown_fields)]` path-taking commands `doc.import_dxf` and `doc.import_svg` (`"format": "path"`, added to `the_scoped_commands_are_the_reviewed_ones` in `tests/agent_channel.rs`), accepting `path`, `depth` (positive extrusion height), optional `plane` (`xy`/`xz`/`yz`), and optional `at` offset.
   - Extrude each imported `Profile` cleanly into a solid `Body` via `cadio_kernel::extrude`, committing all created feature(s) in a single atomic undoable step (`1` `doc.undo` removes the import).

## 2. Zero-Dependency glTF 2.0 Export (`cadio-exchange`, `cadio-design`, `cadio-app`)

1. **Pure-Rust glTF 2.0 / GLB Codec (`crates/cadio-exchange/src/gltf.rs`)**:
   - Define `GltfMaterial` (`name`, `base_color_factor: [f32; 4]`, `metallic_factor: f32`, `roughness_factor: f32`), `GltfMeshObject` (`name`, `triangles: Vec<Triangle>`, `material: usize`), `GltfNode` (`name`, `mesh: usize`, `placement: OccurrencePlacement`), and `GltfSummary` (`generator`, `mesh_count`, `node_count`, `material_count`, `triangle_count`, `byte_length`, `bounds_min`, `bounds_max`).
   - Implement `write_glb_bytes`, `write_glb`, `write_gltf_json`, `write_gltf`, and `read_glb_summary`:
     - Convert coordinates from document `Unit` to glTF 2.0 standard **metres** (`mm -> 0.001`, `cm -> 0.01`, `m -> 1.0`, `in -> 0.0254`) and emit Y-up/right-handed buffers consistently.
     - Pack interleaved or contiguous `VEC3` `f32` `POSITION` (with exact per-component `min` and `max` bounds on the `accessor`) and `VEC3` `f32` `NORMAL` attributes into a 4-byte aligned binary buffer (`BIN\0` chunk padded with `0x00` for GLB, or embedded `data:application/octet-stream;base64,...` URI for self-contained `.gltf` JSON).
     - Emit `JSON` chunk padded with ASCII spaces (`0x20`) to a 4-byte boundary and valid 12-byte GLB v2 header (`glTF`, version `2`, total byte length).
     - Emit `materials` using `pbrMetallicRoughness` and `nodes` encoding `translation`, `rotation` (quaternion derived from `OccurrencePlacement` Z-spin, X-tilt, Y-roll Euler angles), and unit `scale`.
     - Verify every input mesh is closed before emitting bytes; refuse unclosed meshes or empty scenes without writing to disk.
2. **Design-Source & Multi-SKU Configuration Wiring (`crates/cadio-design`)**:
   - Extend `ExportFormat` (`manifest.rs`) with `Glb` (`"glb"`) and `Gltf` (`"gltf"`), and add `Checked::export_glb` and `Checked::export_gltf` (`export.rs`).
   - Wire `ExportFormat::{Glb, Gltf}` into `export_formats` and `export_configurations` (`config.rs`) so GLB/glTF outputs pass the same atomic pre-write rule check and mesh closure verification across all SKUs before any file is written.
3. **Desktop Scoped Command (`crates/cadio-app`)**:
   - Register reviewed `#[serde(deny_unknown_fields)]` file-export command `doc.export_gltf` (added to `the_scoped_commands_are_the_reviewed_ones`) writing `.glb` (default) or `.gltf` (controlled by path extension or explicit format option) for a selected body or full visible assembly scene with `OccurrencePlacement` transforms and materials.

## 3. ISO 10303 AP214/AP242 + CAx-IF STEP Upgrades (`cadio-exchange`, `cadio-app`)

1. **Three-Stage Exchange Separation & Non-Healing Boundary (`crates/cadio-exchange/src/step.rs`)**:
   - Organize the STEP reader into three explicit stages with clean layered separation and zero silent tolerance inflation (`docs/provenance.md`):
     1. **Stage 1 — Part 21 Lex & Entity Graph**: Tokenize Part 21 `HEADER` and `DATA`, parse both simple entities `#id = TYPE(...);` and **complex instances** `#id = ( TYPE_A(...) TYPE_B(...) ... );`, and validate references and `SI_UNIT`.
     2. **Stage 2 — Analytic / NURBS Translation**: Translate analytic surfaces/curves (`PLANE`, `CYLINDRICAL_SURFACE`, `CONICAL_SURFACE`, `SPHERICAL_SURFACE`, `SURFACE_OF_LINEAR_EXTRUSION`, `LINE`, `CIRCLE`, `ELLIPSE`) and rational/polynomial NURBS (`B_SPLINE_CURVE_WITH_KNOTS` + `RATIONAL_B_SPLINE_CURVE`, `B_SPLINE_SURFACE_WITH_KNOTS` + `RATIONAL_B_SPLINE_SURFACE`) alongside `PRODUCT` / `NEXT_ASSEMBLY_USAGE_OCCURRENCE` / `AXIS2_PLACEMENT_3D` hierarchy and CAx-IF `COLOUR_RGB` / `STYLED_ITEM` attributes.
     3. **Stage 3 — Post-Import Diagnostic Report**: Inspect closed-shell edge pairing, boundary openness, and product/style metadata into `StepSewingDiagnostic` and `StepImportReport` without mutating geometry or silently widening tolerances; geometric healing remains strictly kernel M5.
2. **Part 21 Complex Instances for Rational NURBS (`crates/cadio-exchange/src/step.rs`, `docs/exchange/step-subset.md`, `tests/step_subset.rs`)**:
   - Parse Part 21 complex instances `( ... )` combining `B_SPLINE_CURVE_WITH_KNOTS` + `RATIONAL_B_SPLINE_CURVE` (plus `BOUNDED_CURVE`, `B_SPLINE_CURVE`, `GEOMETRIC_REPRESENTATION_ITEM`, `CURVE`, `REPRESENTATION_ITEM`) into `cadio_model::NurbsCurve` with exact weights (`NurbsCurve::new`), and `B_SPLINE_SURFACE_WITH_KNOTS` + `RATIONAL_B_SPLINE_SURFACE` (plus `BOUNDED_SURFACE`, `B_SPLINE_SURFACE`, `SURFACE`, etc.) into `cadio_model::NurbsSurface` with exact weight grids (`NurbsSurface::new`).
   - Emit valid Part 21 complex instances when writing rational `NurbsCurve` / `NurbsSurface` (when `!is_polynomial()`), while keeping polynomial B-splines compact when all weights equal `1.0`.
   - Update `docs/exchange/step-subset.md` (adding `RATIONAL_B_SPLINE_SURFACE` and complex-instance documentation, plus assembly/CAx-IF entities) and `crates/cadio-exchange/tests/step_subset.rs` so `documented() == implemented()` holds strictly.
3. **Assembly Hierarchy & CAx-IF Styling Export (`crates/cadio-exchange/src/step.rs`)**:
   - Add `StepPartSpec` (part name, `Body`, optional `color_rgb: Option<[f64; 3]>`, placements/occurrences), `StepExportAssembly`, and `write_step_assembly(path: &Path, assembly: &StepExportAssembly) -> Result<(), StepError>` emitting `AP214`/`AP242`-compatible `PRODUCT`, `PRODUCT_DEFINITION_FORMATION`, `PRODUCT_DEFINITION`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`, `ITEM_DEFINED_TRANSFORMATION` over `AXIS2_PLACEMENT_3D` pairs, and CAx-IF `COLOUR_RGB` / `SURFACE_STYLE_FILL_AREA` / `FILL_AREA_STYLE_COLOUR` / `PRESENTATION_STYLE_ASSIGNMENT` / `STYLED_ITEM` linked to each part's `MANIFOLD_SOLID_BREP` or `ADVANCED_FACE` representation.
4. **Post-Import Diagnostic Report & Enriched `doc.import_step` (`crates/cadio-exchange`, `crates/cadio-app`)**:
   - Define `StepSewingDiagnostic` (`total_edges`, `paired_edges`, `open_edges`, `closed`, `warnings`) and `StepImportReport` (`part_name`, `color_rgb`, `unit`, `diagnostic: StepSewingDiagnostic`), and expose `read_step_with_report` and `read_assembly_with_report` in `cadio-exchange::step`.
   - Enrich `doc.import_step` output in `cadio-app` (`ImportStepResult` / `FeatureInfo` compatible extension) with `part_name`, `color_rgb`, `closed`, `open_edges`, and `warnings` so agents and UI diagnostics observe exact imported STEP metadata and openness warnings without silent repair.

## ADDED Requirements

### Requirement: Zero-dependency DXF, SVG, and glTF 2.0 codecs in cadio-exchange

`cadio-exchange` SHALL own DXF/SVG 2D profile extraction (`dxf_to_profiles`, `read_dxf_profiles`, `SvgDrawing`, `SvgEntity`, `read_svg_str`, `read_svg`, `svg_to_profiles`, `read_svg_profiles`) and zero-dependency glTF 2.0 export and inspection (`GltfMaterial`, `GltfMeshObject`, `GltfNode`, `GltfSummary`, `write_glb_bytes`, `write_glb`, `write_gltf_json`, `write_gltf`, `read_glb_summary`) atop `cadio-model` and `cadio-kernel`, with zero external crate, windowing, or cloud dependencies.

#### Scenario: Translate 2D profiles and glTF 2.0 assets through cadio-exchange without core layering violations

- **WHEN** `cadio-exchange` imports closed DXF/SVG 2D contours into `cadio_model::Profile`s or exports `cadio_kernel::Triangle` meshes and `OccurrencePlacement` transforms to `.glb`/`.gltf`
- **THEN** all parsing, unit scaling, coordinate transforms, and binary/JSON packing execute inside `cadio-exchange` atop `cadio-model` and `cadio-kernel` with zero new external crates (`--offline --locked`), zero GPUI/wgpu/windowing references (`just ui-layering`), and explicit refusals on open, degenerate, or unclosed geometry

### Requirement: Three-stage STEP AP214/AP242 + CAx-IF separation with non-healing boundary

`cadio-exchange::step` SHALL organize STEP translation into three explicit stages (Part 21 Lex/Graph -> Analytic/NURBS Translation -> Post-Import Diagnostic Report), keeping `docs/exchange/step-subset.md` and `crates/cadio-exchange/tests/step_subset.rs` synchronized on every dispatched entity type, while keeping geometric healing and tolerance repair strictly in kernel M5 (`cadio-kernel`) per `docs/provenance.md` with zero silent tolerance inflation.

#### Scenario: Separate STEP parsing, rational NURBS/assembly translation, and non-mutating sewing diagnostics

- **WHEN** `read_step_with_report` or `read_assembly_with_report` reads an AP214/AP242 STEP file containing rational NURBS complex instances, `PRODUCT`/`NEXT_ASSEMBLY_USAGE_OCCURRENCE` hierarchy, or `COLOUR_RGB`/`STYLED_ITEM` presentation, including a shell with open edges
- **THEN** Stage 1 parses Part 21 simple and complex instances, Stage 2 constructs exact `cadio_model::{NurbsCurve, NurbsSurface}` and placement/style metadata without altering geometry or inflating tolerances, Stage 3 emits honest `StepSewingDiagnostic` (`closed`, `open_edges`, `warnings`) in `StepImportReport`, and `crates/cadio-exchange/tests/step_subset.rs` agrees with `docs/exchange/step-subset.md`

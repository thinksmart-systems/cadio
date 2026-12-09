# Change: Wave 21 Exchange Ecosystem (DXF/SVG 2D Profile Import, Zero-Dependency glTF 2.0 Export, and STEP AP214/AP242 + CAx-IF Upgrades)

## Why

Waves 18–20 established manufacturing exports (3MF, DXF R12, SVG 1.1), assembly mates, exact B-Rep mirror/patterns, and multi-SKU rule-gated configurations. Three interoperability gaps keep Cadio from exchanging 2D outlines, web/visualization 3D assets, and multi-part styled industrial STEP models cleanly:

1. **No 2D profile import from DXF or SVG**: `cadio-exchange` can write DXF R12 (`AC1009`) and SVG 1.1 drawings, and `read_dxf` parses `LINE`/`ARC`/`CIRCLE`, but engineers cannot import 2D CAD contours from DXF (`LINE`, `ARC`, `CIRCLE`, closed `LWPOLYLINE`/`POLYLINE` with `$INSUNITS`) or SVG 1.1 (`<line>`, `<rect>`, `<circle>`, `<polyline>`, `<polygon>`, `<path>`) into closed outer-CCW + nested-CW-hole `cadio_model::Profile`s or extrude them in the desktop shell (`doc.import_dxf`, `doc.import_svg`).
2. **No zero-dependency glTF 2.0 / GLB export**: `cadio-design` and `cadio-app` can export STL, STEP, 3MF, DXF, and SVG, but lack standard binary `.glb` and `.gltf` 2.0 export with metres unit conversion, PBR materials, bounding `min`/`max` attributes, and `OccurrencePlacement` TRS node transforms wired through rule-gated `export_formats`, `export_configurations`, and `doc.export_gltf`.
3. **Single-part polynomial-only STEP subset without CAx-IF styling or post-import diagnostics**: `cadio-exchange::step` currently refuses `RATIONAL_B_SPLINE_CURVE` and `RATIONAL_B_SPLINE_SURFACE` complex instances, has no multi-part styled assembly writer (`PRODUCT`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`, `AXIS2_PLACEMENT_3D`, `COLOUR_RGB`, `STYLED_ITEM`), and returns only a raw `Body` or `Assembly` from `read_step`/`read_assembly` without a structured post-import sewing/diagnostic report (`StepSewingDiagnostic`, `StepImportReport`) surfaced in `doc.import_step`.

## What Changes

- **DXF & SVG 2D Profile Import (`cadio-exchange`, `cadio-app`)**:
  - Add `dxf_to_profiles` and `read_dxf_profiles` in `cadio-exchange::dxf`, extending DXF parsing to `LINE`, `ARC`, `CIRCLE`, and closed `LWPOLYLINE`/`POLYLINE` entities, honoring `$INSUNITS`, chaining contours deterministically into outer CCW + nested CW hole `cadio_model::Profile`s, and explicitly refusing open, self-crossing, or degenerate contours.
  - Add a zero-dependency SVG 1.1 reader (`SvgDrawing`, `SvgEntity`, `read_svg_str`, `read_svg`, `svg_to_profiles`, `read_svg_profiles`) in `cadio-exchange::svg` parsing `<line>`, `<rect>`, `<circle>`, `<polyline>`, `<polygon>`, and `<path d="M/m L/l H/h V/v A/a Z/z">` with Y-down to Y-up coordinate flip and physical unit scaling into closed `Profile`s.
  - Register reviewed closed-schema path-taking commands `doc.import_dxf` and `doc.import_svg` in `cadio-app` (updated in `the_scoped_commands_are_the_reviewed_ones`), importing and extruding closed contour(s) in a single undoable step.
- **Zero-Dependency glTF 2.0 Export (`cadio-exchange`, `cadio-design`, `cadio-app`)**:
  - Add pure-Rust glTF 2.0 / GLB module `cadio-exchange::gltf` (`GltfMaterial`, `GltfMeshObject`, `GltfNode`, `GltfSummary`, `write_glb_bytes`, `write_glb`, `write_gltf_json`, `write_gltf`, `read_glb_summary`) emitting spec-compliant glTF 2.0 (4-byte padded JSON + BIN chunks, metres unit scaling, `POSITION`/`NORMAL` accessors with `min`/`max` bounds, `pbrMetallicRoughness`, and TRS node transforms from `OccurrencePlacement`).
  - Extend `cadio-design` `ExportFormat::{Glb, Gltf}` and `Checked::{export_glb, export_gltf}`, wired into rule-gated `export_formats` and atomic `export_configurations` (writing zero files if any rule fails or any mesh fails closure).
  - Register reviewed closed-schema command `doc.export_gltf` in `cadio-app` (supporting `.glb` and `.gltf` outputs).
- **ISO 10303 AP214/AP242 + CAx-IF STEP Upgrades (`cadio-exchange`, `cadio-app`)**:
  - Structure STEP translation along a 3-stage layered pipeline (**Part 21 Lex/Graph -> Analytic/NURBS Translation -> Post-Import Diagnostic Report**), keeping geometric healing strictly inside kernel M5 per `docs/provenance.md` and `docs/provenance.md` with zero silent tolerance inflation.
  - Support Part 21 Complex Instances (`(...)`) for rational NURBS (`RATIONAL_B_SPLINE_CURVE` and `RATIONAL_B_SPLINE_SURFACE` read/write preserving weights into `cadio_model::{NurbsCurve, NurbsSurface}`), updating `docs/exchange/step-subset.md` and `crates/cadio-exchange/tests/step_subset.rs` so the documented and implemented dispatch sets stay identical.
  - Add multi-part assembly hierarchy & CAx-IF styling export (`StepPartSpec`, `StepExportAssembly`, `write_step_assembly`, `PRODUCT`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`, `AXIS2_PLACEMENT_3D`, `COLOUR_RGB`, `STYLED_ITEM`).
  - Add post-import sewing/diagnostic reporting (`StepSewingDiagnostic`, `StepImportReport`, `read_step_with_report`, `read_assembly_with_report`) and enrich `doc.import_step` output with `part_name`, `color_rgb`, `closed`, `open_edges`, and `warnings`.

## Impact

- Affected specs: `cadio-architecture`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-exchange`, `cadio-design`, `cadio-app`.
- Affected docs/tests: `docs/exchange/step-subset.md`, `crates/cadio-exchange/tests/step_subset.rs`, and `the_scoped_commands_are_the_reviewed_ones` in `crates/cadio-app/tests/agent_channel.rs`.
- Preserves `docs/architecture.md` dependency direction, zero new external crate dependencies (`--offline --locked`), `docs/provenance.md` admission rules, zero-tolerance-inflation contract, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, and fixed shell chrome (`112 px` / `66 px`).

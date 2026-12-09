# Tasks

## 1. OpenSpec

- [ ] 1.1 Author `openspec/changes/wave21-exchange-ecosystem/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cadio-architecture/spec.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. DXF & SVG 2D Profile Import (`crates/cadio-exchange`, `crates/cadio-app`)

- [x] 2.1 Extend `crates/cadio-exchange/src/dxf.rs` to parse closed `LWPOLYLINE`/`POLYLINE` alongside `LINE`/`ARC`/`CIRCLE`, honor `$INSUNITS`, and implement `dxf_to_profiles` and `read_dxf_profiles` chaining closed outer CCW + nested CW hole `Profile`s while refusing open/degenerate/self-crossing contours.
- [x] 2.2 Add SVG 1.1 reader (`SvgDrawing`, `SvgEntity`, `read_svg_str`, `read_svg`, `svg_to_profiles`, `read_svg_profiles`) in `crates/cadio-exchange/src/svg.rs` parsing `<line>`, `<rect>`, `<circle>`, `<polyline>`, `<polygon>`, and `<path d="M/m L/l H/h V/v A/a Z/z">` with Y-down to Y-up flip and unit scaling into closed `Profile`s.
- [x] 2.3 Add public-interface tests in `crates/cadio-exchange/tests/` covering DXF and SVG 2D profile import round-trips, holes, unit scaling, `$INSUNITS`, Y-flip, and explicit refusals for open/degenerate contours.
- [x] 2.4 Register reviewed closed-schema path-taking commands `doc.import_dxf` and `doc.import_svg` in `crates/cadio-app` (updating `the_scoped_commands_are_the_reviewed_ones`) extruding closed imported contour(s) in 1 undo step, with public-interface tests.

## 3. Zero-Dependency glTF 2.0 Export (`crates/cadio-exchange`, `crates/cadio-design`, `crates/cadio-app`)

- [x] 3.1 Implement `crates/cadio-exchange/src/gltf.rs` (`GltfMaterial`, `GltfMeshObject`, `GltfNode`, `GltfSummary`, `write_glb_bytes`, `write_glb`, `write_gltf_json`, `write_gltf`, `read_glb_summary`) emitting valid glTF 2.0 (4-byte aligned JSON + BIN chunks, metres unit conversion, `POSITION`/`NORMAL` + min/max bounds, `pbrMetallicRoughness`, TRS node transforms from `OccurrencePlacement`).
- [x] 3.2 Extend `crates/cadio-design` (`ExportFormat::{Glb, Gltf}`, `Checked::{export_glb, export_gltf}`, `export_formats`, and atomic `export_configurations`) and add public-interface tests verifying GLB/glTF round-trips and atomic refusal on unclosed meshes or failing rules.
- [x] 3.3 Register reviewed closed-schema command `doc.export_gltf` in `crates/cadio-app` (updating `the_scoped_commands_are_the_reviewed_ones`), with public-interface tests covering `.glb`/`.gltf` export, units, transforms, and path/closure refusals.

## 4. ISO 10303 AP214/AP242 + CAx-IF STEP Upgrades (`crates/cadio-exchange`, `crates/cadio-app`)

- [x] 4.1 Refactor `crates/cadio-exchange/src/step.rs` around 3-stage exchange separation (Part 21 Lex/Graph -> Analytic/NURBS Translation -> Post-Import Diagnostic Report) with zero silent tolerance inflation (geometric healing strictly kernel M5 per `docs/provenance.md` & `docs/provenance.md`).
- [x] 4.2 Add Part 21 Complex Instance read/write for rational NURBS (`RATIONAL_B_SPLINE_CURVE`, `RATIONAL_B_SPLINE_SURFACE`) preserving weights into `cadio_model::{NurbsCurve, NurbsSurface}`, and update `docs/exchange/step-subset.md` and `crates/cadio-exchange/tests/step_subset.rs`.
- [x] 4.3 Add assembly hierarchy & CAx-IF styling export (`StepPartSpec`, `StepExportAssembly`, `write_step_assembly`, `PRODUCT`, `NEXT_ASSEMBLY_USAGE_OCCURRENCE`, `AXIS2_PLACEMENT_3D`, `COLOUR_RGB`, `STYLED_ITEM`) in `crates/cadio-exchange/src/step.rs`.
- [x] 4.4 Implement `StepSewingDiagnostic`, `StepImportReport`, `read_step_with_report`, and `read_assembly_with_report` in `crates/cadio-exchange/src/step.rs`, enrich `doc.import_step` output (`part_name`, `color_rgb`, `closed`, `open_edges`, `warnings`) in `crates/cadio-app`, and add public-interface tests for rational NURBS, styled STEP assemblies, and post-import diagnostic reports.

## 5. Verification

- [x] 5.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and workspace tests (including `step_subset` and `the_scoped_commands_are_the_reviewed_ones`).

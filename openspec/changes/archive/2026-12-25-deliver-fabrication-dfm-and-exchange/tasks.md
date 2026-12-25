# Tasks: Fabrication DFM Rules and 3MF / 2D Profile Exchange

## 1. 3MF Export
- [x] Implement pure-Rust 3MF OPC archive writer in `cadio-exchange` preserving document units, placed occurrences, watertight triangle meshes, and per-body `<basematerials>` color metadata.
- [x] Add `doc.export_3mf` command in `cadio-app` and `--export-3mf <out.3mf>` flag to `cadio eval`.
- [x] Add round-trip unit & integration tests verifying valid ZIP/XML structure, enclosed volume agreement with B-Rep mass properties, material count preservation, and explicit refusal on open/degenerate shells.

## 2. SVG / DXF 2D Profile Import
- [x] Implement SVG path (`M/L/H/V/A/Z`, explicit Bezier approximation reporting) and DXF (`LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`) 2D loop readers in `cadio-exchange` producing `cadio_model::Profile` plus an explicit coverage/approximation report.
- [x] Expose `Profile::from_svg` / `Profile::from_dxf` in `cadio-design` (with deterministic fixture tests and negative controls for open, self-crossing, and unsupported entities).

## 3. 3D-Printing DFM Rules (`max_overhang`, `print_clearance`)
- [x] Implement deterministic `evaluate_overhang` in `cadio-kernel` (analytic closed-form for planes/cylinders/cones + deterministic grid sampling for NURBS; excludes build-plate contact faces).
- [x] Add `Rule::max_overhang(limit, build_axis)` and `Rule::print_clearance(Process::{Fdm, Sla, Sls})` to `cadio-design` and `eval.rs`, integrated into `rules::check_with_assembly`.
- [x] Add closed-form overhang tests (e.g. 45° chamfer pass vs 60° cantilever overhang fail naming exact `FaceId`) and print-clearance pass/fail tests.

## 4. CNC Machinability DFM Rules & CLI Gate
- [x] Implement deterministic `evaluate_cnc_machinability` in `cadio-kernel` (concave internal corner radius check, BVH-backed tool-axis undercut visibility check supporting multi-setup axes, and pocket depth-to-radius/width aspect ratio check).
- [x] Add `Rule::min_internal_fillet(min_radius, tool_axis)`, `Rule::no_undercuts(tool_axes)`, and `Rule::max_pocket_aspect_ratio(max_ratio, tool_axis)` to `cadio-design` and `eval.rs`, integrated into `rules::check_with_assembly`.
- [x] Surface 3D-printing & CNC DFM findings in `observe.lint` and add `--strict-dfm` to `cadio eval`.
- [x] Add closed-form CNC DFM tests (sharp internal pocket corner fail vs filleted pass, T-slot undercut fail under 3-axis `Axis::Z` vs pass when accessible, deep narrow slot aspect-ratio fail).

## 5. Lightweight Z-Sweep Print Preview
- [x] Add a `Print Preview` Z-sweep control in `cadio-app` (`shell_nsh`) driving the live section plane from build-plate `min_proj` to `max_proj` with overhang face highlighting.

## 6. Verification Gates
- [x] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just deny`, `just clippy`, `just test-fast`, `just test-dsl`, and `just spec-check`.

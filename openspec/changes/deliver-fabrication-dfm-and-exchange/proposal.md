# Proposal: Fabrication DFM Rules and 3MF / 2D Profile Exchange

## Why

Cadio delivers exact B-Rep/NURBS geometry and industrial STEP AP214/AP242 exchange, plus wall-thickness, fit, and clearance rules (`docs/adr/0023`). To close the end-to-end physical fabrication loop ("Design → Verify → Fabricate"), users and agents also need:

1. **3MF export** carrying units, watertight triangle meshes, and per-body material/color metadata for modern multi-material 3D printing slicers.
2. **2D SVG and DXF profile import** so laser-cut outlines, logos, mounting footprints, and vendor 2D drawings become exact Cadio `Profile` loops without manual coordinate transcription.
3. **3D-printing DFM rules** (`Rule::max_overhang`, `Rule::print_clearance`) evaluated deterministically in `cadio-design` / `cadio-kernel` against a declared build direction and process preset (`Fdm`, `Sla`, `Sls`), plus a lightweight desktop Z-sweep layer preview mode reusing the live section plane.
4. **CNC machinability DFM rules** (`Rule::min_internal_fillet`, `Rule::no_undercuts`, `Rule::max_pocket_aspect_ratio`) evaluated deterministically in `cadio-kernel` against declared 3-axis / multi-setup tool approach directions and surfaced through `observe.lint` and `cadio eval --strict-dfm`.

## What changes

1. **3MF Writer (`cadio-exchange` + `cadio-app`)**: Export watertight B-Rep bodies and placed assemblies to valid OPC/3MF archives (`doc.export_3mf`, `cadio eval --export-3mf`), preserving document units, occurrence placements, and per-body material/color assignments, while refusing open or degenerate meshes explicitly.
2. **SVG / DXF 2D Profile Reader (`cadio-exchange` + `cadio-design`)**: Parse closed 2D line and circular-arc loops from SVG and DXF into exact `cadio_model::Profile` values, reporting approximated Bezier/spline segments explicitly and refusing open, self-crossing, or unsupported entities by name.
3. **Declarative 3D-Printing & CNC DFM Rules (`cadio-kernel` + `cadio-design` + `cadio-app`)**:
   - Add `Rule::max_overhang(angle, build_axis)` and `Rule::print_clearance(process)` to `cadio-design::Rule`, backed by deterministic face-normal overhang evaluation in `cadio-kernel` that reports exact worst-case overhang angles and offending face IDs.
   - Add `Rule::min_internal_fillet(min_radius, tool_axis)`, `Rule::no_undercuts(tool_axis)`, and `Rule::max_pocket_aspect_ratio(max_ratio, tool_axis)` evaluated deterministically on exact B-Rep faces/edges in `cadio-kernel`, surfaced in `observe.lint` and gated via `cadio eval --strict-dfm`.
4. **Lightweight Layer-by-Layer Z-Sweep Preview (`cadio-app`)**: Add an interactive print-build Z-sweep preview in the desktop viewport reusing the live section clipping plane with overhang face highlighting, so designers can visually inspect internal cavities and unsupported ledges without leaving Cadio.

### Non-goals

- Does not implement a full G-code slicer, toolpath/CAM generator, post-processor, or CNC/printer machine controller.
- Does not claim lossless STEP feature-history round-tripping through 3MF (3MF is explicitly a tessellated fabrication output).
- Does not silently approximate open/self-crossing 2D paths into valid solids without reporting a refusal.

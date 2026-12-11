## ADDED Requirements

### Requirement: Reviewed closed-schema doc.import_dxf and doc.import_svg commands

The command registry SHALL register closed-schema `#[serde(deny_unknown_fields)]` path-taking commands `doc.import_dxf` and `doc.import_svg` (listed in `the_scoped_commands_are_the_reviewed_ones`), importing closed 2D contours from DXF or SVG 1.1 into `Profile`s and extruding them in one undoable step (`doc.undo` / `doc.redo`) while refusing open, degenerate, or disallowed-path inputs without mutating the document.

#### Scenario: Import and extrude closed DXF and SVG profiles in one undo step

- **WHEN** `doc.import_dxf` or `doc.import_svg` is invoked with an allowed file path containing closed outer (and optional hole) contours (`LINE`/`ARC`/`CIRCLE`/closed `LWPOLYLINE`/`POLYLINE` with `$INSUNITS`, or `<line>`/`<rect>`/`<circle>`/`<polyline>`/`<polygon>`/`<path>` with Y-down to Y-up flip and unit scaling) and a positive extrusion `depth`
- **THEN** the command validates and extrudes the imported `Profile`(s) into solid geometry matching exact contour area × depth, records the edit in one undo step (`doc.undo` removes it cleanly and `doc.redo` restores it), and rejects unknown fields, disallowed paths, or open/degenerate contours with zero document mutation

### Requirement: Reviewed closed-schema doc.export_gltf command

The command registry SHALL register closed-schema `#[serde(deny_unknown_fields)]` path-taking command `doc.export_gltf` (listed in `the_scoped_commands_are_the_reviewed_ones`), exporting the selected body or visible scene occurrences as valid metres-scaled glTF 2.0 (`.glb` or `.gltf`) with `POSITION`/`NORMAL` bounds, `pbrMetallicRoughness` material metadata, and TRS node transforms from `OccurrencePlacement`, refusing disallowed paths, unknown targets, or unclosed meshes without writing to disk.

#### Scenario: Export GLB or glTF 2.0 via reviewed doc.export_gltf command

- **WHEN** `doc.export_gltf` executes with an allowed `.glb` or `.gltf` output path on a valid closed document or assembly
- **THEN** the file is written cleanly with valid glTF 2.0 structure (verified by `read_glb_summary` for `.glb`), unknown fields or disallowed paths refuse cleanly, and an unclosed mesh leaves zero files on disk

### Requirement: Enriched doc.import_step diagnostics for part name, color, closure, and warnings

`doc.import_step` SHALL surface post-import STEP metadata and non-mutating sewing diagnostics from `StepImportReport` (`part_name`, `color_rgb`, `closed`, `open_edges`, and `warnings`) in its command output while preserving exact imported B-Rep geometry and zero silent tolerance inflation.

#### Scenario: Observe part_name, color_rgb, closed, open_edges, and warnings from doc.import_step

- **WHEN** `doc.import_step` imports a valid AP214/AP242 STEP file carrying `PRODUCT` metadata, CAx-IF `COLOUR_RGB`/`STYLED_ITEM` color, rational NURBS, or shell boundary openness diagnostics
- **THEN** the `doc.import_step` response reports `part_name`, `color_rgb`, `closed`, `open_edges`, and `warnings` accurately alongside the imported feature without silently inflating tolerances or hiding open edges

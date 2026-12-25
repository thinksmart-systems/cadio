## ADDED Requirements

### Requirement: 3MF export preserves watertight geometry, units, and per-body materials

`cadio-exchange` and the command surface (`doc.export_3mf`, `cadio eval --export-3mf`) SHALL export valid OPC/3MF archives containing document units, placed occurrence meshes, and `<basematerials>` entries derived from per-body material assignments. Export SHALL verify watertight manifold closure and positive enclosed volume, and SHALL refuse open or degenerate bodies by name rather than writing invalid meshes.

#### Scenario: Multi-material assembly exports valid 3MF with preserved volume and materials

- **WHEN** `doc.export_3mf` is invoked on a multi-body assembly with `BrushedAluminum` and `Copper` materials
- **THEN** a valid 3MF ZIP archive is written whose mesh enclosed volume matches the B-Rep mass report within tessellation tolerance and whose `<basematerials>` entries encode each assigned material

#### Scenario: Open sheet body is refused during 3MF export

- **WHEN** `doc.export_3mf` is invoked on a document containing an open non-manifold sheet body
- **THEN** export fails with a named refusal identifying the non-watertight body and writes no corrupt output file

### Requirement: SVG and DXF readers report exactness vs approximation when importing 2D profiles

`cadio-exchange` SHALL import closed 2D line and circular-arc loops from SVG and DXF files into exact `Profile` values without converting analytic arcs into polylines. Any approximated Bezier or spline segment SHALL be reported explicitly with its chord tolerance in the import report, and open or self-crossing loops SHALL be refused by name.

#### Scenario: Closed DXF outline with arcs imports as an exact Profile

- **WHEN** a DXF file containing a closed `LWPOLYLINE` with line and bulge-arc segments is imported
- **THEN** the resulting `Profile` preserves exact line and circular-arc segments, reports zero approximations, and extrudes to closed-form volume

#### Scenario: Open or self-crossing SVG path is refused explicitly

- **WHEN** an SVG file containing an unclosed or self-intersecting path is imported as a solid profile
- **THEN** import refuses the path with a diagnostic naming the defect rather than silently closing or healing it

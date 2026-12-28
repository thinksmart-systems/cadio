## ADDED Requirements

### Requirement: Semantic MBD/PMI persists in Document Programs, exports to 2D sheets, and round-trips losslessly through STEP AP242

The Document Program SHALL persist `doc.add_datum_feature` and `doc.add_fcf` in `.cadio` with deterministic replay and atomic undo/redo, expose read-only `observe.pmi_validate` without mutating document revision, render projected semantic PMI in SVG/PDF/DXF drawing sheets, and round-trip all 8 geometric tolerance characteristics, `MMC`/`LMC` modifiers, and datum frames through STEP AP242 (`GEOMETRIC_TOLERANCE` subtypes and `DATUM_FEATURE`/`DATUM_SYSTEM`).

#### Scenario: Semantic PMI round-trips through .cadio replay, 2D SVG/PDF/DXF sheets, and STEP AP242 without semantic loss

- **WHEN** a document defines `DatumFeature`s and `SemanticFeatureControlFrame`s covering all 8 GD&T characteristics with `MMC`/`LMC` modifiers and datum frames, validates them via `observe.pmi_validate`, exports SVG/PDF/DXF drawing sheets and a STEP AP242 file, and reads the STEP AP242 file back
- **THEN** `.cadio` replay reproduces identical PMI anchors and `observe.pmi_validate` verdicts without changing `session.revision()`, SVG/PDF/DXF sheets contain every projected datum and feature control frame, and STEP AP242 readback recovers all 8 tolerance kinds, tolerance values, modifiers, datum precedence, and target associations losslessly

#### Scenario: Invalid PMI command payloads refuse atomically without altering document revision

- **WHEN** a caller invokes `doc.add_fcf` with a non-positive tolerance, invalid datum letter, or unknown anchor ID
- **THEN** the command returns `CommandError::Refused` naming the offending argument while keeping document revision and existing PMI intact

### Requirement: 2D Drawing Import loads DXF R12/R2010 and SVG 1.1 sheets into DrawingSheet with explicit unmapped-entity provenance diagnostics

`cadio-exchange::drawing_import` and `doc.import_drawing` SHALL import existing DXF R12 (`AC1009`), DXF R2010 (`AC1024`), and SVG 1.1 2D engineering drawings into a Cadio `DrawingSheet`, preserving layers, linetypes, 2D geometry, dimensions, callouts, and title-block metadata while emitting a deterministic `DrawingImportReport` recording preserved, approximated, and unmapped entities.

#### Scenario: Existing DXF R12/R2010 and SVG 1.1 engineering drawings import into DrawingSheet with complete provenance counts

- **WHEN** `cadio_exchange::drawing_import` (and `doc.import_drawing`) imports a multi-layer DXF R12/R2010 drawing and an SVG 1.1 drawing containing layers, dashed/center/continuous linetypes, geometry, dimensions, text/leader callouts, title-block metadata, plus one unsupported entity (`3DSOLID` in DXF or `<foreignObject>` in SVG)
- **THEN** the resulting `DrawingSheet` preserves every layer, linetype, dimension, callout, and title-block field deterministically, and `DrawingImportReport` explicitly names the unmapped `3DSOLID` / `<foreignObject>` entity (type, layer, and location) with zero silent drops

#### Scenario: Proprietary DWG or malformed 2D drawing files refuse explicitly by name

- **WHEN** a caller attempts to import a `.dwg` file or a syntactically truncated/malformed DXF or SVG file
- **THEN** `drawing_import` refuses upfront with a typed `DrawingImportError` (`UnsupportedFormat("DWG")` or syntax diagnostic) without mutating document state

### Requirement: Multi-axis CAM toolpaths, deterministic RS-274 G-code export, and read-only modal CAE observations integrate cleanly into Document Programs

The Document Program SHALL persist `doc.generate_toolpath` and support `doc.export_gcode` emitting deterministic ISO 6983 RS-274 G-code, alongside read-only `observe.cam_verify` and read-only `observe.modal_estimate` (always emitting `early_warning_only: true` and `EARLY_WARNING_DISCLAIMER` without mutating document revision).

#### Scenario: Multi-axis CAM setup exports byte-identical RS-274 G-code and read-only observe.modal_estimate leaves revision unchanged

- **WHEN** a document defines `Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, and `Indexed5Axis` toolpaths via `doc.generate_toolpath`, inspects them via `observe.cam_verify`, exports G-code via `doc.export_gcode`, and evaluates a cantilever beam via `observe.modal_estimate`
- **THEN** two consecutive `doc.export_gcode` runs produce byte-identical pure-ASCII ISO 6983 RS-274 G-code containing exact unit/modal/spindle/cycle/indexed-rotary blocks, `observe.cam_verify` reports zero gouges and scallop compliance, and `observe.modal_estimate` returns cantilever frequencies (`<= 3%` error) with `early_warning_only: true` while leaving `session.revision()` and undo history unchanged

#### Scenario: Gouging CAM setups or under-constrained modal requests refuse explicitly without mutating document state

- **WHEN** `doc.generate_toolpath` encounters a gouging or inaccessible cutter, `doc.export_gcode` receives an empty/invalid toolpath, or `observe.modal_estimate` is called on a multi-body assembly without `body_id` or with non-positive density
- **THEN** the command returns `CommandError::Refused` naming the violation while leaving document revision and geometry intact

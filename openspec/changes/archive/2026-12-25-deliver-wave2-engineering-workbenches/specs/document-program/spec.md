## ADDED Requirements

### Requirement: Sheet metal features, bend-table observation, and layered flat-pattern DXF export persist and replay deterministically

The Document Program SHALL support `doc.sheet_base_flange`, `doc.sheet_edge_flange`, and `doc.sheet_corner_relief` with deterministic `.cadio` replay and undo/redo, read-only `observe.sheet_metal` bend-table inspection without mutating document revision, and `doc.export_flat_pattern_dxf` emitting 7-bit ASCII DXF R12 (`AC1009`) separated into `OUTER_CUT`, `BEND_UP`, `BEND_DOWN`, `RELIEF_CUT`, and `DIMENSIONS` layers.

#### Scenario: Sheet metal bracket replays identically and answers `observe.sheet_metal` read-only

- **WHEN** a document constructs a `2.0 mm` sheet metal bracket using `doc.sheet_base_flange`, `doc.sheet_edge_flange` (`angle = 90°`, `inside_radius = 3.0 mm`, `k_factor = 0.40`), and `doc.sheet_corner_relief`, saves to `.cadio`, reloads, and calls `observe.sheet_metal`
- **THEN** the replayed 3D solid matches the live solid's volume, face count, and bend table bit-for-bit, `observe.sheet_metal` reports thickness, K-factor, flat bounding dimensions, unfolded area, and every bend row (`bend_id`, `angle_deg`, `inside_radius_mm`, `k_factor`, `bend_allowance_mm`, `bend_deduction_mm`, `direction`), and document revision remains unchanged after `observe.sheet_metal`

#### Scenario: Flat-pattern DXF R12 export writes distinct bend-up, bend-down, relief, and outer-cut layers

- **WHEN** `doc.export_flat_pattern_dxf` exports a validated Z-bracket containing one upward bend, one downward bend, and corner relief cuts
- **THEN** the written DXF R12 (`AC1009`) file contains closed outer perimeter entities on layer `OUTER_CUT`, the upward bend centerline on `BEND_UP`, the downward bend centerline on `BEND_DOWN`, and relief cutout contours on `RELIEF_CUT`, with overall flat span matching closed-form bend allowance math within `1e-3 mm`

#### Scenario: Sheet metal observation or DXF export on non-sheet or unflattenable bodies refuses atomically

- **WHEN** `observe.sheet_metal` or `doc.export_flat_pattern_dxf` targets a solid without valid developable sheet metal topology (such as a sphere, forged prism, or self-intersecting bend) or a path outside allowed output directories
- **THEN** the command returns `CommandError::Refused` naming the entity and reason, leaves document revision intact, and creates no partial DXF file on disk

### Requirement: Associative BOM callout balloons and orthographic break views persist on drawing sheets and export across SVG, PDF, and DXF

`cadio-model::drawing` and drawing commands SHALL persist associative `BomBalloon` annotations and orthographic `BreakViewSpec` intervals on named drawing sheets. Resolved balloons SHALL synchronize item numbers dynamically with `observe.bom`, associative dimensions across breaks SHALL retain true unshortened B-Rep values, and SVG 1.1, Vector PDF 1.4, and DXF R12 exports SHALL render identical balloons, break lines, and dimensions.

#### Scenario: Assembly BOM balloons stay synchronized with `observe.bom` across edits and exports

- **WHEN** an assembly drawing sheet adds associative BOM balloons for three distinct component definitions, exports to SVG, Vector PDF, and DXF, and then adds a fourth component occurrence that shifts canonical BOM ordering
- **THEN** re-resolving and re-exporting the sheet updates every balloon's item number automatically to match the new `observe.bom` table with zero manual balloon edits, and SVG, PDF, and DXF outputs contain the exact matching item numbers and leader lines

#### Scenario: Orthographic break view persists across `.cadio` save/reload and preserves true dimension text across formats

- **WHEN** a drawing sheet attaches a horizontal `Zigzag` break interval removing the middle `360.0 mm` of a `600.0 mm` beam alongside an associative overall length dimension, saves to `.cadio`, reloads, and exports to SVG, PDF, and DXF
- **THEN** all three exported formats draw the shortened beam with crisp break-line geometry and display the exact unshortened B-Rep dimension `"600.00"` (never the shortened paper span)

#### Scenario: Invalid break specifications or dangling balloon targets refuse without mutating the sheet

- **WHEN** a command attempts to attach overlapping or out-of-range break intervals, apply a break to an isometric view, or attach a BOM balloon to a nonexistent or deleted occurrence
- **THEN** the command refuses atomically with `CommandError::Refused` naming the view or occurrence while leaving the drawing sheet and document revision unchanged

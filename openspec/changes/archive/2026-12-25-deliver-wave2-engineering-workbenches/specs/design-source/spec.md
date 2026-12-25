## ADDED Requirements

### Requirement: Built-in standard-parts library constructs deterministic ISO fasteners, helical threads, gears, bearings, and extrusions

`cadio-design::standard` SHALL provide typed, deterministic Rust builders for ISO metric fasteners (hex bolts, SHCS, hex nuts, washers), true helical and schematic cosmetic threads, involute spur and helical gears, rolling bearings, and aluminum T-slot extrusions usable directly in `eval_rust_dsl` without any plugin runtime. Existing `cadio-design::stdlib` entry points SHALL stay compatible, and invalid dimensions SHALL refuse upfront with a typed error.

#### Scenario: ISO M8 hex bolt with true helical thread and matching hex nut build deterministically

- **WHEN** a design source constructs an ISO `M8 × 25 mm` hex bolt (ISO 4017, `pitch = 1.25 mm`, `ThreadMode::TrueHelical`, `lead_in_turns = 0.5`) and an ISO `M8` hex nut (ISO 4032, `across_flats = 13.0 mm`, `height = 6.8 mm`) via `cadio_design::standard`
- **THEN** both parts lower to deterministic `.cadio` commands, build as closed validated manifold solids (`validate()`), match ISO 4017/4032 across-flats and pitch/minor-diameter bounds within `1e-3 mm`, and produce byte-identical topology and `EntityId` sequences on repeat evaluation
- **AND** switching the bolt to `ThreadMode::Cosmetic` yields a lighter schematic shank carrying the exact `M8×1.25` thread specification metadata

#### Scenario: Involute spur and helical gears match closed-form pitch, base, and tooth-thickness geometry

- **WHEN** a design source constructs a spur gear (`m = 2.0 mm`, `z = 20`, `alpha = 20°`, `backlash = 0.1 mm`, `face_width = 10.0 mm`, `bore = 10.0 mm`, `keyway = 3.0 × 1.4 mm`) and a helical gear (`beta = 15°`) via `cadio_design::standard`
- **THEN** both gears lower and evaluate in pure Rust as closed validated solids whose pitch diameter equals `m * z = 40.0 mm`, base diameter equals `m * z * cos(20°) ≈ 37.5877 mm`, and pitch-circle tooth thickness equals `pi * m / 2 - backlash` within `1e-3 mm`

#### Scenario: Rolling bearings and aluminum T-slot extrusions evaluate directly in `eval_rust_dsl`

- **WHEN** a Rust DSL script invokes standard `608` rolling bearing (`8 × 22 × 7 mm`) and `2020` aluminum T-slot extrusion (`length = 200.0 mm`) builders inside `eval_rust_dsl`
- **THEN** both parts compile and evaluate cleanly without any external plugin host or Wasm runtime, matching exact nominal bounding envelopes and deterministic `EntityId` assignments

#### Scenario: Invalid standard-part dimensions refuse upfront with typed diagnostics

- **WHEN** a caller requests a fastener with `pitch_mm <= 0.0` or `pitch_mm >= 0.5 * nominal_diameter_mm`, a gear with `z < 5`, `module_mm <= 0.0`, or a bore plus keyway that cuts through the root diameter, a bearing with `outer_dia_mm <= bore_dia_mm`, or an extrusion with non-positive size or length
- **THEN** `cadio-design::standard` refuses with a typed error naming the component and offending parameter without emitting partial document records

### Requirement: Design sources declare parametric sheet metal parts and gate flat-pattern DXF delivery

`cadio-design::sheet_metal` SHALL provide a typed `SheetMetal` fluent builder (usable in Rust source and `eval_rust_dsl`) for constant-thickness base flanges, edge bend flanges (bend angle, length, inside radius, K-factor or bend allowance/deduction), and corner bend reliefs (`Rectangular`, `Obround`, `Tear`). Sheet metal parts SHALL participate in `Checked` rule verification and rule-gated flat-pattern DXF export.

#### Scenario: Sheet metal U-channel authored in Rust DSL lowers cleanly and passes gated flat-pattern export

- **WHEN** a design source defines a `2.0 mm` aluminum U-channel with `SheetMetal::base_flange`, two opposing `90°` `edge_flange` calls (`inside_radius = 3.0 mm`, `k_factor = 0.40`), and `corner_relief(ReliefKind::Rectangular)` and checks it via `Checked`
- **THEN** the design lowers deterministically to `.cadio` sheet metal commands, validates as a closed 3D solid, and exports a layered flat-pattern DXF whose unfolded span matches the closed-form K-factor bend allowance formula within `1e-3 mm`

#### Scenario: Invalid sheet metal DSL parameters or failing design rules block lowering and export

- **WHEN** a sheet metal design declares a K-factor outside `(0.0, 1.0]`, a non-positive thickness, an unresolved edge selector, or fails an attached engineering `Rule` (such as minimum wall or clearance)
- **THEN** invalid declarations refuse before lowering with a typed error naming the feature and parameter, and rule-failing sheet metal parts are refused at `Checked` flat-pattern DXF export with no partial DXF written

## ADDED Requirements

### Requirement: Part mirror and linear/circular assembly patterns in design source and L1/L2 DSL

`cadio-design` SHALL support `Part::mirror(Plane)` (with `cadio_kernel::pcurve::fill_pcurves`), `Assembly::pattern_linear`, and `Assembly::pattern_circular`, expanding assembly patterns deterministically into placed `Occurrence`s counted in the bill of materials with zero duplicate solid geometry, and SHALL round-trip these operations through L1/L2 `eval_rust_dsl` and `lift_document`.

#### Scenario: Mirror a part and expand linear/circular assembly patterns via DSL and lift

- **WHEN** a Rust design source invokes `Part::mirror` across an arbitrary `Plane`, `Assembly::pattern_linear`, or `Assembly::pattern_circular`, and is evaluated via `eval_rust_dsl` or lifted from a `Document` via `lift_document`
- **THEN** `Part::mirror` produces a closed exact reflected solid preserving outward orientation and volume, `Assembly::pattern_linear` and `Assembly::pattern_circular` expand deterministically into placed `Occurrence`s counted in BOM without duplicating solid bodies, and `eval_rust_dsl` / `lift_document` preserve the L1/L2 statements cleanly

#### Scenario: Refuse degenerate mirror planes or invalid pattern parameters

- **WHEN** `Part::mirror` receives a zero-length plane normal or `Assembly::pattern_linear` / `Assembly::pattern_circular` receives a zero count or zero direction/axis vector
- **THEN** the operation refuses cleanly with a structured diagnostic without emitting invalid occurrences or unclosed geometry

### Requirement: Multi-SKU [configurations.<name>] manifest overrides, evaluation, and all-or-nothing export

`Cadio.toml` (`Manifest`) SHALL support `[configurations.<name>]` sections declaring per-SKU parameter overrides, `eval_rust_dsl_with_overrides` SHALL evaluate Rust design source under a SKU override map, `evaluate_configurations` SHALL compute deterministic per-SKU BOM, volume/mass, and rule findings, and `export_configurations` SHALL gate exports across all configured SKUs atomically so zero files are written if any SKU fails any rule or has an unclosed mesh.

#### Scenario: Evaluate per-SKU BOM, mass, and rule findings across [configurations.<name>]

- **WHEN** a `Cadio.toml` defines multiple `[configurations.<name>]` sections with distinct parameter overrides and `evaluate_configurations` runs against the design source
- **THEN** `eval_rust_dsl_with_overrides` evaluates each SKU cleanly and `evaluate_configurations` returns per-SKU BOM quantities, volume/mass measurements, and rule findings sorted deterministically by configuration name

#### Scenario: Block export_configurations atomically when any SKU fails a rule or has an unclosed mesh

- **WHEN** `export_configurations` runs across configured SKUs and at least one SKU fails a rule under the project's `fail_on` policy or produces an unclosed solid mesh during export preparation
- **THEN** `export_configurations` refuses naming the failing SKU and reason and writes zero files to disk across all SKUs (including passing SKUs)

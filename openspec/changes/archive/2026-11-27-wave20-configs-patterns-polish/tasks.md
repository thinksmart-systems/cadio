# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave20-configs-patterns-polish/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cadio-architecture/spec.md`, `specs/design-source/spec.md`, `specs/document-program/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. Exact B-Rep Mirror & Closed Command Schemas (`crates/cadio-model`)

- [x] 2.1 Implement `Plane::mirrored`, `Sweep::mirrored`, `SurfaceDef::mirrored`, `NurbsSurface::mirrored`, `CurveDef::mirrored` (recomputed `start` + negated `span`), and `Body::mirrored` (loop coedge reversal, flipped `Coedge::sense`, `pcurve: None`, outward `Face::sense` preserved) in `crates/cadio-model/src/transform.rs`.
- [x] 2.2 Define closed-schema path-free `#[serde(deny_unknown_fields)]` command parameter structs for `doc.mirror`, `doc.pattern_linear`, `doc.pattern_circular`, `doc.set_configuration`, `doc.remove_configuration`, and `doc.activate_configuration` in `crates/cadio-model/src/commands.rs` without altering existing `NAMES` / `ASSEMBLY` slices.
- [x] 2.3 Add `! config <name> ...` and `! active_config <name>` canonical serialization, parsing, and active override evaluation support in `crates/cadio-model/src/document.rs` preserving byte-identical Schema 2 output when empty.
- [x] 2.4 Add public-interface tests in `crates/cadio-model/tests/` covering `Body::mirrored` involution, half-arc/cylinder/NURBS reflection, loop orientation + `fill_pcurves` compatibility, strict unknown-field rejection, and configuration directive round-trips.

## 3. Design-Source Mirror, Patterns, and Multi-SKU Configurations (`crates/cadio-design`)

- [x] 3.1 Implement `Part::mirror`, `Assembly::pattern_linear`, and `Assembly::pattern_circular` (expanding into BOM-counted `Occurrence`s with zero duplicate solid geometry) and extend L1/L2 `eval_rust_dsl` and `lift_document` support.
- [x] 3.2 Parse `[configurations.<name>]` in `Cadio.toml` (`Manifest`), implement `eval_rust_dsl_with_overrides`, `evaluate_configurations` (per-SKU BOM, volume/mass, rule findings), and all-or-nothing rule-gated `export_configurations` (writing zero files if any SKU fails any rule or has an unclosed mesh).
- [x] 3.3 Add public-interface tests in `crates/cadio-design/tests/` verifying `Part::mirror`, linear/circular assembly patterns + BOM counts, L1/L2 eval & lift round-trips, `evaluate_configurations`, and all-or-nothing `export_configurations` refusal behavior.

## 4. Desktop Commands, Configuration Switcher & Workbench Polish (`crates/cadio-app`)

- [x] 4.1 Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.mirror`, `doc.pattern_linear`, `doc.pattern_circular`, `doc.set_configuration`, `doc.remove_configuration`, `doc.activate_configuration`, `observe.configurations`, and `ui.provenance_toggle` preserving `the_scoped_commands_are_the_reviewed_ones`.
- [x] 4.2 Mount compact `CONFIGURATIONS` pill switcher (`inspector:config:{name}`) above `PARAMETERS`, collapsible `PROVENANCE` (`provenance_collapsed: bool` default `true`, `inspector:provenance_toggle`, compact `report:refusals` chip + active `report:refusal:{i}` visibility), and `SELECTED BODY` vs `LATEST BODY` header clarity preserving `report:selected`.
- [x] 4.3 Add `overflow_x_scroll` + `whitespace_nowrap` on `source:rust` and `source:rust:edit` and trim trailing newline when initializing `rust_edit_buffer` in `ui.rust_edit`.
- [x] 4.4 Add public-interface tests in `crates/cadio-app/tests/` covering `doc.mirror`, `doc.pattern_linear`, `doc.pattern_circular`, configuration persistence/switching/undo, `PROVENANCE` toggle + refusal chips, `SELECTED BODY`/`LATEST BODY` labels, horizontal Rust DSL scrolling, and `ui.rust_edit` cursor placement.

## 5. Verification

- [x] 5.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and workspace tests.

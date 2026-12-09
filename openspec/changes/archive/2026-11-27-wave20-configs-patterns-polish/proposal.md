# Change: Wave 20 Multi-SKU Configurations, B-Rep Mirror & Assembly Patterns, and Right-Dock Polish

## Why

Waves 15–19 delivered parametric expressions (`! param`, `! bind`), pure-Rust L1/L2/L3 `cadio-design` DSL live evaluation, assembly mates with 3D pick-to-mate, and a multi-line syntax-highlighted Rust DSL editor. Three workflow gaps prevent engineers from scaling single designs into multi-SKU product families and working cleanly inside narrow right-dock widths:

1. **Missing exact B-Rep mirror and assembly patterns**: `cadio-model` supports translation and rotation (`Body::translated`, `Body::rotated_about`), and `cadio-design` supports single `Occurrence` placement, but engineers cannot reflect an exact B-Rep solid across an arbitrary plane (`Body::mirrored`, `Part::mirror`, `doc.mirror`) or expand linear and circular assembly patterns (`Assembly::pattern_linear`, `Assembly::pattern_circular`, `doc.pattern_linear`, `doc.pattern_circular`) into counted BOM occurrences without duplicating solid geometry.
2. **No multi-SKU configuration matrix or rule-gated family export**: Design sources and `.cadio` sessions support one active parameter set at a time rather than named `[configurations.<name>]` SKU overrides in `Cadio.toml`, batch evaluation (`evaluate_configurations`), all-or-nothing rule-gated family export (`export_configurations`), and session configuration switching (`! config`, `! active_config`, `doc.*_configuration`, `inspector:config:{name}`).
3. **Right-dock & Rust DSL editor ergonomics**: Long Rust DSL lines clip without horizontal scrolling in `source:rust` and `source:rust:edit`, `ui.rust_edit` leaves a trailing blank line placing the cursor below the last code line, an always-expanded `PROVENANCE` card crowds `PARAMETERS` and body telemetry, and `report:selected` labels the fallback latest body as `SELECTED BODY`.

## What Changes

- **Exact B-Rep Mirror & Assembly Patterns (`cadio-model`, `cadio-design`, `cadio-app`)**:
  - Add exact B-Rep reflection `Body::mirrored(Plane)` (alongside `Plane::mirrored`, `Sweep::mirrored`, `SurfaceDef::mirrored`, `NurbsSurface::mirrored`, and `CurveDef::mirrored`) preserving `BodyKind`, entity IDs, and closed shell outward orientation (`Loop` coedge reversal, flipped `Coedge::sense`, negated arc `span` with recomputed `start`, and `pcurve: None` refilled deterministically by `cadio_kernel::pcurve::fill_pcurves`).
  - Add `Part::mirror`, `Assembly::pattern_linear`, and `Assembly::pattern_circular` with L1/L2 `eval_rust_dsl` and `lift_document` support, expanding patterns deterministically into placed `Occurrence`s counted in BOM with zero duplicate solid geometry.
  - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.mirror`, `doc.pattern_linear`, and `doc.pattern_circular`, each 1-step undoable.
- **Multi-SKU Configurations (`cadio-model`, `cadio-design`, `cadio-app`)**:
  - Support `[configurations.<name>]` in `Cadio.toml`, `eval_rust_dsl_with_overrides`, `evaluate_configurations` (per-SKU BOM, volume/mass, and rule findings), and all-or-nothing rule-gated `export_configurations` (writing zero files on disk if any SKU fails any rule or has an unclosed mesh).
  - Persist desktop session configurations canonically in `.cadio` program directives (`! config <name> ...` and `! active_config <name>`), expose closed-schema path-free `.off_tile()` commands (`doc.set_configuration`, `doc.remove_configuration`, `doc.activate_configuration`, `observe.configurations`), and mount a compact `CONFIGURATIONS` pill switcher (`inspector:config:{name}`) above `PARAMETERS` in the right dock.
- **Right-Dock & Rust DSL Editor Workbench Polish (`cadio-app`)**:
  - Enable horizontal scrolling with non-wrapping code lines (`overflow_x_scroll` / `whitespace_nowrap`) on `source:rust` and `source:rust:edit` so long Rust lines are never clipped.
  - Trim trailing newline when initializing `rust_edit_buffer` in `ui.rust_edit` so the cursor starts at the end of the last code line rather than on a stray blank line.
  - Make `PROVENANCE` collapsible (`provenance_collapsed: bool` defaulting to `true`, toggled via path-free `.off_tile()` `ui.provenance_toggle` and `inspector:provenance_toggle`) while preserving a compact `report:refusals` chip and active `report:refusal:{i}` visibility whenever refusals exist.
  - Distinguish `SELECTED BODY` from `LATEST BODY` in `report:selected` while preserving the `report:selected` test/observe handle.

## Impact

- Affected specs: `cadio-architecture`, `design-source`, `document-program`, `cad-desktop-shell`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app`.
- Preserves `docs/architecture.md` dependency direction, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `the_scoped_commands_are_the_reviewed_ones`, byte-identical Schema 2 serialization when configurations are empty, and fixed chrome heights (`112 px` top token sum, `66 px` bottom).

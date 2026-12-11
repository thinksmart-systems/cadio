# Design: Wave 20 Multi-SKU Configurations, B-Rep Mirror & Assembly Patterns, and Right-Dock Polish

## 1. Exact B-Rep Reflection & Assembly Patterns (`cadio-model`, `cadio-design`, `cadio-app`)

1. **Exact B-Rep Reflection (`crates/cadio-model/src/transform.rs`)**:
   - Reflect points (`p - n * (2.0 * (p - origin).dot(n))`) and directions (`d - n * (2.0 * d.dot(n))`) across the normalized mirror `Plane` `(origin, normal)`.
   - Implement `Plane::mirrored`, `Sweep::mirrored`, `SurfaceDef::mirrored`, `NurbsSurface::mirrored`, `CurveDef::mirrored`, and `Body::mirrored`:
     - On `CurveDef::Circle`, `CurveDef::Ellipse`, and `CurveDef::CylinderSeam`, reflect centre, normal, and axes, recompute `start` from the reflected `point_at(0.0)`, and negate `span` (`-span`) because reflection reverses angular orientation about the reflected normal.
     - On every `Loop` of every `Face` in every `Shell`, reverse `coedges` order, flip each `Coedge::sense` (`Forward <-> Reversed`), and reset `pcurve: None` while keeping `Face::sense` intact so closed shells retain outward orientation.
     - Preserve `BodyKind`, entity IDs, `SurfaceRef`/`CurveRef`, and tolerances; downstream kernel callers invoke `cadio_kernel::pcurve::fill_pcurves` to refill 2D parameter curves deterministically prior to mass/mesh evaluation.
2. **Assembly Patterns & Design-Source Integration (`crates/cadio-design`)**:
   - `Part::mirror` reflects a part's body across a declared `Plane` and refills pcurves via `cadio_kernel::pcurve::fill_pcurves` so mass properties and closed-mesh export stay exact.
   - `Assembly::pattern_linear` and `Assembly::pattern_circular` expand deterministically into placed `Occurrence`s referencing the single part definition, counted in BOM without duplicating solid geometry.
   - Extend L1/L2 `eval_rust_dsl` and `lift_document` to round-trip `Part::mirror`, `Assembly::pattern_linear`, and `Assembly::pattern_circular` cleanly.
3. **Closed-Schema Desktop Commands (`crates/cadio-model/src/commands.rs`, `crates/cadio-app`)**:
   - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.mirror`, `doc.pattern_linear`, and `doc.pattern_circular` (with matching parameter schemas in `cadio-model::commands` while keeping `commands::NAMES` / `commands::ASSEMBLY` slices untouched).
   - Each command validates inputs upfront, commits atomically in 1 undoable step, and refuses unknown targets, degenerate mirror planes/pattern axes, or non-positive counts without mutating the document.

## 2. Multi-SKU Configurations (`cadio-model`, `cadio-design`, `cadio-app`)

1. **`Cadio.toml` `[configurations.<name>]` & Rule-Gated Batch Export (`crates/cadio-design`)**:
   - Parse `[configurations.<name>]` sections in `Manifest::parse`, storing per-SKU named scalar parameter overrides with strict validation rejecting duplicate keys, invalid names, or non-finite values.
   - Provide `eval_rust_dsl_with_overrides` to evaluate a Rust design source under a given SKU override map cleanly without mutating the source text.
   - Provide `evaluate_configurations` returning deterministic per-SKU reports (BOM rows, volume/mass, and rule findings) across all declared SKUs.
   - Provide all-or-nothing `export_configurations`: evaluate and rule-check every SKU under `Manifest::fail_on`, prepare and verify closed meshes for all outputs before touching disk, and abort with zero files written if any SKU fails any rule or produces an unclosed mesh.
2. **Canonical `.cadio` Configuration Directives & Desktop Commands (`crates/cadio-model`, `crates/cadio-app`)**:
   - Persist configurations in `.cadio` text via sorted `! config <name> ...` and `! active_config <name>` directives under `# cadio-document 2`; emit nothing when configurations are empty so existing Schema 2 documents keep byte-identical `to_text()` and `digest()`.
   - Register closed-schema path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.set_configuration`, `doc.remove_configuration`, `doc.activate_configuration`, and `observe.configurations`.
   - Mount a compact `CONFIGURATIONS` pill switcher (`inspector:config:{name}`) directly above `PARAMETERS` in `panel:properties`; activating a SKU updates active parameter overrides and recomputes evaluated 3D geometry/BOM/metrics cleanly.

## 3. Right-Dock & Rust DSL Editor Workbench Polish (`crates/cadio-app`)

1. **Horizontal Scrolling & Clean Buffer Initialization (`crates/cadio-app/src/shell/{mod,panes}.rs`)**:
   - Configure `source:rust` and `source:rust:edit` line containers with `overflow_x_scroll` and non-wrapping code lines (`whitespace_nowrap`) inside `flex_1().min_w_0()` so long Rust lines never clip or wrap unpredictably in narrow docks.
   - Strip a single trailing newline (`\r\n` / `\n`) when initializing `rust_edit_buffer` in `ui.rust_edit`, placing `rust_cursor` at the end of the last code line instead of on a trailing blank line.
2. **Collapsible `PROVENANCE` & `SELECTED BODY` / `LATEST BODY` Clarity (`crates/cadio-app/src/shell/properties.rs`)**:
   - Add `provenance_collapsed: bool` (defaulting to `true`) and path-free `.off_tile()` `ui.provenance_toggle` wired to `inspector:provenance_toggle` in `PROVENANCE`.
   - While collapsed, render a compact `report:refusals` summary chip when refusals exist and keep active `report:refusal:{i}` items accessible so refusal diagnostics never vanish.
   - Label `report:selected` as `SELECTED BODY` when a feature is explicitly selected and `LATEST BODY` when falling back to the last feature, preserving the `report:selected` handle name.

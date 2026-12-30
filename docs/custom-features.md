# Cadio Custom Feature Packages

Cadio's **Custom Feature Package Host** lets mechanical engineers and AI agents define reusable, parametric CAD features and drop them straight into Focus Create, Focus Inspector, MCP/agent plans, and `# cadio-document 2` files.

Two execution backends share one typed parameter schema, one pure-modeling record allowlist, and one deterministic replay contract:

- **Open-Source `.rs` DSL Packages (primary backend)** — readable, diffable, zero-compile Rust DSL files evaluated directly by `cadio-design` (`eval_rust_dsl`). They work identically on desktop and WebAssembly, expose inspectable source text via `doc.list_custom_features`, and require no external toolchain.
- **Zero-Import `.wasm` Compute Modules (optional secondary backend)** — sandboxed WebAssembly modules (`cadio_cf_v1` ABI) executed inside pure-Rust `wasmi` with enforced fuel, linear-memory, timeout, and output-size ceilings for compute-heavy custom algorithms (such as involute gear tooth solvers or thermal fin optimizers).

---

## Built-In Open-Source `.rs` Seed Library

Every Cadio session ships with **7 official open-source `.rs` mechanical packages** under `crates/cadio-app/assets/plugins/` (plus the reference `.wasm` compute module `cadio.wasm/finned_heatsink`):

| Type ID | Display Name | Category | Source File | Highlights & Branch Toggles |
| --- | --- | --- | --- | --- |
| `cadio.dsl/mounting_gusset` | Mounting Gusset | `structural` | `mounting_gusset.rs` | Right-angle L-bracket with angled triangular rib (`rib_angle`), M4 base bolt array (`bolt_count`), optional wall bolt hole (`lightening_hole`). |
| `cadio.dsl/snap_fit_hook` | Snap-Fit Hook | `fasteners` | `snap_fit_hook.rs` | Cantilever retention latch with lead-in chamfer (`lead_in_angle`), optional semicircular root stress-relief groove (`base_relief`), optional rear stiffening gusset (`stiffening_gusset`). |
| `cadio.dsl/vent_grille` | Vent Grille | `enclosures` | `vent_grille.rs` | Enclosure ventilation plate with rounded stadium airflow slots (`slot_count`, `slot_length`, `slot_width`, `slot_pitch`) and optional M3 corner holes (`corner_holes`). |
| `cadio.dsl/bearing_boss` | Bearing Boss | `mechanical` | `bearing_boss.rs` | Flanged bearing housing (608 / 6001 / 6202+ seats) with retention shoulder step (`shoulder_depth`), optional flange bolt circle (`bolt_circle`, `bolt_count`). |
| `cadio.dsl/rib_web` | Rib Web | `structural` | `rib_web.rs` | Stiffened structural plate with longitudinal (`x_rib_count`) and cross (`y_rib_count`) stiffening ribs and optional central lightening bore (`center_bore`). |
| `cadio.dsl/cable_clip` | Cable Clip | `fasteners` | `cable_clip.rs` | Screw-mounted wire/harness routing saddle clip with snap-in gap toggle (`open_saddle`, `retention_gap`) and single P-clip vs. dual-tab U-saddle toggle (`dual_flange`). |
| `cadio.dsl/mounting_lug` | Mounting Lug | `brackets` | `mounting_lug.rs` | Heavy-duty rounded mounting ear lug with through-bore, optional integral base foot (`base_flange`), and optional SHCS counterbore recess (`counterbore`, `counterbore_depth`). |
| `cadio.wasm/finned_heatsink` | Finned Heatsink | `thermal` | `finned_heatsink.wasm` | Reference zero-import `.wasm` compute module with tapered extruded cooling fins and optional base mounting holes. |

---

## Authoring a `.rs` Custom Feature Package

A `.rs` package is a standalone Rust DSL file with a `//! @cadio-feature` metadata header followed by parameter constants and a `pub fn <name>() -> Part` builder.

```rust
//! @cadio-feature
//! type_id: acme.dsl/stepped_spacer
//! version: 1.0.0
//! display_name: Stepped Spacer
//! category: mechanical
//! summary: Flanged cylindrical spacer with through-bore and optional cross-pin hole.
//!
//! @param outer_diameter | Outer Diameter | length | min=10 | max=80 | default=24 | unit=mm | Main spacer outer diameter
//! @param bore_diameter | Bore Diameter | length | min=3 | max=50 | default=8.4 | unit=mm | Concentric through-bore diameter
//! @param height | Spacer Height | length | min=4 | max=60 | default=14 | unit=mm | Overall axial spacer height
//! @param cross_hole | Cross Pin Hole | bool | default=false | Drill a transverse M3 alignment pin hole
//!
//! @require outer_diameter - bore_diameter >= 4.0 | Outer diameter must exceed bore diameter by at least 4 mm
//! @require if cross_hole: height >= 8.0 | Spacer height must be at least 8 mm when cross pin hole is enabled

#[param(range = 10.0..=80.0)]
const outer_diameter: f64 = 24.0;
#[param(range = 3.0..=50.0)]
const bore_diameter: f64 = 8.4;
#[param(range = 4.0..=60.0)]
const height: f64 = 14.0;
const cross_hole: bool = false;

pub fn stepped_spacer() -> Part {
    let bore_cut_id = if cross_hole { "after_bore" } else { "spacer" };
    let mut part = Part::new("stepped_spacer")
        .cylinder("body", outer_diameter * 0.5, height)
        .cylinder("bore", bore_diameter * 0.5, height + 4.0)
        .cut(bore_cut_id, "body", "bore");

    if cross_hole {
        part = part
            .cylinder("pin_hole", 1.6, outer_diameter + 4.0)
            .place_feature("pin_place", "pin_hole", Placement::at(mm(0.0), mm(0.0), mm(0.0)).tilted(90.0))
            .cut("spacer", bore_cut_id, "pin_hole");
    }

    part
}
```

### Header Directives

- **Required metadata**: `type_id` (namespaced `<ns>/<name>`, cannot use reserved `cadio.std/`), `display_name`. Optional: `version` (defaults to `1.0.0`), `category` (defaults to `custom`), `summary`.
- **`@param` descriptors**:
  ```text
  //! @param <id> | <Label> | <length|angle|count|bool> | [min=...] | [max=...] | default=<val> | [unit=...] | [description]
  ```
  Each numeric `@param` must match a `#[param(range = ...)] const <id>: f64 = ...;` (or `i64` for `count`), and each `bool` `@param` must match a `const <id>: bool = ...;` in the file.
- **`@require` geometric invariants**:
  ```text
  //! @require [if [!]<bool_param>:] <lhs_expr> <>=|<=|>|<|==|!=> <rhs_expr> | <Human-readable refusal reason>
  ```
  Expressions are evaluated with `cadio-model`'s deterministic scalar evaluator (`+`, `-`, `*`, `/`, `pi`, `min`, `max`, `abs`, `sqrt`, `sin`, `cos`, `tan`, `to_rad`, `to_deg`, `pow`). All referenced identifiers are validated at registration time, and violations refuse cleanly with zero document mutation.

### Engineering Invariants for Reliable Packages

1. **Canonical stable final output ID**: Name the final solid identically across every `bool` and `count` branch (e.g. `"spacer"` above -> `<instance_id>__spacer`). Downstream cuts, mates, and dependent custom features stay attached when users toggle options.
2. **Non-coplanar boolean overlaps**: Embed unioned bosses, ribs, or pads into parent solids by a clean positive overlap (e.g. `0.5 * wall_thickness`) and extend cutting cylinders/slots past both entry and exit faces (`thickness + 4.0`).
3. **Pure-modeling command allowlist & op cap**: Packages may emit up to `64` pure modeling records (`doc.create_body`, `doc.create_cylinder`, `doc.create_profile`, `doc.create_slot`, `doc.revolve`, `doc.place`, `doc.boolean`, `doc.cut`, `doc.fillet`, `doc.chamfer`, etc.) and cannot declare external document links or perform file/network I/O.
4. **Dry-run validation on registration**: `doc.register_custom_feature` validates metadata, `@require` syntax, default-parameter evaluation, and command allowlists upfront so broken packages never enter the catalog.

---

## Using & Hot-Registering Custom Features

### Desktop Focus UI

1. Click the mid-left **`+` Create** button to open Focus Create. All registered `.rs` DSL (`DSL`) and `.wasm` (`WASM`) packages appear in the **Custom features** section inside a compact scrollable popover.
2. Click any package to insert it with defaults, auto-select its solid, and open **Focus Inspector** with live typed controls (length/angle inputs with units, count steppers, bool toggles, and inline bounds validation).
3. Re-select any custom feature solid and click **Edit Feature** on the Adaptive Context Rail to reopen its live parameter editor. Every edit is one atomic `doc.undo` / `doc.redo` step.

### Agent, MCP, and CLI Commands

```bash
# 1. Inspect available features, schemas, units, and full readable `.rs` sources
cadio agent call doc.list_custom_features '{}'

# 2. Hot-register an inline `.rs` package (zero compile step)
cadio agent call doc.register_custom_feature '{"source": "..."}'

#    Or load a `.rs` / `.wasm` file from disk (requires absolute path inside --allow)
cadio agent call doc.register_custom_feature '{"path": "/abs/allowed/dir/my_bracket.rs"}'

# 3. Apply a built-in seed package
cadio agent call doc.apply_custom_feature '{
  "type_id": "cadio.dsl/bearing_boss",
  "id": "boss_608",
  "params": { "bore_diameter": 22.0, "boss_od": 34.0, "bolt_count": 4 }
}'

# 4. Edit parameters in place (preserves downstream references & single-step undo)
cadio agent call doc.edit_custom_feature '{
  "id": "boss_608",
  "params": { "bore_diameter": 28.0, "boss_od": 42.0, "flange_diameter": 64.0, "bolt_circle": false }
}'

# 5. Export watertight analytical B-Rep directly to STEP AP242
cadio agent call doc.export_step '{"id": "boss_608__bearing_boss", "path": "/abs/allowed/dir/boss_608.step"}'
```

---

## Portable Persistence (`# cadio-document 2`)

Applying a custom feature lowers its geometry into ordinary scoped modeling records (`<instance_id>__<local_id>`) grouped under a `! custom_feature <id> ...` header in `# cadio-document 2`. Saved documents reopen and reproduce exact B-Rep geometry deterministically even on a machine where the originating custom feature package is not installed.

---

## Optional Zero-Import `.wasm` Compute Modules

For algorithms that benefit from compiled numeric compute, pass `wasm_base64` or a `.wasm` `path` to `doc.register_custom_feature`. Modules must declare **zero host imports** and export the `cadio_cf_v1` ABI (`memory`, `cadio_cf_abi_version`, `cadio_cf_alloc`, `cadio_cf_schema`, `cadio_cf_build`, `cadio_cf_output_ptr`). The host enforces bounded defaults (overridable within hard ceilings):

- `max_fuel`: `10_000_000` steps (range `1_000..=50_000_000`)
- `max_memory_bytes`: `4 MiB` (range `64 KiB..=16 MiB`)
- `timeout_ms`: `250 ms` (range `1..=2_000 ms`)
- `max_output_bytes`: `256 KiB` (hard ceiling `1 MiB`)

# Cadio Custom Feature Packages

Cadio's **Custom Feature Package Host** lets mechanical engineers and AI agents define reusable, parametric CAD features and drop them straight into Focus Create, Focus Inspector, MCP/agent plans, `# cadio-document 2` files, and `https://usecad.io/app/` parametric share links.

Two execution backends share one typed parameter schema, one pure-modeling record allowlist, and one deterministic replay contract:

- **Open-Source `.rs` DSL Packages (primary backend)** — readable, diffable, zero-compile Rust DSL files evaluated directly by `cadio-design` (`eval_rust_dsl`). They work identically on desktop and WebAssembly, expose inspectable source text via `doc.list_custom_features`, and require no external toolchain.
- **Zero-Import `.wasm` Compute Modules (optional secondary backend)** — sandboxed WebAssembly modules (`cadio_cf_v1` ABI) executed inside pure-Rust `wasmi` with enforced fuel, linear-memory, timeout, and output-size ceilings for compute-heavy custom algorithms (such as involute gear tooth solvers or thermal fin optimizers).

---

## Built-In Open-Source `.rs` Electromechanical Library (21 Packages)

Every Cadio session ships with **21 official open-source `.rs` electromechanical packages** under `crates/cadio-app/assets/plugins/` (plus the reference `.wasm` compute module `cadio.wasm/finned_heatsink`):

| Type ID | Display Name | Category | Source File | Highlights & Branch Toggles |
| --- | --- | --- | --- | --- |
| `cadio.dsl/mounting_gusset` | Mounting Gusset | `structural` | `mounting_gusset.rs` | Right-angle L-bracket with angled triangular rib (`rib_angle`), M4 base bolt array (`bolt_count`), optional wall bolt hole (`lightening_hole`). |
| `cadio.dsl/snap_fit_hook` | Snap-Fit Hook | `fasteners` | `snap_fit_hook.rs` | Cantilever retention latch with lead-in chamfer (`lead_in_angle`), optional semicircular root stress-relief groove (`base_relief`), optional rear stiffening gusset (`stiffening_gusset`). |
| `cadio.dsl/vent_grille` | Vent Grille | `enclosures` | `vent_grille.rs` | Enclosure ventilation plate with rounded stadium airflow slots (`slot_count`, `slot_length`, `slot_width`, `slot_pitch`) and optional M3 corner holes (`corner_holes`). |
| `cadio.dsl/bearing_boss` | Bearing Boss | `mechanical` | `bearing_boss.rs` | Flanged bearing housing (608 / 6001 / 6202+ seats) with retention shoulder step (`shoulder_depth`), optional flange bolt circle (`bolt_circle`, `bolt_count`). |
| `cadio.dsl/rib_web` | Rib Web | `structural` | `rib_web.rs` | Stiffened structural plate with longitudinal (`x_rib_count`) and cross (`y_rib_count`) stiffening ribs and optional central lightening bore (`center_bore`). |
| `cadio.dsl/cable_clip` | Cable Clip | `fasteners` | `cable_clip.rs` | Screw-mounted wire/harness routing saddle clip with snap-in gap toggle (`open_saddle`, `retention_gap`) and single P-clip vs. dual-tab U-saddle toggle (`dual_flange`). |
| `cadio.dsl/mounting_lug` | Mounting Lug | `brackets` | `mounting_lug.rs` | Heavy-duty rounded mounting ear lug with through-bore, optional integral base foot (`base_flange`), and optional SHCS counterbore recess (`counterbore`, `counterbore_depth`). |
| `cadio.dsl/coil_spring` | Helical Coil Spring | `springs` | `coil_spring.rs` | Analytic helical compression spring with coil-bind refusal (`travel`), winding handedness (`right_handed`), and open vs. closed-and-ground ends (`closed_and_ground`). |
| `cadio.dsl/flange_collar` | Flange Collar | `mechanical` | `flange_collar.rs` | Bolted shaft mounting hub collar with concentric shaft bore, M4 flange bolt circle (`bolt_count`), optional DIN axial keyway (`keyway`), and radial M3 set-screw bore (`set_screw`). |
| `cadio.dsl/counterbore_boss` | Counterbore Boss | `fasteners` | `counterbore_boss.rs` | SHCS mounting boss with hexagonal vs. circular anti-rotation flange (`hex_base`), radial stiffening gusset ribs (`gusset_count`), through-bore, and counterbore pocket. |
| `cadio.dsl/tslot_rail_bracket` | T-Slot Rail Bracket | `brackets` | `tslot_rail_bracket.rs` | 2020/3030/4040 aluminum extrusion 90° corner bracket with twin flush side gusset walls (`dual_gussets`), T-slot alignment keying tabs (`alignment_tabs`), and elongated M5/M6 leg slots. |
| `cadio.dsl/heatsink_fin_array` | Heatsink Fin Array | `thermal` | `heatsink_fin_array.rs` | Single-profile extruded cooling fin array (`fin_count` 3..=14) with optional transverse cross-flow channel (`cross_channel`) and M3 corner flange holes (`mounting_holes`). |
| `cadio.dsl/nema_motor_mount` | NEMA Motor Mount | `electromechanical` | `nema_motor_mount.rs` | NEMA 14/17/23/34 stepper motor L-bracket with pilot bore, 4-bolt NEMA square pattern, optional side stiffening ribs (`side_ribs`), and slotted vs. fixed base mount (`slotted_base`). |
| `cadio.dsl/din_rail_clip` | DIN Rail Clip | `enclosures` | `din_rail_clip.rs` | Standard EN 60715 35 mm top-hat DIN rail snap-on mounting clip with fixed upper jaw, lower snap catch, optional thumb release lever (`release_tab`), and twin backplane holes (`mounting_holes`). |
| `cadio.dsl/wire_grommet_channel` | Wire Grommet Channel | `enclosures` | `wire_grommet_channel.rs` | Panel-mount bulkhead feedthrough grommet with front/rear panel-clamping flanges, rounded stadium cable channel, and optional lateral M3 mounting ears (`mounting_ears`). |
| `cadio.dsl/knurled_knob` | Knurled Knob | `electromechanical` | `knurled_knob.rs` | Scalloped rotary encoder / potentiometer control knob with circumferential finger-grip flutes (`flute_count`), stepped dial skirt (`skirt_flange`), blind shaft bore, top pointer notch (`pointer_notch`), and radial M3 set screw (`set_screw`). |
| `cadio.dsl/dovetail_slide` | Dovetail Slide | `mechanical` | `dovetail_slide.rs` | Linear optical/stage dovetail rail or mating female carriage saddle (`female_carriage`) with configurable flank angle (`dovetail_angle`), M4 mounting hole array (`mounting_holes`, `hole_count`), and transverse gib lock bore (`lock_bore`). |
| `cadio.dsl/living_hinge_tab` | Living Hinge Tab | `enclosures` | `living_hinge_tab.rs` | Compliant polymer living-hinge strap with thinned flexure bridge (`web_thickness`, `hinge_gap`), optional twin stress-relief cutouts (`relief_slots`), and four M3 leaf mounting holes (`mounting_holes`). |
| `cadio.dsl/pcb_standoff_grid` | PCB Standoff Grid | `electromechanical` | `pcb_standoff_grid.rs` | Parametric electronics PCB carrier tray with 4 corner cylindrical standoffs (58×49 mm SBC default), screw pilot bores, optional SMD/airflow window (`center_cutout`), and lateral M4 chassis ears (`mounting_ears`). |
| `cadio.dsl/sensor_hood` | Sensor Hood | `enclosures` | `sensor_hood.rs` | Protective optical / camera / LiDAR shroud with flanged base, optional raked glare-shield visor (`angled_visor`), central circular lens aperture, and M3 corner holes (`mounting_holes`). |
| `cadio.dsl/shaft_coupler` | Shaft Coupler | `mechanical` | `shaft_coupler.rs` | Stepped coaxial rigid split-clamp shaft coupler (`bore_a`, `bore_b`) with axial clamping kerf (`split_clamp`) and twin transverse pinch-clamp bolt bores (`clamp_bolts`, `bolt_diameter`). |
| `cadio.wasm/finned_heatsink` | Finned Heatsink | `thermal` | `finned_heatsink.wasm` | Reference zero-import `.wasm` compute module with tapered extruded cooling fins and optional base mounting holes (lazily compiled on first use). |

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

### Header Directives & Safety Policy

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
  Expressions are evaluated with `cadio-model`'s deterministic scalar evaluator (`+`, `-`, `*`, `/`, `pi`, `min`, `max`, `abs`, `sqrt`, `sin`, `cos`, `tan`, `to_rad`, `to_deg`, `pow`). All referenced identifiers and function arities are validated at registration time, and violations refuse cleanly with zero document mutation.
- **Static `.rs` safety audit**: Before evaluation, `validate_dsl_source_safety` strips comments/literals and refuses `unsafe`, `extern`, filesystem/environment macros (`include!`, `include_str!`, `include_bytes!`, `env!`, `option_env!`), host modules (`std::fs`, `std::net`, `std::process`, `std::env`, `std::io`, `std::os`, `std::ffi`, `std::ptr`, `std::mem`, `std::thread`, `std::time`, `std::path`), and any `use` import outside `cadio_design::*` or `std::f64::consts::*`.

### Engineering Invariants for Reliable Packages

1. **Canonical stable final output ID**: Name the final solid identically across every `bool` and `count` branch (e.g. `"spacer"` above -> `<instance_id>__spacer`). Downstream cuts, mates, and dependent custom features stay attached when users toggle options.
2. **Non-coplanar boolean overlaps**: Embed unioned bosses, ribs, or pads into parent solids by a clean positive overlap (e.g. `0.5 * wall_thickness`) and extend cutting cylinders/slots past both entry and exit faces (`thickness + 4.0`).
3. **Pure-modeling command allowlist & op cap**: Packages may emit up to `64` pure modeling records (`doc.create_body`, `doc.create_cylinder`, `doc.create_profile`, `doc.create_slot`, `doc.revolve`, `doc.place`, `doc.boolean`, `doc.cut`, `doc.fillet`, `doc.chamfer`, etc.) and cannot declare external document links or perform file/network I/O.
4. **Dry-run validation on registration**: `doc.register_custom_feature` validates metadata, static safety, `@require` syntax, default-parameter evaluation, and command allowlists upfront so broken packages never enter the catalog.

---

## SHA-256-Pinned External Package Loading (`cadio-app` Host Boundary)

External `.rs` custom feature packages can be loaded from local files/directories, pinned Git repositories, or HTTPS URLs exclusively at the `cadio-app` host boundary (core crates remain 100% free of filesystem/Git/network dependencies):

- **Local file or directory (`path`, optional `entry`, optional/pinned `sha256`)**: Subject to `allow_paths`. When `path` is a directory, Cadio resolves either the explicit relative `entry` (refusing `..` traversal and symlinks escaping the directory) or the single `.rs` file inside the folder.
- **Pinned Git repository (`git`, `git_ref`, `git_path`, mandatory `sha256`)**: Accepts `https://` or `git://` URLs with an explicit commit SHA or tag (`git_ref`) and relative `.rs` file path (`git_path`). Extracts bytes via `git show FETCH_HEAD:<git_path>` with `protocol.ext.allow=never` and zero working-tree checkout, then verifies the exact 64-hex SHA-256 digest before parsing.
- **Pinned HTTPS URL (`url`, mandatory `sha256`)**: Enforces TLS 1.2+ (`https://` only; plaintext `http://` is refused by default), a `512 KiB` streaming byte ceiling, timeouts, and exact SHA-256 verification before parsing.

```bash
# 1. Inspect available features, schemas, units, and full readable `.rs` sources
cadio agent call doc.list_custom_features '{}'

# 2. Hot-register an inline `.rs` package (optional sha256 pin)
cadio agent call doc.register_custom_feature '{"source": "..."}'

#    Or load a SHA-256-pinned `.rs` package from a local file or directory (inside --allow)
cadio agent call doc.register_custom_feature '{
  "path": "/abs/allowed/pkg_dir",
  "entry": "my_bracket.rs",
  "sha256": "<64-hex-sha256>"
}'

#    Or load a SHA-256-pinned `.rs` package from a Git commit/tag
cadio agent call doc.register_custom_feature '{
  "git": "https://github.com/org/cadio-packages.git",
  "git_ref": "v1.2.0",
  "git_path": "packages/flange_collar.rs",
  "sha256": "<64-hex-sha256>"
}'

#    Or load a SHA-256-pinned `.rs` package from an HTTPS URL
cadio agent call doc.register_custom_feature '{
  "url": "https://example.org/packages/flange_collar.rs",
  "sha256": "<64-hex-sha256>"
}'

# 3. Apply a built-in seed package
cadio agent call doc.apply_custom_feature '{
  "type_id": "cadio.dsl/flange_collar",
  "id": "collar_1",
  "params": { "shaft_diameter": 14.0, "bolt_count": 6, "keyway": true }
}'

# 4. Edit parameters in place (preserves downstream references & single-step undo)
cadio agent call doc.edit_custom_feature '{
  "id": "collar_1",
  "params": { "keyway": false, "set_screw": false }
}'

# 5. Export watertight analytical B-Rep directly to STEP AP242
cadio agent call doc.export_step '{"id": "collar_1__flange_collar", "path": "/abs/allowed/dir/collar_1.step"}'
```

---

## Using Custom Features & Parametric URL Sharing (`https://usecad.io/app/`)

### Unified Focus UI

1. Click the mid-left **`+` Create** button to open Focus Create. All 21 official `.rs` DSL (`DSL`) packages and `.wasm` (`WASM`) compute modules appear inside the compact scrollable popover.
2. Click any package to insert it with defaults, auto-select its solid, and open **Focus Inspector** with live typed controls (length/angle inputs with units, count steppers, bool toggles, and inline bounds validation).
3. Click **Share** in the top bar and choose **Copy Share Link** (`URL`) to copy a self-contained `https://usecad.io/app/#share=...` link carrying the current model and parameter state.

### Browser URL-Open Modes (`https://usecad.io/app/`)

- **Built-in example or official `.rs` package (`?example=<slug>[&p.<name>=<value>...]`)**:
  - Boots directly into any gallery example (`motor_plate`, `nema17_mount`, `l_bracket`, `bolted_flange`, `hinge_assembly`, `heatsink_housing`, `stepped_shaft`, `two_plates`) or any of the 21 official `.rs` packages (`flange_collar`, `bearing_boss`, `din_rail_clip`, `shaft_coupler`, etc.) with optional `p.<param>=<value>` overrides (for example `https://usecad.io/app/?example=motor_plate&p.bore=22.4` or `https://usecad.io/app/?example=bearing_boss&p.bore_diameter=28&p.bolt_circle=false`).
- **Self-contained parametric payload (`#share=v1.<codec>.<base64url>`)**:
  - Fragment-only (never sent to servers), deterministic, URL-safe, supporting uncompressed (`r`) and RFC 1951 raw DEFLATE (`z`) canonical JSON payloads carrying an example slug, `.rs` Rust DSL source, or `# cadio-document 2` text plus sorted parameter overrides.
  - Enforces strict `32 KiB` encoded URL cap, `128 KiB` streaming decompression cap (zip-bomb protection), canonical base64url validation, `MAX_SHARE_PARAMS = 128`, `.rs` static safety audit, and honest dismissible error banners on malformed or oversized links.
  - Boots straight into the 3D WebGPU viewport with live Focus parameter sliders and in-browser STEP / 3MF / STL / GLB / DXF / SVG / PDF export.

---

## Portable Persistence (`# cadio-document 2`)

Applying a custom feature lowers its geometry into ordinary scoped modeling records (`<instance_id>__<local_id>`) grouped under a `! custom_feature <id> ...` header in `# cadio-document 2`. Saved documents reopen and reproduce exact B-Rep geometry deterministically even on a machine where the originating custom feature package is not installed.

---

## Optional Zero-Import `.wasm` Compute Modules

For algorithms that benefit from compiled numeric compute, pass `wasm_base64` or a `.wasm` `path` (with optional `sha256`) to `doc.register_custom_feature`. Modules must declare **zero host imports** and export the `cadio_cf_v1` ABI (`memory`, `cadio_cf_abi_version`, `cadio_cf_alloc`, `cadio_cf_schema`, `cadio_cf_build`, `cadio_cf_output_ptr`). The host enforces bounded defaults (overridable within hard ceilings):

- `max_fuel`: `10_000_000` steps (range `1_000..=50_000_000`)
- `max_memory_bytes`: `4 MiB` (range `64 KiB..=16 MiB`)
- `timeout_ms`: `250 ms` (range `1..=2_000 ms`)
- `max_output_bytes`: `256 KiB` (hard ceiling `1 MiB`)

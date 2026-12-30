# Month 2 Evidence: Robot Joint Manufacturing Release Pack & CMM Correlation Harness

This record documents the reproducible shop-floor manufacturing release pack generator
(`scripts/robot_joint_mfg_pack.py`) and physical metrology correlation verifier
(`scripts/correlate_cmm_mass.py`) executed live against `examples/verified-edits/robot_joint.cadio`
across both `Standard` and `HeavyDuty` production configurations.

Companion geometry, undo/redo, lint negative-control (`Misaligned`), and render verification live in
[month2-robot-joint.md](month2-robot-joint.md).

## Scope & Exercised Channels

- **Source document**: `examples/verified-edits/robot_joint.cadio` (`sha256: 96678852e8fd...`) —
  10 occurrences, 7 unique part definitions, associative A3 `Joint` drawing sheet.
- **Release generator**: `scripts/robot_joint_mfg_pack.py --out /tmp/cadio-rj-pack --verify-occt`
  driving the live headless `cadio` CLI (`--profile ci` build) with zero committed binary exports.
- **Correlation verifier**: `scripts/correlate_cmm_mass.py` validated offline against synthetic
  nominal-midpoint pass, exact tolerance boundary, out-of-tolerance fail, partial-sheet fail
  precedence, blank `cmm_template.csv` pending, and malformed CSV fixtures in
  `scripts/tests/test_robot_joint_mfg_pack.py`.
- **Rust integration test**: `crates/cadio-app/tests/modeling/step_transfer/robot_joint.rs`
  (`robot_joint_manufacturing_pack_covers_mass_meshes_cnc_gcode_and_a3_drawings`), verifying BOM
  volumes and density-weighted mass budgets, `cadio_exchange::read_3mf` + `cadio_exchange::stl::read_binary`
  watertightness, DFM checks, 3-axis CAM gouge-free RS-274 G-code, A3 SVG + PDF export, and
  `observe.lint` across `Standard`, `HeavyDuty`, and `Misaligned`.
- **Independent STEP readback**: Open CASCADE `7.9.3` (`scripts/step-transfer/check.cpp`) verifying
  both `Standard` and `HeavyDuty` 10-body assemblies (`58` faces, exact volume, all `10` world
  centroids) plus all `7` per-part STEP files per configuration (`16/16` STEP files valid).

## Physical Fabrication & CMM Status: Pending Physical Shop-Floor Run

- **Current hardware status**: **`PENDING_PHYSICAL_MEASUREMENTS`** (`0/59` CSV inspection checks and
  `0/12` composite bolt-pattern true-position evaluations measured for both `Standard` and
  `HeavyDuty`).
- **Strict honesty statement**: No physical CNC machining, 3D printing, micrometer/CMM probing, or
  digital-scale weighing has been performed in this automated run, and **no physical shop-floor
  measurements have been fabricated or substituted**.
- Running `scripts/correlate_cmm_mass.py` against each generated blank `cmm_template.csv` produces
  verdict `PENDING_PHYSICAL_MEASUREMENTS` (`0` PASS, `0` FAIL, `59` scalar checks PENDING, `12`
  true-position checks PENDING). All passing/failing correlation cases in
  `scripts/tests/test_robot_joint_mfg_pack.py` are explicitly labeled synthetic test fixtures.
- Once physical parts are machined and inspected on a CMM and digital scale, populate the `measured`,
  `inspector`, and `timestamp_utc` columns in `cmm_template.csv` and run `scripts/correlate_cmm_mass.py`
  to produce a signed-off physical correlation report.

## Live BOM Volumes & Material-Assigned Mass Budget

Engineering material densities applied to Cadio's live `observe.bom` B-Rep volumes
(`mass_g = volume_mm3 / 1000 * density_g_cm3`):

- **6061-T6 Aluminum**: `2.70 g/cm³` (`anodized_black`, `slate`, `brushed_aluminum`, `anodized_red`)
- **4140 / 304 Steel**: `7.85 g/cm³` (`chrome_steel`, `knurled_steel`)
- **Cast Acrylic (PMMA)**: `1.19 g/cm³` (`clear_acrylic`)

| Part ID | Def | Part Name | Qty | `.cadio` Preset | Engineering Material (`g/cm³`) | `Standard` Vol (`mm³`) | `Standard` Mass (`g`) | `HeavyDuty` Vol (`mm³`) | `HeavyDuty` Mass (`g`) | Mass Tol |
| --- | --- | --- | :---: | --- | --- | ---: | ---: | ---: | ---: | :---: |
| `f33` | `f1` | Motor body *(solid envelope surrogate)* | 1 | `anodized_black` | 6061-T6 Al (`2.70`) | `54,739.11` | `147.80` | `76,453.80` | `206.43` | `±5.0%` |
| `f34` | `f2` | Output shaft | 1 | `chrome_steel` | 4140 Steel (`7.85`) | `4,750.09` | `37.29` | `8,444.60` | `66.29` | `±2.0%` |
| `f35` | `f8` | Mounting bracket *(CNC Al)* | 1 | `slate` | 6061-T6 Al (`2.70`) | `41,231.92` | `111.33` | `50,311.14` | `135.84` | `±2.0%` |
| `f36` | `f17` | Reducer housing *(CNC Al)* | 1 | `brushed_aluminum` | 6061-T6 Al (`2.70`) | `65,518.29` | `176.90` | `82,105.90` | `221.69` | `±2.0%` |
| `f37` | `f26` | Output flange *(CNC Al)* | 1 | `anodized_red` | 6061-T6 Al (`2.70`) | `20,883.74` | `56.39` | `27,280.02` | `73.66` | `±2.0%` |
| `f38` | `f29` | Inspection cover | 1 | `clear_acrylic` | Cast Acrylic (`1.19`) | `26,439.64` | `31.46` | `31,667.25` | `37.68` | `±3.0%` |
| `f39..f42` | `f32` | M5×34 socket cap screw | 4 | `knurled_steel` | 304/Alloy Steel (`7.85`) | `3,675.66` | `28.85` | `3,675.66` | `28.85` | `±3.0%` |
| **`f35+f36+f37`** | — | **Machined 6061-T6 Al sub-kit** | **3** | — | **6061-T6 Al (`2.70`)** | **`127,633.94`** | **`344.61`** | **`159,697.06`** | **`431.18`** | **`±2.0%`** |
| **Assembly** | — | **Full 10-occurrence robot joint** | **10** | — | **Mixed** | **`217,238.45`** | **`590.01`** | **`279,938.37`** | **`770.44`** | **`±2.5%`** |

> Note: `f33` (`Motor body`) is modeled as a solid cylindrical stator envelope in `robot_joint.cadio`
> (`2.70 g/cm³` solid aluminum surrogate). For hardware builds using a commercial wound-copper BLDC
> stator, compare individual machined aluminum part masses (`MASS-03..05`) and the machined 6061-T6
> sub-kit mass (`MASS-08`: `344.61 g` Standard / `431.18 g` HeavyDuty) directly on a `0.01 g` scale.

## Live Manufacturing Export & Verification Metrics

### 1. Independent Open CASCADE `7.9.3` STEP Readback

Both configurations passed `check-step-transfer` (`BRepCheck_Analyzer::IsValid() == true`, `roots=1`,
`transferred=1`) on the full 10-body assembly (`58` faces, exact volume to `< 1e-5 mm³`, all `10`
world centroids to `< 1e-6 mm`) and on every single per-part STEP file (`f33`: `3` faces, `f34`: `3`,
`f35`: `11`, `f36`: `8`, `f37`: `8`, `f38`: `5`, `f39`: `5`):

| Configuration | Assembly STEP | Per-Part STEP Files | OCCT `7.9.3` Status |
| --- | --- | --- | --- |
| `Standard` | `robot_joint_Standard_assembly.step` (`102,319 B`, `7` defs / `10` instances) | `7/7` valid (`4,409–33,599 B`) | **VERIFIED** (`58` faces, `217,238.45 mm³`, `10` centroids) |
| `HeavyDuty` | `robot_joint_HeavyDuty_assembly.step` (`102,412 B`, `7` defs / `10` instances) | `7/7` valid (`4,415–33,606 B`) | **VERIFIED** (`58` faces, `279,938.37 mm³`, `10` centroids) |

### 2. Watertight 3MF & Binary STL Meshes + 3D-Print DFM

Every `.3mf` export passed Cadio's closed-manifold and positive-volume gate (`cadio_kernel::is_closed`
and `mesh_volume > 0`), and binary `.stl` exports were generated for all four prototype parts (`f35`,
`f36`, `f37`, `f38`):

| Configuration | Assembly 3MF (`7` objs / `10` items) | `f35` Bracket (`.3mf` / `.stl`) | `f36` Reducer (`.3mf` / `.stl`) | `f37` Flange (`.3mf` / `.stl`) | `f38` Cover (`.3mf` / `.stl`) | Print DFM (`45°`, `min_wall 1.0 mm`) |
| --- | --- | --- | --- | --- | --- | --- |
| `Standard` | `47,152` tris (`651,312 B`) | `10,272` tris (`145,944 B` / `513,684 B`) | `12,304` tris (`178,992 B` / `615,284 B`) | `12,304` tris (`177,612 B` / `615,284 B`) | `4,092` tris (`52,959 B` / `204,684 B`) | `+Z`: `5` findings (`f38` flat roof + `4×` M5 heads); **`-Z` inverted: `0` findings (`clean`)** |
| `HeavyDuty` | `47,154` tris (`658,378 B`) | `10,272` tris (`146,152 B` / `513,684 B`) | `12,304` tris (`178,023 B` / `615,284 B`) | `12,304` tris (`178,870 B` / `615,284 B`) | `4,094` tris (`59,334 B` / `204,784 B`) | `+Z`: `5` findings (`f38` flat roof + `4×` M5 heads); **`-Z` inverted: `0` findings (`clean`)** |

**Actionable print orientation guidance**: Print `f35`, `f36`, and `f37` flat (`+Z` or `-Z`, zero
overhangs), and print `f38` (`Inspection cover`) **inverted (`-Z`, 4 mm top window on the build
plate)** to eliminate the `90°` internal ceiling overhang without support material.

### 3. 3-Axis CNC DFM & B-Rep Gouge-Verified RS-274 G-Code

Each machined 6061-T6 aluminum part (`f35`, `f36`, `f37`) receives a deterministic pure-ASCII ISO
6983 RS-274 G-code program (`G21` mm) machining all features from solid billet stock with B-Rep
gouge-verified base operations (`observe.cam_verify` `0` gouges down to `z_bot`) followed by
tool-specific full-diameter through-hole breakthrough overtravel into under-part fixture clearance
(`118°` twist-drill tip height `(D/2)/tan(59°) + 1.0 mm` exit margin; `+2.0 mm` lead-chamfer
overtravel for the `T5` H7 reamer, with flute-length reach checks on every tool):
- `T1` Ø6.0 mm flat end mill: top facing + climb outer `contour_25d`,
- `T2` Ø5.2 mm twist drill: 4× M5 clearance bolt holes (`G83`, `+2.562 mm` breakthrough),
- `T3` pilot twist drill (`0.5 × bore_d`): central shaft bore pilot (`G83` at `X0.000 Y0.000`,
  `+2.833–4.004 mm` breakthrough),
- `T4` bore drill: finish clearance bore (`G83` Ø16/20 mm on `f35`, Ø14/18 mm on `f36`,
  `+5.206–7.009 mm` breakthrough) or pre-ream drill (`G83` Ø11.8/15.8 mm on `f37`,
  `+4.545–5.747 mm` breakthrough, leaving `0.20 mm`/side reaming allowance),
- `T5` H7 chucking reamer (`f37` only): straight-feed `G81` finish ream (`1,200 RPM`, `80 mm/min`,
  Ø12.20 mm `Standard` / Ø16.20 mm `HeavyDuty`, `+2.000 mm` lead breakthrough) holding ISO 286-2
  `H7` (`+0.000/+0.018 mm`) for `CTQ-02`.

| Config | Part | Program | File | Ops | Central Bore (`mm`) | Min Fixture Clearance | Lines | Bytes | Base Cut Length (`mm`) | Base Cycle (`s`) | `observe.cam_verify` |
| --- | --- | :---: | --- | :---: | --- | :---: | ---: | ---: | ---: | ---: | :---: |
| `Standard` | `f35` Mounting bracket | `O0035` | `f35_mounting_bracket.nc` | `5` | `Ø16.00` (`+5.807 mm` `G83`) | `>= 8.0 mm` | `102` | `3,248` | `2,786.50` | `238.68` | **PASS** (`5/5` ops, `0` gouges) |
| `Standard` | `f36` Reducer housing | `O0036` | `f36_reducer_housing.nc` | `5` | `Ø14.00` (`+5.206 mm` `G83`) | `>= 8.0 mm` | `111` | `3,768` | `3,515.55` | `316.41` | **PASS** (`5/5` ops, `0` gouges) |
| `Standard` | `f37` Output flange | `O0037` | `f37_output_flange.nc` | `6` | `Ø12.20 H7` (`+4.545` `G83` + `+2.000` `G81`) | `>= 7.0 mm` | `104` | `3,410` | `2,182.72` | `202.61` | **PASS** (`6/6` ops, `0` gouges) |
| `HeavyDuty` | `f35` Mounting bracket | `O0035` | `f35_mounting_bracket.nc` | `5` | `Ø20.00` (`+7.009 mm` `G83`) | `>= 10.0 mm` | `106` | `3,392` | `3,226.50` | `271.68` | **PASS** (`5/5` ops, `0` gouges) |
| `HeavyDuty` | `f36` Reducer housing | `O0036` | `f36_reducer_housing.nc` | `5` | `Ø18.00` (`+6.408 mm` `G83`) | `>= 9.0 mm` | `115` | `3,912` | `4,018.19` | `356.01` | **PASS** (`5/5` ops, `0` gouges) |
| `HeavyDuty` | `f37` Output flange | `O0037` | `f37_output_flange.nc` | `6` | `Ø16.20 H7` (`+5.747` `G83` + `+2.000` `G81`) | `>= 8.0 mm` | `108` | `3,554` | `2,582.49` | `232.59` | **PASS** (`6/6` ops, `0` gouges) |

**CNC DFM (`observe.lint`: `min_wall = 1.0 mm`, `min_internal_fillet = 0.5 mm`, `max_pocket_aspect_ratio = 6.0`, `tool_axes = ["z", "-z"]`)**:
- `0` thin-wall violations (`f35` min wall `8.00 mm`, `f36` `7.40 mm`, `f37` `2.40 mm`),
- `0` internal-fillet violations, `0` pocket-aspect-ratio violations, `0` unsupported DFM refusals,
- `4` live `undercut_violation` advisories recorded honestly in `dfm_cnc_report.json` on the coaxial
  central bore/cavity cylindrical faces (`f35:328`, `f36:227`, `f37:227`, `f38:28`) due to vertical
  ray grazing along full-height cylindrical seams in the current kernel raycaster (the 4× M5 bolt
  holes pass cleanly and `observe.cam_verify` verifies `0.000 mm` gouge on all CNC toolpaths).

### 4. Production A3 Multi-View Associative Drawing Sheets (`SVG` + `PDF`)

| Configuration | Sheet | Trim Size (`mm`) | Views | Curves | Associative Annotations | SVG (`B`) | PDF (`B`) |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: |
| `Standard` | `Joint` | `420.0 × 297.0` (A3) | `front`, `top` | `95` | `5` (`80.00`, `Ø12.00`, `Ø44.00`, `Ø64.00`, `Ø5.20`) | `8,570` | `9,461` (`%PDF-`) |
| `HeavyDuty` | `Joint` | `420.0 × 297.0` (A3) | `front`, `top` | `95` | `5` (`88.00`, `Ø16.00`, `Ø52.00`, `Ø72.00`, `Ø5.20`) | `8,569` | `9,492` (`%PDF-`) |

## Full CTQ Dimensional, Per-Hole True-Position & Mass Inspection Plan (`59` CSV Checks + `12` True-Position Zones)

Every nominal value below is derived directly from live Cadio `observe.facts`, `observe.lint`, and
`observe.bom` outputs and serialized to `<out>/<config>/inspection/inspection_plan.json` +
`cmm_template.csv`. Bolt patterns are inspected per individual hole (`H1`–`H4`, `24` datum-referenced
`(X, Y)` checks relative to central bore Datum `A`) plus `12` composite cylindrical true-position
evaluations (`TP = 2 * sqrt(dx² + dy²) <= Ø0.1000 mm`) in `scripts/correlate_cmm_mass.py` so neither
tangential bolt-circle displacement nor opposing radial errors can cancel in an average:

| Check ID | Part | Feature | Unit | `Standard` Nom | `HeavyDuty` Nom | Tolerance Band | Instrument |
| --- | --- | --- | :---: | ---: | ---: | --- | --- |
| `CTQ-01` | `f34` | Output shaft OD | `mm` | `12.0000` | `16.0000` | ISO 286-2 g6 (`-0.017/-0.006 mm`) | Micrometer / CMM |
| `CTQ-02` | `f37` | Output flange central slip-fit bore | `mm` | `12.2000` | `16.2000` | ISO 286-2 H7 (`+0.000/+0.018 mm`) | Bore gauge / CMM |
| `CTQ-03` | `f36` | Reducer housing central clearance bore | `mm` | `14.0000` | `18.0000` | ISO 2768-m (`±0.20 mm`) | Bore gauge / CMM |
| `CTQ-04` | `f35` | Mounting bracket central clearance bore | `mm` | `16.0000` | `20.0000` | ISO 2768-m (`±0.20 mm`) | Bore gauge / CMM |
| `CTQ-05` | `f35` | Mounting bracket 4× M5 bolt hole diameter | `mm` | `5.2000` | `5.2000` | ISO 2768-m (`±0.10 mm`) | Pin gauge / CMM |
| `CTQ-06` | `f36` | Reducer housing 4× M5 bolt hole diameter | `mm` | `5.2000` | `5.2000` | ISO 2768-m (`±0.10 mm`) | Pin gauge / CMM |
| `CTQ-07` | `f37` | Output flange 4× M5 bolt hole diameter | `mm` | `5.2000` | `5.2000` | ISO 2768-m (`±0.10 mm`) | Pin gauge / CMM |
| `CTQ-08` | `f33` | Motor body stator OD | `mm` | `44.0000` | `52.0000` | ISO 2768-m (`±0.30 mm`) | Caliper / CMM |
| `CTQ-09` | `f35` | Mounting bracket overall width (X) | `mm` | `80.0000` | `88.0000` | ISO 2768-m (`±0.30 mm`) | Caliper / CMM |
| `CTQ-10` | `f35` | Mounting bracket overall depth (Y) | `mm` | `68.0000` | `76.0000` | ISO 2768-m (`±0.30 mm`) | Caliper / CMM |
| `CTQ-11` | `f36` | Reducer housing OD | `mm` | `64.0000` | `72.0000` | ISO 2768-m (`±0.30 mm`) | Micrometer / CMM |
| `CTQ-12` | `f37` | Output flange OD | `mm` | `54.0000` | `62.0000` | ISO 2768-m (`±0.30 mm`) | Micrometer / CMM |
| `CTQ-13` | `f38` | Inspection cover OD | `mm` | `64.0000` | `72.0000` | ISO 2768-m (`±0.30 mm`) | Caliper / CMM |
| `CTQ-14` | `f38` | Inspection cover internal cavity ID | `mm` | `56.0000` | `64.0000` | ISO 2768-m (`±0.30 mm`) | Bore gauge / CMM |
| `POS-F35-H1..H4-{X,Y}` *(8 checks)* | `f35` | Mounting bracket 4× M5 bolt hole `(X, Y)` rel. Datum `A` (`H1 +X`, `H2 +Y`, `H3 -X`, `H4 -Y`) | `mm` | `(±22.0, 0)` / `(0, ±22.0)` | `(±26.0, 0)` / `(0, ±26.0)` | Datum `A` `±0.050 mm` + **`⌖ Ø0.10 \| A`** (`TP-F35-H1..H4`) | CMM |
| `POS-F36-H1..H4-{X,Y}` *(8 checks)* | `f36` | Reducer housing 4× M5 bolt hole `(X, Y)` rel. Datum `A` (`H1 +X`, `H2 +Y`, `H3 -X`, `H4 -Y`) | `mm` | `(±22.0, 0)` / `(0, ±22.0)` | `(±26.0, 0)` / `(0, ±26.0)` | Datum `A` `±0.050 mm` + **`⌖ Ø0.10 \| A`** (`TP-F36-H1..H4`) | CMM |
| `POS-F37-H1..H4-{X,Y}` *(8 checks)* | `f37` | Output flange 4× M5 bolt hole `(X, Y)` rel. Datum `A` (`H1 +X`, `H2 +Y`, `H3 -X`, `H4 -Y`) | `mm` | `(±22.0, 0)` / `(0, ±22.0)` | `(±26.0, 0)` / `(0, ±26.0)` | Datum `A` `±0.050 mm` + **`⌖ Ø0.10 \| A`** (`TP-F37-H1..H4`) | CMM |
| `CTQ-18` | `f34/f37` | Shaft-to-output-flange radial slip-fit clearance | `mm` | `0.1000` | `0.1000` | Derived H7/g6 (`+0.0030/+0.0175 mm`) | Feeler gauge / CMM |
| `CTQ-19` | `f34/f36` | Shaft-to-reducer-housing radial clearance | `mm` | `1.0000` | `1.0000` | ISO 2768-m derived (`±0.15 mm`) | CMM |
| `CTQ-20` | `f34/f35` | Shaft-to-mounting-bracket radial clearance | `mm` | `2.0000` | `2.0000` | ISO 2768-m derived (`±0.15 mm`) | CMM |
| `CTQ-21` | `f37/f38` | Output-flange-to-inspection-cover radial clearance | `mm` | `1.0000` | `1.0000` | ISO 2768-m derived (`±0.30 mm`) | CMM / Feeler gauge |
| `CTQ-22` | `f35..f36/f39..f42` | M5 screw shank-to-bolt-hole radial clearance | `mm` | `0.1000` | `0.1000` | Fastener clearance (`-0.05/+0.08 mm`) | Pin / CMM |
| `CTQ-23` | `f35` | Mounting bracket thickness (Z) | `mm` | `8.0000` | `8.0000` | ISO 2768-m (`±0.20 mm`) | Micrometer / Height gauge |
| `CTQ-24` | `f36` | Reducer housing axial height (Z) | `mm` | `22.0000` | `22.0000` | ISO 2768-m (`±0.20 mm`) | Height gauge / CMM |
| `CTQ-25` | `f37` | Output flange axial thickness (Z) | `mm` | `10.0000` | `10.0000` | ISO 2768-m (`±0.20 mm`) | Micrometer / Height gauge |
| `CTQ-26` | `f38` | Inspection cover overall height (Z) | `mm` | `22.0000` | `22.0000` | ISO 2768-m (`±0.20 mm`) | Height gauge / CMM |
| `CTQ-27` | `f34` | Output shaft overall length (Z) | `mm` | `42.0000` | `42.0000` | ISO 2768-m (`±0.30 mm`) | Caliper / Height gauge |
| `CTQ-28` | `f35+f36+f37` | Machined structural axial stack (Z) | `mm` | `40.0000` | `40.0000` | ISO 2768-m (`±0.30 mm`) | Height gauge / CMM |
| `CTQ-29` | `assembly` | Overall assembly axial stack height (Z) | `mm` | `88.0000` | `88.0000` | ISO 2768-m cumulative (`±0.50 mm`) | Height gauge / CMM |
| `MASS-01` | `f33` | Motor body mass (6061-T6 Al surrogate) | `g` | `147.796` | `206.425` | `±5.0%` | Digital scale (0.01 g) |
| `MASS-02` | `f34` | Output shaft mass (4140 Steel) | `g` | `37.288` | `66.290` | `±2.0%` | Digital scale (0.01 g) |
| `MASS-03` | `f35` | Mounting bracket mass (6061-T6 Al) | `g` | `111.326` | `135.840` | `±2.0%` | Digital scale (0.01 g) |
| `MASS-04` | `f36` | Reducer housing mass (6061-T6 Al) | `g` | `176.899` | `221.686` | `±2.0%` | Digital scale (0.01 g) |
| `MASS-05` | `f37` | Output flange mass (6061-T6 Al) | `g` | `56.386` | `73.656` | `±2.0%` | Digital scale (0.01 g) |
| `MASS-06` | `f38` | Inspection cover mass (Cast Acrylic) | `g` | `31.463` | `37.684` | `±3.0%` | Digital scale (0.01 g) |
| `MASS-07` | `f39..f42` | 4× M5×34 socket cap screws mass (304 Steel) | `g` | `28.854` | `28.854` | `±3.0%` | Digital scale (0.01 g) |
| `MASS-08` | `f35+f36+f37` | Machined 6061-T6 Al sub-kit mass | `g` | `344.612` | `431.182` | `±2.0%` | Digital scale (0.01 g) |
| `MASS-09` | `assembly` | Full 10-occurrence robot joint assembly mass | `g` | `590.013` | `770.435` | `±2.5%` | Digital scale (0.1 g) |

## Shop-Floor Reproduction Commands

```bash
# 1. Build Cadio CLI (ci profile optimizes cadio-kernel + cadio-model)
cargo build --offline --locked --profile ci -p cadio-app --bin cadio

# 2. Generate the complete Standard + HeavyDuty manufacturing release pack (never commit --out)
python3 scripts/robot_joint_mfg_pack.py --out /tmp/cadio-rj-pack --verify-occt

# 3. Correlate shop-floor measurements (blank cmm_template.csv yields PENDING_PHYSICAL_MEASUREMENTS)
python3 scripts/correlate_cmm_mass.py \
  --plan /tmp/cadio-rj-pack/Standard/inspection/inspection_plan.json \
  --measurements /tmp/cadio-rj-pack/Standard/inspection/cmm_template.csv \
  --out-json /tmp/cadio-rj-pack/Standard/inspection/correlation_report.json \
  --out-md /tmp/cadio-rj-pack/Standard/inspection/correlation_report.md

# 4. Run offline unit tests (synthetic fixtures covering pass/boundary/fail/pending/malformed CSV)
python3 -m unittest scripts/tests/test_robot_joint_mfg_pack.py -v

# 5. Run Rust modeling integration tests + independent OCCT STEP readback
cargo test --offline --locked --profile ci -p cadio-app --test modeling robot_joint -- --test-threads=1
bash scripts/check-step-transfer.sh robot_joint
```

# Cadio Examples

Cadio stores engineering models as deterministic `# cadio-document 2` Document Programs: human-readable, diffable command histories that replay into identical pure-Rust B-Rep geometry in the desktop workbench (`just ui`), CLI (`cadio run`), Unix socket (`cadio agent`), and MCP (`cadio mcp`).

## Edit a PCB enclosure

Open [the enclosure](verified-edits/pcb_enclosure.cadio). In the base design select the front wall of the housing and change `H` from 30 to 38 mm. The floor stays at z = −15 mm. The shell keeps a 2.5 mm wall, four mounting axes remain at (±40, ±22.5) mm, and the 13 × 6 mm USB opening stays centred at z = −2.4 mm. The cover slides up by 8 mm. Inspect the PCB sheet and the six BOM rows. The assembly exports twelve solids, including four standoffs and four simplified fasteners.

To inspect the failure cases, activate a saved configuration and use **Check assembly**. The named configurations override the base expressions. All three 38 mm variants have the same sum of part volumes.

| Configuration | Height (mm) | Cover centre z (mm) | Expected check |
| --- | ---: | ---: | --- |
| Standard | 30 | 16.5 | Seated |
| OldCover | 38 | 16.5 | Cover intersects the shell |
| Floating | 38 | 26.5 | No overlap, but 2 mm above the seat |
| Seated | 38 | 24.5 | Seated, USB clearance 0.5 mm |

The port and fasteners are envelopes. This example does not establish thread engagement, tolerances or manufacturing readiness. Draft configurations can be saved and exported for inspection. Run `bash scripts/check-step-transfer.sh step_transfer::pcb_enclosure::` with an Open CASCADE development installation to check the saved assemblies in an independent reader.

## Interactive Start Surface Gallery (`examples/gallery/`)

All six gallery models below are wired directly into the desktop **Start Surface (`EXAMPLES / GALLERY`)** for one-click loading:

| Example | File | Features Showcased |
| --- | --- | --- |
| **L-Bracket** | [`gallery/l_bracket.cadio`](gallery/l_bracket.cadio) | 2D sketch constraint solver (`doc.set_constraints`), edge fillet, mounting pad with cut hole, `! param` / `! bind` |
| **Bolted Flange** | [`gallery/bolted_flange.cadio`](gallery/bolted_flange.cadio) | 360° tapered `doc.revolve` rings, hidden M6 fastener template, `doc.pattern_circular`, `! param` / `! bind` |
| **Heatsink Housing** | [`gallery/heatsink_housing.cadio`](gallery/heatsink_housing.cadio) | Open-top `doc.shell` enclosure, hidden cooling fin template, `doc.pattern_linear` fin array, `! param` / `! bind` |
| **Stepped Drive Shaft** | [`gallery/stepped_shaft.cadio`](gallery/stepped_shaft.cadio) | Coaxial multi-stage cylinders & tapered `doc.revolve` thrust collar, `! param` / `! bind` |
| **Hinge Assembly** | [`gallery/hinge_assembly.cadio`](gallery/hinge_assembly.cadio) | Reusable leaf & pin definitions, `doc.occurrence`, associative `doc.mate` |
| **NEMA-17 Mount** | [`gallery/nema17_mount.cadio`](gallery/nema17_mount.cadio) | Pilot bore (`doc.cut_hole`), M3 bolt pattern, `! param` / `! bind`, multi-SKU `! config` (`standard` / `heavy_duty`) |

Run any gallery model headlessly from the repository root:

```sh
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/gallery/l_bracket.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/gallery/bolted_flange.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/gallery/heatsink_housing.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/gallery/stepped_shaft.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/gallery/hinge_assembly.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/gallery/nema17_mount.cadio
```

## Mechanical Assembly Benchmarks (`examples/benchmarks/`)

Three larger mechanical assembly benchmarks live under [`examples/benchmarks/`](benchmarks/) and are verified by `crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` and documented in [docs/benchmarks.md](../docs/benchmarks.md):

- [`benchmarks/nema17_bracket.cadio`](benchmarks/nema17_bracket.cadio)
- [`benchmarks/flanged_coupling.cadio`](benchmarks/flanged_coupling.cadio)
- [`benchmarks/enclosure_shell.cadio`](benchmarks/enclosure_shell.cadio)

## Parametric Rust DSL Showcases (`examples/showcase/`)

These assemblies use Cadio’s Rust DSL (`cadio-design`) to drive multiple parts from a crank angle. A motion check samples the stated angles. Interference between those angles requires a separate check.

| Showcase | File | Highlights |
| --- | --- | --- |
| **60° 4-Stroke V-Twin Engine** | [`showcase/v_twin_engine_4stroke.rs`](showcase/v_twin_engine_4stroke.rs) | **236** functional B-Rep parts, **193** analytical kinematic bindings driven by `crank_deg` (`0..720°`), **0 clashes** across 27,730 body pairs: split billet crankcase, main roller bearings, counterweighted crank webs, offset crankpin, side-by-side articulating connecting rods with bronze bushings, 3-ring hollow pistons, 1:2 meshed brass timing gears, camshaft + lobes, pushrods, anodized-red rocker arms, 4 poppet valves + springs, copper headers, and carbon-fiber mufflers |
| **5-Cylinder Radial Aircraft Engine** | [`showcase/radial_5_aircraft_engine.rs`](showcase/radial_5_aircraft_engine.rs) | **477** instances of **75** part definitions, with **223** bindings driven by `crank_deg`. The static check reports zero clashes across 113,526 pairs. The assembly includes a split billet crankcase + 10-bolt circumferential flange, tapered revolved conical nose case, propeller hub & conical spinner, rear supercharger diffuser & brass-venturi carburetor, counterweighted crankshaft, **master connecting rod + 4 articulated link rods** with bronze knuckle bushings, 5 graduated circular-fin air-cooled cylinders, dual overhead rocker boxes, 10 angled chrome pushrods, 5 angled ceramic spark plugs + ignition ring, 5 aluminum intake runners, and a rear brass-sleeved copper toroidal exhaust collector ring |

Run the radial engine at 0°, 90°, 180° and 270°, then check the saved and reopened assembly against an independent STEP reader (requires OCCT development headers).

```sh
cargo run --release --offline --locked --bin cadio -- eval examples/showcase/radial_5_aircraft_engine.rs \
  --check-motion crank_deg=0..360:4 --strict-interference
bash scripts/check-step-transfer.sh step_transfer::radial
```

Render and export the V-twin with Studio RT.

```sh
cargo run --release --offline --locked --bin cadio -- eval examples/showcase/v_twin_engine_4stroke.rs \
  --strict-interference \
  --render-mode rt --spp 64 --width 1920 --height 1200 \
  --render v_twin_rt_iso.png \
  --section z=5.8:v_twin_section.png \
  --explode 45:v_twin_exploded.png \
  --export-step v_twin_engine_4stroke.step
```

## Design intent and delivery scope

The counts below refer to placed solids in a document STEP export. A named part export contains only its definition in local coordinates. A hidden template contributes through its occurrences. A suppressed blank, mate or fit adds no material. Use explicit engineering placements for seats, pins and patterns. A position chosen to display a new body beside its neighbor cannot establish a fit.

No example permits material penetration for delivery. Bolt envelopes in layout studies mark future holes. A clash with one remains a finding until the hole and its clearance are modeled. A draft can be opened, edited and exported for review. A clean contact graph alone cannot establish unmodeled dimensions, missing members or readiness for manufacture. Dimensions are in mm.

| Source | Stage and simplifications | Required contact, clearance and alignment | Document STEP |
| --- | --- | --- | --- |
| [Enclosure](benchmarks/enclosure_shell.cadio) | Shell fit study without board, connector or fastening hardware | Slider keeps lid centered and aligned on rim, all four posts on floor, gaps 0 ±0.001. Post axes at (±40, ±22.5). | 6 · shell, lid, four posts |
| [Coupling](benchmarks/flanged_coupling.cadio) | Layout with cylindrical bolt envelopes and no fastener holes | Hub seats on flange at z=10. Shaft coaxial with both bores, radial clearance 0.05 ±0.01. Four bolt centers on radius 24. | 7 · flange, hub, shaft, four bolts |
| [NEMA bracket](benchmarks/nema17_bracket.cadio) | Mounting layout with bolt envelopes | Frame and pilot plate meet at x=0. Four axes on a 31 × 31 pattern need unobstructed holes and a clear pilot. | 6 · frame, plate, four bolts |
| [Heatsink](gallery/heatsink_housing.cadio) | Separate fins, no thermal joint material | Each fin seats on the underside at z=−12 with gap 0 ±0.001. Centers spaced 8, clear gap 6. | 8 · housing, seven fins |
| [Stepped shaft](gallery/stepped_shaft.cadio) | Separate coaxial stages, no journal fit tolerances | End contacts at z=30 and 54. Collar seats on the shoulder and surrounds the spindle with nominal zero radial gap. | 4 · journal, shoulder, spindle, collar |
| [Bolted flange](gallery/bolted_flange.cadio) | Layout with six bolt envelopes | Rings coaxial and seated at z=12. Bolts need clear holes on the declared bolt circle. | 8 · two rings, six bolts |
| [Hinge](gallery/hinge_assembly.cadio) | Mate study without complete knuckles | Inner datums along +X are 8 apart. Both leaves touch the Ø8 pin along Y. Rotation clearance remains unverified. | 3 · two leaves, pin |
| [L-bracket](gallery/l_bracket.cadio) | Separate pad and frame study | Pad must seat against the frame with a clear mounting bore. Overlapping stock requires an explicit join or repositioning. | 2 · frame, pad |
| [NEMA mount](gallery/nema17_mount.cadio) | Configurable layout with bolt envelopes | Base and plate must seat at the plate edge. Check both configurations for pilot and bolt clearance on the 31 × 31 pattern. | 6 · plate, base, four bolts |
| [Motor plate](gallery/motor_plate.cadio) | Single-part negative control, no physical pilot | The bore must clear the pilot. The supplied 21 bore and 22 pilot imply −0.5 radial clearance and fail that requirement. | 1 · plate |

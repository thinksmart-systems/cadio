# Manufacturable Mechanical Assembly Benchmarks

Eight mechanical benchmarks live in [`crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs`](../crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs): three drive the saved documents under [`examples/benchmarks/`](../examples/benchmarks/) and five measure a Stage 1 graduation closure. Each is exercised end-to-end through the public command layer. The three saved documents are authored solely via `cadio_app::session::Session` + `doc.save` (`ParamCheck::Strict`), replay deterministically through `cadio run`, export closed-form STEP (`ISO-10303-21;`) and closed ASCII/binary STL meshes, and support base-document parametric edits (`cadio run <plan.json> --base <benchmark>.cadio`) with identity-level `diff` and `doc.apply_patch`.

## Stage 1 Graduation Benchmarks

Five benchmarks author their parts in memory (nothing is added to `examples/`) and assert on real geometry, BOM rows and written files inside isolated `TempDir`s:

| Test | Stage 1 closure it measures | Measured facts |
| --- | --- | --- |
| `stage1_step_interop_bracket_benchmark` | STEP AP214/AP242 interop | A Ø8 mm bored `40 × 24 × 10` plate exports as `ISO-10303-21;` / `FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));` / `MANIFOLD_SOLID_BREP`, reads back with the same face and shell count and volume within `1e-2 mm³`, and imports into a second document through `doc.import_step` as the same solid |
| `stage1_unified_boolean_tangent_fillet_shell_benchmark` | Kernel closure | A `difference` cut keeps `plate − bore` within `1.0 mm³`; a multi-body `union` with `fuzzy_tolerance` adds the boss; a `seed_edge` + `tangent_chain` fillet adds faces and removes corner volume; a `wall: 2.0` `doc.shell` on a `Ø24 × 20` collar cylinder stays a closed manifold with `0 < volume < solid volume` |
| `stage1_external_subassembly_bom_benchmark` | Cross-file sub-assemblies | `doc.link_component` places one occurrence of a `quantity: 2` part, `observe.bom` reports its `source_path`, unit, positive volume and area; rewriting the leaf file and `doc.reload_links` reloads it and the row measures more |
| `stage1_production_drawing_sheet_benchmark` | Production drawings | `doc.create_drawing_sheet` (A3) + orthographic/section/detail/auxiliary views + a toleranced datum dimension re-measured at Ø8; `doc.export_drawing_sheet` writes DXF (`SECTION`/`ENTITIES`/`CALLOUT`/`SHEET`), SVG (`<svg`, `420mm × 297mm`, `<g>`) and vector PDF (`%PDF-1.4`, `MediaBox`) to `TempDir` |
| `stage1_sketch_closure_to_solid_benchmark` | Sketch closure | `sketch.extend` lands on a construction line and refuses afterwards; the live snap cue reads `horizontal`; `sketch.fillet` makes one tangent arc and drops the stale constraint; `sketch.chamfer` bevels; `sketch.close` yields a valid closed solid of `19.3750 mm³` (`(2.0 − 0.5·0.5·0.25) × 10.0`, the rectangle less the bevel triangle) for the bevelled `2 × 1 × 10` rect |

## Summary Metrics (`mm`)

`observe.report` measures the evaluated product. It counts each placed part with its nested quantity and each independent body once. Hiding a part leaves its contribution intact. Suppressing it removes that contribution. The active and visible columns sum feature records for comparison. Use `observe.document` to inspect the complete feature history.

| Benchmark | Digest (`sha256`) | `observe.report` (`bodies` / `faces` / `edges` / `volume mm³` / `area mm²`) | Active Volume (`!suppressed`) | Visible Volume (`!suppressed && !hidden`) | BOM (`observe.bom`) |
| --- | --- | --- | --- | --- | --- |
| [`nema17_bracket.cadio`](../examples/benchmarks/nema17_bracket.cadio) | `b9a89da660d0a2f5989609e315eb5d5ac31b04451101b56154e5e3c4469b13d5` | `6` / `32` / `60` / `28697.8861` / `12982.3961` | `28768.5720` | `28697.8861` | `M3x10 Mounting Bolt` × `4` |
| [`flanged_coupling.cadio`](../examples/benchmarks/flanged_coupling.cadio) | `345d3ead4a4db8886271dd6b586aa807cf89bf9e6471a764d27125cd16eef7d2` | `7` / `23` / `23` / `56609.7979` / `17816.6781` | `72613.4636` | `56609.7979` | `Drive Shaft Ø19.9` × `1`, `M6x16 Flange Bolt` × `4` |
| [`enclosure_shell.cadio`](../examples/benchmarks/enclosure_shell.cadio) | `6ee66c63211edd92381242a04958d3cf5d3cbe22ff6456b079b2e1f99ecf7f63` | `6` / `50` / `118` / `59051.7770` / `46823.8637` | `78846.3186` | `59051.7770` | `Enclosure Lid` × `1`, `PCB Standoff M3` × `4` |

---

## 1. NEMA-17 Mounting Bracket (`nema17_bracket.cadio`)

**Assembly structure & constraints:**
- **`f1` (`L-Bracket Frame`)**: `doc.create_profile` (`xy`, `below: 21.15`, `above: 21.15` → `42.3 mm` width) driven by 11 Wave 13 `doc.set_constraints` rules (`fixed` at `(0, 0)`, `horizontal` ×2, `vertical`, `parallel`, `perpendicular` ×2, `distance` ×4 solving the L-section to `42.3 mm` foot × `48.3 mm` vertical flange × `6.0 mm` wall), plus `doc.fillet` (`radius: 1.5 mm` on the 5 convex corners).
  - Measured: `faces: 13`, `edges: 33`, `volume: 21369.3564 mm³`, `area: 8538.9666 mm²`.
- **`f2` (`NEMA-17 Pilot Faceplate`)**: `doc.create_body` (`42.3 × 42.3 × 5.0 mm`) + `doc.cut_hole` (`radius: 11.0 mm` → Ø22.0 mm NEMA-17 pilot bore) + `doc.place` (`x: -2.5, y: 27.15, z: 0.0, roll: 90.0`).
  - Measured: `faces: 7`, `edges: 15`, `volume: 7045.7864 mm³`, `area: 4009.8898 mm²`.
- **`f3` (`M3x10 Mounting Bolt`, hidden) + `f4..f7` (occurrences)**: `doc.create_cylinder` (`radius: 1.5 mm`, `height: 10.0 mm`) + `doc.set_hidden` + 4 × `doc.occurrence` on the standard `31.0 mm × 31.0 mm` NEMA-17 pattern (`y = 27.15 ± 15.5`, `z = ±15.5`, `x = -0.5`, `roll: 90.0`).
  - Measured per bolt: `faces: 3`, `edges: 3`, `volume: 70.6858 mm³`, `area: 108.3849 mm²` (BOM total: `282.7433 mm³`).

**STEP / STL export metrics (verified in `mechanical_benchmarks`):**
- `f1`: STEP `13` faces (`34145` B, `ISO-10303-21;` round-trip verified); STL `2584` triangles (`655428` B ASCII, `129284` B binary, closed mesh).
- `f2`: STEP `7` faces (`14669` B, `ISO-10303-21;` round-trip verified); STL `2064` triangles (`492201` B ASCII, `103284` B binary, closed mesh).

**Parametric edit plan (`--base`):**
- `doc.set_constraints` on `f1` extending base foot `Distance(0, 1)` from `42.3 mm` to `55.0 mm`:
  - `diff.changed` emits `f1.constraints`, `f1.points`, `f1.width`.
  - Updated `f1` volume (`cadio run --base` and `doc.apply_patch`): `24592.6164 mm³` (`+3223.2600 mm³`).

---

## 2. Flanged Shaft Coupling (`flanged_coupling.cadio`)

**Assembly structure & parameters:**
- **`f1` (`Coupling Flange`)**: `doc.revolve` (`inner: 10.0`, `outer: 32.0`, `top: 28.0`, `height: 10.0`, `axis: "z"`, `angle: 360.0`) — Ø64 mm tapered to Ø56 mm flange with Ø20.0 mm bore.
  - Measured: `faces: 4`, `edges: 4`, `volume: 25174.6291 mm³`, `area: 7710.1588 mm²`.
- **`f2` (`Hub Collar`)**: `doc.revolve` (`inner: 10.0`, `outer: 18.0`, `top: 18.0`, `height: 20.0`, `axis: "z"`, `angle: 360.0`) + `doc.place` (`z: 10.0`) — coaxial Ø36 mm hub with Ø20.0 mm bore.
  - Measured: `faces: 4`, `edges: 4`, `volume: 14074.3351 mm³`, `area: 4926.0173 mm²`.
- **`f3` (`Drive Shaft Ø19.9`, hidden) + `f4` (occurrence)**: `doc.create_cylinder` (`radius: 9.95`, `height: 50.0`) + `doc.occurrence` (`z: 15.0`, `quantity: 1`).
  - Measured: `faces: 3`, `edges: 3`, `volume: 15551.2763 mm³`, `area: 3747.9357 mm²`.
- **`f5` (`M6x16 Flange Bolt`, hidden) + `f6..f9` (occurrences)**: `doc.create_cylinder` (`radius: 3.0`, `height: 16.0`) + 4 × `doc.occurrence` on Ø48.0 mm bolt circle (`(±24.0, 0.0, 5.0)`, `(0.0, ±24.0, 5.0)`).
  - Measured per bolt: `faces: 3`, `edges: 3`, `volume: 452.3893 mm³`, `area: 358.1416 mm²` (BOM total: `1809.5574 mm³`).
- **`f10` (`fit f1 ↔ f4`)**: `doc.fit` (`a: "f1"`, `b: "f4"`, `declared: 0.05`, `tolerance: 0.01`).

**STEP / STL export metrics (verified in `mechanical_benchmarks`):**
- `f1`: STEP `4` faces (`6379` B, `ISO-10303-21;` round-trip verified); STL `4096` triangles (`1015678` B ASCII, `204884` B binary, closed mesh).
- `f2`: STEP `4` faces (`6363` B, `ISO-10303-21;` round-trip verified); STL `4096` triangles (`996856` B ASCII, `204884` B binary, closed mesh).

**Parametric edit plan (`--base`):**
- `doc.set_params` on `f1` widening `outer` (`32.0 → 36.0`) and `top` (`28.0 → 32.0`):
  - `diff.changed` emits `f1.outer` (`32.0 → 36.0`) and `f1.top` (`28.0 → 32.0`).
  - Updated `f1` volume (`cadio run --base` and `doc.apply_patch`): `33217.1063 mm³` (`+8042.4772 mm³`).

---

## 3. Parametric Electronics Enclosure (`enclosure_shell.cadio`)

**Assembly structure & constraints:**
- **`f1` (`Enclosure Blank`, suppressed) → `f2` (`f1 shelled`)**: `doc.create_profile` (`100.0 × 65.0 × 30.0 mm`, `below: 15.0`, `above: 15.0`) + 7 Wave 13 `doc.set_constraints` (`fixed` at `(-50.0, -32.5)`, `horizontal` ×2, `vertical` ×2, `distance` ×2), hollowed by `doc.shell` (`wall: 2.5 mm`, `open: "top"`).
  - Measured `f1` (suppressed): `faces: 6`, `edges: 12`, `volume: 195000.0000 mm³`, `area: 22900.0000 mm²`, `constraints: 7`.
  - Measured `f2` (active shell): `faces: 12`, `edges: 34`, `volume: 38250.0000 mm³`, `area: 31425.0000 mm²`.
- **`f3` (`Enclosure Lid`, hidden) + `f4` (occurrence)**: `doc.create_profile` (`100.0 × 65.0 × 3.0 mm`) + 7 `doc.set_constraints` + `doc.fillet` (`radius: 4.0 mm`) + `doc.occurrence` (`z: 16.5`, `quantity: 1`).
  - Measured: `faces: 10`, `edges: 24`, `volume: 19458.7964 mm³`, `area: 13941.9292 mm²`.
- **`f5` (`PCB Standoff M3`, hidden) + `f6..f9` (occurrences)**: `doc.create_body` (`8.0 × 8.0 × 6.0 mm`) + `doc.cut_hole` (`radius: 1.6 mm`) + 4 × `doc.occurrence` on `80.0 × 45.0 mm` inner mounting pattern (`(±40.0, ±22.5, -9.5)`).
  - Measured per standoff: `faces: 7`, `edges: 15`, `volume: 335.7451 mm³`, `area: 364.2336 mm²` (BOM total: `1342.9805 mm³`).

**STEP / STL export metrics (verified in `mechanical_benchmarks`):**
- `f2`: STEP `12` faces (`32894` B, `ISO-10303-21;` round-trip verified); STL `44` triangles (`8328` B ASCII, `2284` B binary, closed mesh).
- `f3`: STEP `10` faces (`24514` B, `ISO-10303-21;` round-trip verified); STL `2060` triangles (`516713` B ASCII, `103084` B binary, closed mesh).
- `f5`: STEP `7` faces (`14490` B, `ISO-10303-21;` round-trip verified); STL `2064` triangles (`476904` B ASCII, `103284` B binary, closed mesh).

**Parametric edit plan (`--base`):**
- Resizes `f1` and `f3` from `100.0 × 65.0 mm` to `110.0 × 70.0 mm` via `doc.set_constraints`, suppresses `f2`, and re-shells `f1` at `wall: 3.0 mm` (`doc.shell` → `f10`):
  - `diff.added`: `["f10"]`; `diff.changed` emits `f1`, `f2.suppressed`, and `f3` updates.
  - Updated `f10` shell volume: `51288.0000 mm³`; refreshed `f4` lid occurrence volume: `23058.7964 mm³`.

---

## Reproduction Commands

Run any benchmark standalone (headless replay + `observe.document` + `diff` from empty):

```bash
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/benchmarks/nema17_bracket.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/benchmarks/flanged_coupling.cadio
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run examples/benchmarks/enclosure_shell.cadio
```

Run a parametric edit plan against a saved benchmark to obtain `diff` and canonical `patch`:

```bash
cat > /tmp/edit_coupling.json <<'JSON'
{
  "steps": [
    { "id": "doc.set_params", "params": { "id": "f1", "params": { "outer": 36.0, "top": 32.0 } } }
  ]
}
JSON
CADIO_DATA_HOME=$(mktemp -d) cargo run -q -p cadio-app --offline --locked -- run /tmp/edit_coupling.json --base examples/benchmarks/flanged_coupling.cadio
```

Run the full automated benchmark verification suite (including STEP/STL exports, the five Stage 1 graduation benchmarks, and `doc.apply_patch` verification inside isolated `TempDir`s):

```bash
CADIO_DATA_HOME=$(mktemp -d) cargo test -p cadio-app --test benchmarks --offline --locked -- --test-threads=1
```

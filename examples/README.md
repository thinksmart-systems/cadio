# Cadio Examples

Cadio stores engineering models as deterministic `# cadio-document 2` Document Programs: human-readable, diffable command histories that replay into identical pure-Rust B-Rep geometry in the desktop workbench (`just ui`), CLI (`cadio run`), Unix socket (`cadio agent`), and MCP (`cadio mcp`).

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

## Manufacturable Mechanical Assembly Benchmarks (`examples/benchmarks/`)

Three larger mechanical assembly benchmarks live under [`examples/benchmarks/`](benchmarks/) and are verified by `crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` and documented in [docs/benchmarks.md](../docs/benchmarks.md):

- [`benchmarks/nema17_bracket.cadio`](benchmarks/nema17_bracket.cadio)
- [`benchmarks/flanged_coupling.cadio`](benchmarks/flanged_coupling.cadio)
- [`benchmarks/enclosure_shell.cadio`](benchmarks/enclosure_shell.cadio)

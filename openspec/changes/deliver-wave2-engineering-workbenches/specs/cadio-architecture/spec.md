## ADDED Requirements

### Requirement: Wave 2A workbenches preserve pure-Rust crate layering, wasm32 compilation, and GPU isolation

Wave 2A tracks SHALL preserve `docs/architecture.md` crate ownership: neutral schemas in `cadio-model`, exact algorithms (`thread`, `gear`, `sheet_metal`, `hlr`, `curvature_comb`) in `cadio-kernel`, DXF/SVG/PDF codecs in `cadio-exchange`, plugin-free `standard` and `sheet_metal` DSL in `cadio-design`, and `wgpu`/NSH rendering exclusively in `cadio-app`. Core crates SHALL stay `wasm32`-clean (`just wasm-check`), `unsafe`-free, `BTreeMap`/`BTreeSet`-only, and `<= 1,500` lines per file.

#### Scenario: All Wave 2A crates pass workspace architecture, layering, determinism, size, and wasm32 gates

- **WHEN** `just arch-check`, `just ui-layering`, `just deterministic-collections`, `just source-size`, `just test-layout`, and `just wasm-check` run after all four Wave 2A tracks land
- **THEN** every gate exits with status `0` and zero warnings or violations

#### Scenario: Core crate GPU leakage, non-deterministic maps, or file-size overrun is rejected by static gates

- **WHEN** a Wave 2A change introduces `wgpu` or host-windowing imports outside `cadio-app`, `HashMap`/`HashSet` in crate `src/`, host-only `std::fs` calls without feature gating in `cadio-model`/`cadio-kernel`/`cadio-design`, or a Rust file exceeding `1,500` lines
- **THEN** the corresponding static gate (`ui-layering`, `deterministic-collections`, `wasm-check`, or `source-size`) fails immediately before merge

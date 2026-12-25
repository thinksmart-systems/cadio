## ADDED Requirements

### Requirement: Wave 3A–3C tracks preserve crate layering, K0 determinism, wasm32 compatibility, GPU isolation, and source-size ratchets

Wave 3A–3C tracks SHALL preserve `docs/architecture.md` crate ownership (neutral schemas in `cadio-model`, solvers/TNP in `cadio-kernel`, host-neutral instancing/LOD in `cadio-viewer`, DSL in `cadio-design`, GPU/UI in `cadio-app`). Crate `src/` SHALL stay `BTreeMap`/`BTreeSet`-only, `unsafe`-free, `wasm32`-clean (`just wasm-check`), `<= 1,500` lines per file, and inside 6 app test suites.

#### Scenario: All Wave 3A–3C static, architecture, wasm32, and layout gates pass cleanly

- **WHEN** `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, and `just spec-check` run after Tracks 3A, 3B, and 3C land
- **THEN** every gate exits with status `0` and zero violations

#### Scenario: GPU leakage into cadio-viewer, non-deterministic maps, or file-size overruns fail static gates

- **WHEN** any Wave 3A–3C change introduces `wgpu` or NSH imports outside `cadio-app`, adds `HashMap`/`HashSet` in crate `src/`, introduces non-`wasm32` dependencies into `cadio-model`/`cadio-kernel`/`cadio-design`, adds a stray top-level test file under `crates/cadio-app/tests/`, or grows a Rust file past `1,500` lines
- **THEN** the corresponding static gate (`ui-layering`, `arch-check`, `deterministic-collections`, `wasm-check`, `test-layout`, or `source-size`) fails immediately before merge

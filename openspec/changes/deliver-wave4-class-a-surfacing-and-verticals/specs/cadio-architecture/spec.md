## ADDED Requirements

### Requirement: Wave 4A–4B tracks preserve crate layering, K0 determinism, wasm32 compatibility, zero unsafe, hot-file protection, and clean provenance

Tracks 4A and 4B SHALL preserve `docs/architecture.md` crate boundaries (schemas in `cadio-model`, algorithms in `cadio-kernel`, DSL in `cadio-design`, host UX in `cadio-app`) with zero new dependencies, zero `unsafe`, `BTreeMap`/`BTreeSet`-only `src/`, `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line files (`just source-size`), 6 app test suites, and clean `docs/provenance.md` authorship.

#### Scenario: All Wave 4A–4B static, architecture, wasm32, governance, and spec gates pass cleanly

- **WHEN** `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just governance-test`, and `just spec-check` run after Tracks 4A and 4B land
- **THEN** every gate exits with status `0` and zero warnings or violations

#### Scenario: Crate layering violations, non-deterministic collections, unsafe blocks, or hot-file growth past 1,500 lines fail gates immediately

- **WHEN** any Track 4A or 4B edit introduces windowing/GPU imports outside `cadio-app`, adds `HashMap`/`HashSet` or `unsafe` in crate `src/`, breaks `wasm32` compilation on `cadio-model`/`cadio-kernel`/`cadio-design`, adds a stray top-level test under `crates/cadio-app/tests/`, or grows any Rust file (including protected hotspots such as `session/mod.rs` at 1,499 lines or `document.rs` at 1,478 lines) beyond `1,500` lines
- **THEN** the corresponding static or build gate (`ui-layering`, `arch-check`, `deterministic-collections`, `clippy`, `wasm-check`, `test-layout`, or `source-size`) rejects the change before merge

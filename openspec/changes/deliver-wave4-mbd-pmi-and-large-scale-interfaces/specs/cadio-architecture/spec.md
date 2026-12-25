## ADDED Requirements

### Requirement: Wave 4C–4D tracks preserve crate layering, zero-dependency cadio-viewer, zero unsafe/mmap, zero external BLAS, K0 determinism, wasm32 core compatibility, and source-size ratchets

Tracks 4C and 4D SHALL preserve `docs/architecture.md` crate boundaries (keeping `cadio-viewer` zero-dependency and GPU confined to `cadio-app`), zero `unsafe`/`mmap`, zero external BLAS, `BTreeMap`/`BTreeSet`-only `src/`, `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line files (`just source-size`), 6 app test suites, and clean `docs/provenance.md` authorship.

#### Scenario: All Wave 4C–4D static, architecture, wasm32, governance, and spec gates pass cleanly

- **WHEN** `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just governance-test`, and `just spec-check` run after Tracks 4C and 4D land
- **THEN** every gate exits with status `0` and zero warnings or violations

#### Scenario: Dependency creep on cadio-viewer, unsafe/mmap usage, non-deterministic collections, or hot-file overruns fail gates immediately

- **WHEN** any Track 4C or 4D edit adds a workspace or third-party dependency to `cadio-viewer`, introduces `unsafe` or `mmap`, adds `HashMap`/`HashSet` in crate `src/`, breaks `wasm32` compilation on `cadio-model`/`cadio-kernel`/`cadio-design`, adds a stray top-level test file under `crates/cadio-app/tests/`, or grows any Rust file (including protected hotspots such as `step_transfer.rs` at 1,500 lines, `session/mod.rs` at 1,499 lines, `rebuild_cache.rs` at 1,496 lines, or `step/assembly.rs` at 1,451 lines) past `1,500` lines
- **THEN** the corresponding static or build gate (`arch-check`, `deny`, `ui-layering`, `clippy`, `deterministic-collections`, `wasm-check`, `test-layout`, or `source-size`) rejects the change before merge

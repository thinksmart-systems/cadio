## ADDED Requirements

### Requirement: Wave 2B kernel consolidation enforces single-assembler Booleans, R5 source-size health, and wasm32 compatibility

Wave 2B SHALL maintain `cadio-kernel::fuse` as the sole solid Boolean assembler (`#143`, `zone.rs` removed), keep every Rust file `<= 1,500` lines (`just source-size`) across cohesive non-overlapping submodules (`fuse/nbody/`, `ssi/nurbs_pair.rs`, `face_split/nurbs_trim.rs`, `blend/face_pair/`, `blend/setback/`, `loft/laws.rs`), preserve `BTreeMap`/`BTreeSet` K0 determinism and `unsafe_code = "deny"`, and pass `just wasm-check`.

#### Scenario: All Wave 2B kernel modules pass static, ratchet, wasm32, and kernel-eval gates

- **WHEN** `just arch-check`, `just source-size`, `just deterministic-collections`, `just ui-layering`, `just wasm-check`, and `just kernel-eval` run after Tracks 2B-1, 2B-2, and 2B-3 land
- **THEN** every gate passes with zero errors, zero files exceed `1,500` lines, and `crates/cadio-kernel/src/zone.rs` no longer exists

#### Scenario: Re-introducing a fallback Boolean assembler, non-deterministic map, or oversized file fails workspace gates

- **WHEN** a change adds `HashMap`/`HashSet` or `unsafe` in `cadio-kernel/src/`, breaks `wasm32-unknown-unknown` feature gating, or grows a kernel file past `1,500` lines
- **THEN** the workspace static gates (`deterministic-collections`, `wasm-check`, `source-size`, `clippy`) reject the change before merge

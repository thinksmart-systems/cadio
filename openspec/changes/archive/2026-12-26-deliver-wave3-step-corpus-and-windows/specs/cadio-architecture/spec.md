## ADDED Requirements

### Requirement: Wave 3D–3E preserves provenance policy, core-crate platform isolation, zero unsafe, and source-size ratchets

Track 3D fixtures and generators SHALL obey `docs/provenance.md` (zero unlicensed third-party CAD models in Git). Track 3E SHALL confine `nsh-platform-windows` strictly to `crates/cadio-app/Cargo.toml` and forbid it in core crates via `scripts/check-rust-architecture.sh`. Both tracks SHALL preserve zero `unsafe`, `BTreeMap`/`BTreeSet` only, `just deny`, `just wasm-check`, and `<= 1,500` lines per `.rs` file.

#### Scenario: Architecture, dependency audit, layering, determinism, size, and wasm32 gates pass after Tracks 3D and 3E

- **WHEN** `just arch-check`, `just deny`, `just ui-layering`, `just deterministic-collections`, `just source-size`, `just test-layout`, `just wasm-check`, and `just spec-check` run with `nsh-platform-windows = "=0.10.1"` locked in `Cargo.lock` and all Track 3D/3E code present
- **THEN** every gate exits with status `0`, zero core crates depend directly or transitively on `nsh-platform-windows` or any GPU/windowing crate, and zero `unsafe` blocks exist in the Windows IPC or host layers

#### Scenario: Core-crate Windows dependency leakage, unsafe IPC, or repository-local synthetic STEP writes fail gates

- **WHEN** a change adds `nsh-platform-windows` to any core crate, introduces `unsafe` in `agent/transport.rs`, grows `step/assembly.rs`, `step/part21_shells.rs`, or `blend/stitch.rs` past `1,500` lines, or attempts to write generated dirty-STEP corpus files inside the repository root
- **THEN** `just arch-check`, Rust's `unsafe_code = "deny"` lint, `just source-size`, or `ensure_synthetic_outside_repo` rejects the change immediately

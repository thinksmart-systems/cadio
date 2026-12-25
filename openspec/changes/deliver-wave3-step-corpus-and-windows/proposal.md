# Proposal: Wave 3D–3E — 100+ Dirty-STEP Regression Corpus, Curved Imported-Body Secondary-Edit Closure, and Windows Native Desktop & Distribution

## Why

Cadio's verified baseline (`origin/main`, `93599a2`) handles clean STEP AP214/AP242 round-trips across ~50 synthetic cases and ships signed native desktop builds for macOS (Apple Silicon) and Linux (x86-64). Two remaining Stage 2–3 adoption blockers prevent mainstream mechanical engineering deployment:

1. **Industrial Dirty-STEP Resilience & Curved Imported-Body Secondary Edits (Track 3D / `R3`)**: Third-party CAD STEP exports frequently contain dirty topology and underrepresented ISO 10303-21 idioms: sliver faces, unsewn open shells with micro-gaps, inverted face/shell orientations, missing or divergent `PCURVE`s, degenerate poles, split periodic seams, imperial/mixed `CONVERSION_BASED_UNIT` scaling, and `TRIMMED_CURVE` / `COMPOSITE_CURVE` / `SURFACE_CURVE` / offset basis curves (`crates/cadio-exchange/src/step/part21_geom.rs` still refuses `TRIMMED_CURVE` surface generators and several composite/surface curve combinations with `StepError::Unsupported`). In addition, secondary edge fillets on curved imported STEP bodies remain open on two pinned regression targets: `fixtures/exchange/bored-bspline-cap.step` (holed-trim fillet loop) and `single_solid.step` (imported-body fillet closure). Closing `R3` requires scaling clean-provenance regression coverage to **100+ dirty-STEP cases**, closing these basis-curve and curved-fillet gaps, gating healing via Check -> Clean diagnostics, and proving zero false passes via independent Open CASCADE STEP readback.
2. **Windows Native Desktop Host & Zero-Interpreter Distribution (Track 3E)**: Mainstream mechanical engineering workstations predominantly run Windows x86-64. Today `crates/cadio-app/Cargo.toml` wires only `nsh-platform-macos` and `nsh-platform-linux`, local agent IPC (`crates/cadio-app/src/agent/{channel.rs,ap_server.rs}` and `shell_nsh/{agent.rs,alan_bar.rs}`) hard-codes `std::os::unix::net::{UnixListener, UnixStream}`, tests assume `std::os::unix::fs::symlink`, native packaging covers only `package-macos.py` / `package-linux.py` / `install.sh`, and CI runs only `macos-latest` and `ubuntu-24.04`. Bringing Windows to first-class parity — with `nsh-platform-windows = "=0.10.1"`, pure-safe-Rust cross-platform IPC (zero `unsafe`), `docs/native-distribution.md` v1 packaging (`package-windows.py` + `install.ps1` + native `cadio-installer.exe`), and `windows-latest` CI qualification — closes Cadio's primary platform adoption gap without leaking platform dependencies into any core crate.

## What Changes

This change delivers two orthogonal, parallelizable Wave 3 tracks across `cadio-exchange`, `cadio-kernel`, `cadio-app`, `tools/cadio-installer`, `scripts/`, and `.github/workflows/`:

- **Track 3D — 100+ External Dirty-STEP Regression Corpus & Curved Imported-Body Secondary-Edit Closure (`R3`, `cadio-exchange` + `cadio-kernel`)**:
  - Build a clean-provenance (`docs/provenance.md`), deterministic **100+ dirty-STEP regression corpus** (`>= 105` cases across `step_corpus_bench` and offline integration suites) spanning all 10 industrial AP214/AP242 defect & entity classes:
    1. Sliver faces & micro-edges,
    2. Unsewn open shells with controlled gap tolerances,
    3. Inverted face and shell orientations,
    4. Missing and divergent `PCURVE`s,
    5. Degenerate poles (sphere, cone, torus, revolution),
    6. Split periodic seams (cylinder, cone, torus, periodic B-spline),
    7. Imperial (`INCH`, `FOOT`) and mixed (`CONVERSION_BASED_UNIT`, `SI_UNIT` cm/m/mm) unit scaling,
    8. `TRIMMED_CURVE`, `COMPOSITE_CURVE`, `OFFSET_CURVE_3D`/`OFFSET_SURFACE`, and `SURFACE_CURVE` basis curves,
    9. Rational NURBS (`RATIONAL_B_SPLINE_SURFACE`), torus, revolution, and linear-extrusion surfaces,
    10. Nested multi-level assemblies (`NEXT_ASSEMBLY_USAGE_OCCURRENCE` + `ITEM_DEFINED_TRANSFORMATION` + colors/names).
  - Close remaining `StepError::Unsupported` basis curves (`TRIMMED_CURVE`, `COMPOSITE_CURVE`, `SURFACE_CURVE`, and `CONVERSION_BASED_UNIT` scaling across bodies, curves, surfaces, and assembly transforms) in dedicated `cadio-exchange/src/step/{basis_curves.rs,units.rs}` submodules while keeping truly out-of-closure entities explicitly refused by name.
  - Close secondary edge fillets on imported curved STEP fixtures (`fixtures/exchange/bored-bspline-cap.step` holed-trim fillet loop and `single_solid.step` imported-body fillet closure) via `cadio-kernel/src/blend/imported_fillet.rs` and `cadio-kernel/src/heal/pcurve_repair.rs`.
  - Gate the dirty-STEP corpus and secondary-edit re-exports with explicit **Check -> Clean healing diagnostics** (`HealOptions::industrial()`, pre/post defect counts) and **independent Open CASCADE STEP readback** (`scripts/check-step-transfer.sh`) verifying closed manifold readback, volume agreement, and zero false passes.

- **Track 3E — Windows Native Desktop Host & Distribution (`cadio-app` + `tools/cadio-installer` + `scripts/` + `.github/workflows/`)**:
  - Wire `nsh-platform-windows = "=0.10.1"` (`default-features = false, features = ["shader", "svg"], optional = true`) under `[target.'cfg(target_os = "windows")'.dependencies]` in `crates/cadio-app/Cargo.toml` and include `dep:nsh-platform-windows` in feature `nsh`; update `Cargo.lock`, enforce `nsh-platform-windows` confinement to `cadio-app` in `scripts/check-rust-architecture.sh` (keeping `scripts/rust-dependency-baseline.txt`, `just deny`, `just arch-check`, and `just ui-layering` green).
  - Implement a pure-safe-Rust (`unsafe_code = "deny"`, zero `unsafe`) cross-platform local IPC transport abstraction (`crates/cadio-app/src/agent/transport.rs`) used by `agent/{channel.rs,ap_server.rs,host.rs}` and `shell_nsh/{agent.rs,alan_bar.rs}`: Unix domain sockets (`0600`) on Unix, and authenticated `127.0.0.1` ephemeral-port loopback TCP with per-session cryptographic bearer token and symlink/reparse-point refusal on Windows.
  - Add Windows NSH host startup (`crates/cadio-app/src/shell_nsh/windows.rs`) and Windows-safe test gating (`#[cfg(unix)]` for Unix symlink/mode-bit assertions paired with native Windows security & transport tests).
  - Implement Windows native distribution packaging following `docs/native-distribution.md` v1: `scripts/package-windows.py` (`x86_64-pc-windows-msvc` `.zip` + lowercase 64-digit SHA-256 + `latest.json`/`beta.json` + `checksums.txt`), `tools/cadio-installer/src/windows.rs`, `scripts/install.ps1` (zero Python/Node/jq/Cargo/package-manager probes on end-user machines), and disposable-home verification tests (`scripts/tests/test_windows_installer.py`) with interpreter traps and failure-injection rollback.
  - Add a `windows-latest` CI qualification workflow in `.github/workflows/` exercising native production dependency graph verification, workspace/app tests, local IPC agent round-trip, and Windows packaging + disposable-home installer verification.

### Long-Term Target vs. This Deliverable

- **Long-term target**: Scaling external STEP verification to 1,000+ third-party assemblies with full AP242 semantic GD&T/MBD/PMI authoring and signed/Authenticode-timestamped Windows MSIX/EXE automatic desktop updates across `x86_64` and `aarch64` Windows.
- **This change's deliverable**: Deterministic clean-provenance 100+ dirty-STEP regression corpus, `TRIMMED_CURVE` / `COMPOSITE_CURVE` / `SURFACE_CURVE` / `CONVERSION_BASED_UNIT` closures, `bored-bspline-cap.step` & `single_solid.step` curved fillet closures gated by Check -> Clean healing and Open CASCADE readback, plus first-class `x86_64-pc-windows-msvc` native desktop bring-up (`nsh-platform-windows = "=0.10.1"`), zero-`unsafe` cross-platform local IPC, `docs/native-distribution.md` v1 packaging (`package-windows.py` + `install.ps1` + native `cadio-installer.exe`), and `windows-latest` CI qualification. Windows Authenticode code-signing key provisioning, Windows ARM64 packaging, and full AP242 semantic GD&T/PMI authoring remain outside this change and follow separate release/security policies.

## Capabilities

### New Capabilities

None — this change extends Cadio's existing core specifications with scoped Wave 3D–3E requirements.

### Modified Capabilities

- `cad-kernel`: Add requirements for curved imported-body secondary edge fillet closure (`bored-bspline-cap.step` holed-trim loop and `single_solid.step`) and Check -> Clean healing diagnostics (`HealOptions::industrial()`, `pcurve_repair`) over dirty imported B-Rep shells.
- `document-program`: Add requirements for the clean-provenance 100+ dirty-STEP regression corpus, `TRIMMED_CURVE` / `COMPOSITE_CURVE` / `SURFACE_CURVE` / `CONVERSION_BASED_UNIT` closures, healing diagnostic reports, and independent Open CASCADE STEP readback gating.
- `agent-surface`: Add requirements for the pure-safe-Rust cross-platform local IPC transport abstraction (Unix domain socket on Unix, authenticated `127.0.0.1` loopback TCP with zero `unsafe` on Windows) preserving same-user opt-in security, token enforcement, and path confinement.
- `cad-desktop-shell`: Add requirements for Windows native desktop host integration (`nsh-platform-windows = "=0.10.1"`), Windows-safe test execution, `docs/native-distribution.md` v1 Windows packaging (`package-windows.py`, `install.ps1`, native `cadio-installer.exe`, disposable-home interpreter-trap tests), and `windows-latest` CI qualification.
- `cadio-architecture`: Add provenance compliance (`docs/provenance.md` for all dirty-STEP cases), strict Windows platform dependency confinement to `cadio-app` (`just arch-check`, `just deny`, `just ui-layering`), zero `unsafe`, `wasm32` core compatibility (`just wasm-check`), and `<= 1,500`-line source-size ratchet invariants.

## Impact

- **Affected specs**:
  - `openspec/specs/cad-kernel/spec.md`
  - `openspec/specs/document-program/spec.md`
  - `openspec/specs/agent-surface/spec.md`
  - `openspec/specs/cad-desktop-shell/spec.md`
  - `openspec/specs/cadio-architecture/spec.md`
- **Affected crates & non-overlapping track ownership**:
  - **Track 3D**: `crates/cadio-exchange/src/step/{basis_curves.rs,units.rs}`, `crates/cadio-kernel/src/heal/pcurve_repair.rs`, `crates/cadio-kernel/src/blend/imported_fillet.rs`, `crates/cadio-exchange/examples/step_corpus_bench/dirty_corpus.rs`, `crates/cadio-exchange/tests/step_interop_corpus/dirty_corpus_100.rs`, `crates/cadio-kernel/tests/imported_step_fillet.rs`, `fixtures/exchange/README.md`.
  - **Track 3E**: `crates/cadio-app/Cargo.toml`, `Cargo.lock`, `scripts/check-rust-architecture.sh`, `crates/cadio-app/src/agent/transport.rs`, `crates/cadio-app/src/shell_nsh/windows.rs`, `tools/cadio-installer/src/windows.rs`, `scripts/package-windows.py`, `scripts/install.ps1`, `scripts/tests/test_windows_installer.py`, `.github/workflows/native-desktop.yml` (and/or `.github/workflows/windows-native.yml`, `.github/workflows/_release-build.yml`).
- **Dependencies & provenance**: Adds `nsh-platform-windows = "=0.10.1"` exclusively under `[target.'cfg(target_os = "windows")'.dependencies]` in `crates/cadio-app/Cargo.toml` (audited by `just deny` and `just arch-check`); zero new third-party dependencies in any core crate; pure safe Rust (`unsafe_code = "deny"`); deterministic `BTreeMap`/`BTreeSet` collections only; all Rust files `<= 1,500` lines; 100% clean provenance under `docs/provenance.md` (zero unlicensed third-party STEP payloads committed to Git).

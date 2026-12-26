# Design: Wave 3D–3E — 100+ Dirty-STEP Regression Corpus, Curved Imported-Body Secondary-Edit Closure, and Windows Native Desktop & Distribution

## Context

See `proposal.md` for motivation and scope. Wave 3D–3E builds directly on `origin/main` (`93599a2`) while strictly upholding:
- `docs/architecture.md` crate layering (zero windowing/GPU/platform crates outside `cadio-app`, verified by `just arch-check` and `just ui-layering`).
- `docs/provenance.md` independent authorship (no unlicensed third-party CAD files in Git; all dirty-STEP corpus files are self-authored deterministic generators or Apache-2.0-compatible fixtures with recorded provenance in `fixtures/exchange/README.md`).
- `docs/native-distribution.md` v1 release contract (zero Python/Node/jq/Cargo/package-manager probes on end-user machines, `schema_version: 1` `latest.json`/`beta.json`, SHA-256 verification before activation, disposable-home tests with interpreter traps and failure-injection rollback).
- Workspace invariants: `unsafe_code = "deny"` (zero `unsafe`), `BTreeMap`/`BTreeSet` only in crate `src/` (`just deterministic-collections`), `<= 1,500` lines per `.rs` file (`just source-size`), `just wasm-check` green for `cadio-model`/`cadio-kernel`/`cadio-design`, `just deny` green, and 6-suite `crates/cadio-app/tests/` layout (`just test-layout`).

### Observed Baseline Seams & Source-Size Hotspots (`93599a2`)

| File | Current Lines | Relevance / Guardrail |
| --- | ---: | --- |
| `crates/cadio-exchange/src/step/assembly.rs` | 1,451 | HOT (`<= 1,500`): keep edits minimal; put unit scaling and basis-curve helpers in dedicated files |
| `crates/cadio-exchange/src/step/part21_shells.rs` | 1,424 | HOT: keep edits minimal; delegate basis curves & healing hooks to submodules |
| `crates/cadio-kernel/src/blend/stitch.rs` | 1,404 | HOT: place imported curved-face holed-trim fillet logic in `blend/imported_fillet.rs` |
| `crates/cadio-exchange/src/step/syntax.rs` | 1,285 | Part-21 parser syntax helpers |
| `crates/cadio-exchange/src/step/part21_parse.rs` | 1,243 | Entity table parsing (`TRIMMED_CURVE`, `COMPOSITE_CURVE`, `SURFACE_CURVE`, `CONVERSION_BASED_UNIT`) |
| `crates/cadio-exchange/src/step/part21_geom.rs` | 1,106 | Currently refuses `CurveEntity::Trimmed` as surface generator at line 206; delegate new curve conversions to `basis_curves.rs` |
| `crates/cadio-exchange/examples/step_corpus_bench/synth_corpus.rs` | 735 | Generates ~50 clean synthetic STEP cases; add dirty-STEP 100+ generator in `dirty_corpus.rs` |
| `crates/cadio-app/src/agent/channel.rs` | 402 | Hard-codes `UnixListener`/`UnixStream` + `std::os::unix::fs`; refactor transport through `agent/transport.rs` |
| `crates/cadio-app/src/agent/ap_server.rs` | 414 | Hard-codes `UnixListener`/`UnixStream`; refactor transport through `agent/transport.rs` |
| `crates/cadio-app/src/shell_nsh/mod.rs` | 338 | Dispatches `#[cfg(target_os = "linux")]` and `#[cfg(target_os = "macos")]`; add `#[cfg(target_os = "windows")] mod windows;` |
| `crates/cadio-app/src/shell_nsh/linux.rs` | 144 | Reference template for `shell_nsh/windows.rs` |
| `tools/cadio-installer/src/main.rs` | 300 | Has `macos.rs` and `linux.rs` plus `std::os::unix::fs::PermissionsExt`; add `windows.rs` and cfg-gate Unix mode bits |

## Parallel Non-Overlapping Module Ownership

Tracks 3D and 3E own strictly disjoint files from each other AND from Change 1 Tracks 3A, 3B, and 3C so all Wave 3 workers can run in parallel cleanly:

| Track | Owned New / Primary Modules (Exclusive Ownership) | Minimal Shared Wiring Hooks (Additive, <= 20 lines each) | Verification Suites & Workflows |
| --- | --- | --- | --- |
| **3D: 100+ Dirty-STEP Corpus & Curved Imported Fillet Closure (`R3`)** | `crates/cadio-exchange/src/step/{basis_curves.rs,units.rs}`, `crates/cadio-kernel/src/heal/pcurve_repair.rs`, `crates/cadio-kernel/src/blend/imported_fillet.rs`, `crates/cadio-exchange/examples/step_corpus_bench/dirty_corpus.rs`, `crates/cadio-exchange/tests/step_interop_corpus/dirty_corpus_100.rs`, `crates/cadio-kernel/tests/imported_step_fillet.rs`, `fixtures/exchange/README.md` | `cadio-exchange/src/step/{mod.rs,part21_parse.rs,part21_geom.rs,part21_build.rs,part21_shells.rs,assembly.rs}`, `cadio-kernel/src/{heal.rs,blend.rs}`, `cadio-exchange/examples/step_corpus_bench/{main.rs,probes.rs}` | `cargo test --offline --locked -p cadio-exchange --test step_interop_corpus`, `cargo test --offline --locked -p cadio-kernel --test imported_step_fillet`, `step_corpus_bench`, `scripts/check-step-transfer.sh` (Open CASCADE) |
| **3E: Windows Native Desktop Host & Distribution** | `crates/cadio-app/src/agent/transport.rs`, `crates/cadio-app/src/shell_nsh/windows.rs`, `tools/cadio-installer/src/windows.rs`, `scripts/package-windows.py`, `scripts/install.ps1`, `scripts/tests/test_windows_installer.py`, `.github/workflows/windows-native.yml` (or Windows job in `native-desktop.yml`) | `crates/cadio-app/Cargo.toml`, `Cargo.lock`, `scripts/check-rust-architecture.sh`, `crates/cadio-app/src/agent/{mod.rs,channel.rs,ap_server.rs,host.rs,policy.rs}`, `crates/cadio-app/src/shell_nsh/{mod.rs,agent.rs,alan_bar.rs}`, `crates/cadio-app/src/gpu/pbr.rs`, `crates/cadio-app/tests/agent/{agent_channel.rs,agent_window_coedit.rs}`, `tools/cadio-installer/src/{main.rs,transaction.rs}`, `.github/workflows/{native-desktop.yml,_release-build.yml}` | `just arch-check`, `just deny`, `just ui-layering`, `just test-agent`, `scripts/tests/test_windows_installer.py`, `windows-latest` GitHub Actions CI |

Cross-change isolation note: Zero primary files overlap with Change 1 (`3A`: `viewer/instancing.rs`, `gpu/instanced.rs`, `session/rebuild_cache.rs`, `shell_nsh/state/tree_virtual.rs`, `kernel/tnp_bench.rs`; `3B`: `mate_advanced.rs`, `kinematics/{coupled_solver,over_constraint,flexible}.rs`; `3C`: `sketch3d.rs`, `constraint/sketch3.rs`, `gpu/sketch3d_overlay.rs`).

## Goals / Non-Goals

**Goals:**
- Scale clean-provenance dirty-STEP regression testing to **>= 105 deterministic cases** covering all 10 industrial AP214/AP242 defect & entity classes with zero panics and explicit Check -> Clean healing scorecards.
- Close `TRIMMED_CURVE`, `COMPOSITE_CURVE`, `SURFACE_CURVE`, and `CONVERSION_BASED_UNIT` gaps in `cadio-exchange`, and close secondary edge fillets on `bored-bspline-cap.step` and `single_solid.step` in `cadio-kernel`, verified by independent Open CASCADE STEP readback.
- Deliver a fully compiled, tested, zero-`unsafe` Windows `x86_64-pc-windows-msvc` native desktop host (`nsh-platform-windows = "=0.10.1"`), cross-platform local IPC, `docs/native-distribution.md` v1 packaging (`package-windows.py`, `install.ps1`, native `cadio-installer.exe`), and `windows-latest` CI qualification.

**Non-Goals:**
- Do not commit unlicensed or proprietary third-party STEP models into Git (strictly follow `docs/provenance.md`).
- Do not suppress healing failures or silently drop faces to inflate dirty-STEP pass counts; unrecoverable shells MUST remain explicitly reported or refused.
- Do not introduce `unsafe` Win32 named-pipe FFI or external C/C++ networking libraries for Windows IPC; stay 100% safe `std::net` loopback TCP + cryptographic bearer token.
- Do not allow any end-user Windows install or update step to probe Python, Node.js, jq, Cargo, or third-party package managers.

## Key Design Decisions

### 1. Track 3D — 100+ Dirty-STEP Regression Corpus & Curved Imported-Body Secondary-Edit Closure (`R3`)

- **Clean-Provenance 100+ Dirty-STEP Regression Corpus (`dirty_corpus.rs` + `dirty_corpus_100.rs`)**:
  - Generate `>= 105` deterministic, independently authored dirty AP214/AP242 STEP test cases organized into **10 explicit categories** (`>= 10` distinct cases per category) so every defect class has both recoverable cases (must heal + validate + round-trip) and intentionally unrecoverable negative controls (must refuse cleanly with zero panics):
    1. **Sliver faces & micro-edges** (thin triangular/quad strips `1e-4..1e-2 mm`, tiny degenerate edges collapsed cleanly by `heal::collapse_sliver_faces`),
    2. **Unsewn open shells with gap tolerances** (boundary vertex/edge gaps `1e-4..5e-2 mm`, duplicate vertices repaired by `heal::sew_edges`),
    3. **Inverted face/shell orientations** (reversed `ADVANCED_FACE` flags, inside-out `CLOSED_SHELL` normals corrected by signed-volume orientation repair),
    4. **Missing & divergent `PCURVE`s** (analytic and NURBS faces omitting `PCURVE`s or carrying perturbed UV curves exceeding `tol(E)`, diagnosed and regenerated by `heal::pcurve_repair`),
    5. **Degenerate poles** (spherical caps, pointed cones, revolution surfaces touching the axis, zero-length pole edges handled without `NaN` normals),
    6. **Split periodic seams** (cylinders, cones, tori, and periodic NURBS patches split across `0/2pi` with mismatched seam vertices or multi-segment seam chains),
    7. **Imperial & mixed units** (`INCH`, `FOOT`, `CENTIMETRE`, `METRE`, `CONVERSION_BASED_UNIT` + `PLANE_ANGLE_MEASURE` degree/radian scaling across parts and assemblies),
    8. **Basis curves** (`TRIMMED_CURVE` with `PARAMETER_VALUE` and `CARTESIAN_POINT` trims, `COMPOSITE_CURVE` multi-segment chains with `.T.`/`.F.` `same_sense`, `SURFACE_CURVE` with paired `PCURVE`s, `OFFSET_CURVE_3D` / `OFFSET_SURFACE`),
    9. **Curved & free-form surfaces** (rational `RATIONAL_B_SPLINE_SURFACE`, `TOROIDAL_SURFACE`, `SURFACE_OF_REVOLUTION`, `SURFACE_OF_LINEAR_EXTRUSION`),
    10. **Nested multi-level assemblies** (`NEXT_ASSEMBLY_USAGE_OCCURRENCE`, `ITEM_DEFINED_TRANSFORMATION`, `COLOUR_RGB` / `DRAUGHTING_PRE_DEFINED_COLOUR`, mixed sub-assembly units, and shared product definitions).
  - Never commit generated corpus files inside the repository; generate deterministically in `TempDir` during `cargo test --offline --locked -p cadio-exchange --test step_interop_corpus` and via `step_corpus_bench --dirty-out <DIR>` (enforcing `ensure_synthetic_outside_repo`). Record any small curated regression fixtures added under `fixtures/exchange/` in `fixtures/exchange/README.md` per `docs/provenance.md`.

- **Closing Remaining `StepError::Unsupported` Basis Curves & Unit Scaling (`step/basis_curves.rs`, `step/units.rs`)**:
  - **`TRIMMED_CURVE`**: Support both `PARAMETER_VALUE` and `CARTESIAN_POINT` trim bounds (including mixed pairs) on `LINE`, `CIRCLE`, `ELLIPSE`, `B_SPLINE_CURVE_WITH_KNOTS`, `RATIONAL_B_SPLINE_CURVE`, and `POLYLINE`, honoring `sense_agreement` (`.T.`/`.F.`) and supporting trimmed curves inside `EDGE_CURVE`, `PCURVE`, `COMPOSITE_CURVE_SEGMENT`, and surface generators (`SURFACE_OF_REVOLUTION` / `SURFACE_OF_LINEAR_EXTRUSION`) by re-parameterizing trimmed basis curves onto exact bounded `CurveDef` / `NurbsCurve` domains.
  - **`COMPOSITE_CURVE`**: Decode ordered `COMPOSITE_CURVE_SEGMENT` lists honoring `same_sense` and validating endpoint continuity within tolerance, converting smooth or piecewise multi-segment curves into exact degree-elevated / knot-joined `CurveDef::Nurbs` (refusing disconnected gaps exceeding tolerance with explicit `StepError::Unsupported`).
  - **`SURFACE_CURVE`**: Extract the primary 3D basis curve AND associate every attached `PCURVE` / `DEFINITIONAL_REPRESENTATION` to its referenced `SurfaceRef`, falling back to `heal::pcurve_repair` only when an attached pcurve is missing or diverges beyond `tol(E)` (recording the repair explicitly in `StepImportReport`).
  - **`CONVERSION_BASED_UNIT`**: Centralize unit parsing and length/angle scaling in `step/units.rs` supporting SI prefixes (`MILLI`, `CENTI`, `DECI`, `METRE`), ISO imperial conversions (`INCH = 25.4 mm`, `FOOT = 304.8 mm`, `MIL = 0.0254 mm`), and `CONVERSION_BASED_UNIT` chains (`LENGTH_MEASURE_WITH_UNIT`), applying the exact factor consistently to points, radii, vector lengths, NURBS control points, offset distances, and assembly `ITEM_DEFINED_TRANSFORMATION` translations (refusing unknown/zero/non-finite conversion factors cleanly).

- **Check -> Clean Healing Diagnostics (`cadio-kernel/src/heal/pcurve_repair.rs`)**:
  - Ensure every imported dirty STEP shell runs deterministic Check -> Clean stages under `HealOptions::industrial()`:
    - Pre-heal `Check` emits structured counts: `open_edges`, `sliver_faces`, `inverted_faces`, `missing_pcurves`, `divergent_pcurves`, `degenerate_edges`.
    - `Clean` applies ordered repairs (`sew_edges`, `collapse_sliver_faces`, `fix_orientation`, `repair_pcurves`) and records exact before/after counts in `HealReport` without silently deleting valid faces.
    - Post-heal `Check` gates `validate()` and watertightness; unrecoverable shells report exact remaining defect counts and fail validation honestly.

- **Curved Imported-Body Secondary Edge Fillet Closure (`cadio-kernel/src/blend/imported_fillet.rs`)**:
  - **`bored-bspline-cap.step` holed-trim fillet loop**: When filleting an outer perimeter edge or bore rim incident to a trimmed `NurbsSurface` face carrying multiple loops (outer boundary + internal hole loop), preserve internal `Loop::internal = true` hole loops cleanly during face UV re-trimming instead of discarding or collapsing loops when trimming the outer boundary against the rolling-ball contact rail. Verify loop separation (refusing cleanly if fillet radius invades the bore rim!).
  - **`single_solid.step` imported-body fillet closure**: Normalize imported analytic/curved edge parameterizations and face-sense/coedge orientations before tangent-chain propagation and rolling-ball ribbon trimming so imported STEP solids whose edge curves carry arbitrary STEP start parameters or reversed `EDGE_CURVE` flags fillet identically to native Cadio solids.
  - **Independent Open CASCADE STEP Readback Gate**: Export healed and secondary-filleted bodies (including `bored-bspline-cap.step` and `single_solid.step`) back to STEP AP214/AP242 and qualify with `scripts/check-step-transfer.sh` (Open CASCADE readback checking valid closed solid, shell closure, and relative volume match `<= 1e-3`, with zero false passes).

### 2. Track 3E — Windows Native Desktop Host & Distribution

- **Cargo & Architecture Confinement (`crates/cadio-app/Cargo.toml`, `scripts/check-rust-architecture.sh`)**:
  - Add `[target.'cfg(target_os = "windows")'.dependencies] nsh-platform-windows = { version = "=0.10.1", default-features = false, features = ["shader", "svg"], optional = true }` and extend feature `nsh = ["nsh-workbench", "dep:nsh-platform-macos", "dep:nsh-platform-linux", "dep:nsh-platform-windows"]`.
  - Add `nsh-platform-windows` to the forbidden core-crate dependency list in `scripts/check-rust-architecture.sh` (line 198) so `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, and `cadio-design` remain provably free of Windows platform crates.
  - Update `Cargo.lock` and verify `just deny`, `just arch-check`, `just ui-layering`, and `just wasm-check` all pass with zero warnings.

- **Pure-Safe-Rust Cross-Platform Local IPC Transport (`crates/cadio-app/src/agent/transport.rs`)**:
  - Define `LocalListener`, `LocalStream`, and `EndpointPath` inside `crates/cadio-app/src/agent/transport.rs` using **zero `unsafe`**:
    - On `#[cfg(unix)]`: thin wrapper around `std::os::unix::net::{UnixListener, UnixStream}`, retaining `0700` dir, `0600` socket/token mode checks, `uid` match, and `symlink_metadata` rejection verbatim.
    - On `#[cfg(windows)]`:
      - Bind `std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))` (`127.0.0.1` loopback only — unreachable from any remote interface).
      - Persist the chosen ephemeral port in `dir.join("agent.sock")` (or `agent.endpoint`, formatted deterministically as `127.0.0.1:<port>`) alongside `dir.join("agent.token")` inside `%LOCALAPPDATA%\cadio\run` (never a world-writable shared temp dir), refusing any existing symlink/reparse point via `std::fs::symlink_metadata` before atomic temp-file write + rename.
      - Require every client connection (`LocalStream::connect`) to parse `127.0.0.1:<port>` (refusing any non-loopback host string!) and authenticate every JSON-line request with the per-session cryptographic bearer token before dispatching any command, keeping `MAX_LINE` (`1 MiB`) and `MAX_RESPONSE_LINE` (`8 MiB`) caps identical to Unix.
      - Support `try_clone`, `shutdown(Shutdown::Both)` (replacing Unix wake-by-connect where needed cleanly), and `BufReader<LocalStream>` across `agent/channel.rs`, `agent/ap_server.rs`, `shell_nsh/agent.rs`, and `shell_nsh/alan_bar.rs`.
  - Gate Unix-only `std::os::unix::fs::symlink` and `PermissionsExt` test helpers under `#[cfg(unix)]` in `agent/policy.rs`, `gpu/pbr.rs`, `tests/agent/agent_channel.rs`, and `tests/agent/agent_window_coedit.rs`, while adding cross-platform Windows tests covering loopback-only enforcement, invalid/missing bearer token refusal, path-policy confinement (drive-relative, `..` traversal, outside-root refusal), and concurrent client wakeups.

- **Windows Native Desktop Host (`crates/cadio-app/src/shell_nsh/windows.rs`)**:
  - Wire `#[cfg(all(feature = "nsh", target_os = "windows"))] mod windows;` in `shell_nsh/mod.rs`.
  - Mirror the macOS/Linux NSH lifecycle contract: `WorkbenchRoot` renders `native_workbench(state, changed)` inside a normal `1440 × 900` `"Cadio"` window (`on_quit_request`, `on_close_press`, system dark-mode sync, recovery enablement, UTF-8 initial file path open, and `--new-instance` option), launching via `nsh_platform_windows::run_app`.

- **Windows Native Distribution (`docs/native-distribution.md` v1)**:
  - **`tools/cadio-installer/src/windows.rs`**: Native Rust Windows install/update transaction managing `%LOCALAPPDATA%\Programs\Cadio` (or `--app-dir`), atomic directory swap with rollback backup on injected failure, `.cadio-install.json` receipt, CLI shim/PATH entry (`--bin-dir`), `--channel stable|beta`, `--check`, `--dry-run`, `--json`, and `--local <bundle>`. Gate Unix `PermissionsExt` calls in `tools/cadio-installer/src/{main.rs,transaction.rs}` under `#[cfg(unix)]`.
  - **`scripts/package-windows.py`**: Runs on build host (`platform.system() == "Windows"`), validates version/channel identically to `package-linux.py`, builds `cargo build --locked -p cadio-app --bin cadio --no-default-features --features nsh --profile <profile>` and `cadio-installer.exe`, stages `Cadio/bin/{cadio.exe,cadio-installer.exe}` and `Cadio/share/cadio/` + `release.json`, verifies `cadio.exe --version == "cadio <version>"`, archives `cadio-<version>-x86_64-pc-windows-msvc.zip`, writes lowercase 64-digit SHA-256 into `checksums.txt`, and emits `latest.json` / `beta.json` matching `docs/native-distribution.md` v1 (`schema_version: 1`, `product: "cadio"`, `targets["x86_64-pc-windows-msvc"]`).
  - **`scripts/install.ps1`**: Pure PowerShell bootstrap (`pwsh` / Windows PowerShell 5.1+ built-in APIs only — ZERO probes of Python, Node.js, jq, Cargo, winget, choco, or scoop). Fetches `latest.json`/`beta.json` and `checksums.txt` over HTTPS (`TLS 1.2+`), validates version format and channel, downloads `cadio-<version>-x86_64-pc-windows-msvc.zip`, verifies SHA-256 via `Get-FileHash -Algorithm SHA256`, extracts `Cadio/bin/cadio-installer.exe` via `.NET System.IO.Compression.ZipFile`, and delegates all install/update state atomically to `cadio-installer.exe`.
  - **Disposable-Home Verification (`scripts/tests/test_windows_installer.py`)**: Exercises `package-windows.py` + `install.ps1` + `cadio-installer.exe` in a temporary disposable `USERPROFILE`/`LOCALAPPDATA` with failing interpreter trap shims (`python.cmd`, `python3.cmd`, `node.cmd`, `jq.cmd`, `cargo.cmd`) prepended to `PATH`, verifying fresh install, version check, upgrade, channel switch (`stable` <-> `beta`), user-document preservation, corrupt-SHA refusal, and failure-injection rollback leaving the prior version runnable.

- **`windows-latest` CI Qualification (`.github/workflows/`)**:
  - Add `windows-latest` qualification (in `.github/workflows/native-desktop.yml` and/or `.github/workflows/windows-native.yml`, plus `x86_64-pc-windows-msvc` packaging hook in `_release-build.yml`):
    - Verify `cargo tree --locked --offline -p cadio-app` production dependency graph parity (`--features nsh` == default == `--all-features`, contains `nsh-core v0.10.1` and `nsh-platform-windows v0.10.1`, zero `gpui`),
    - Compile and run core crate unit tests (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) and `cadio-app` unit + agent IPC tests on `windows-latest`,
    - Run `scripts/package-windows.py --profile dev` + disposable-home `scripts/install.ps1` + interpreter-trap rollback verification on `windows-latest`.

## Risks / Trade-offs

- **[Risk] Dirty-STEP healing could silently drop degenerate faces and turn a solid into an open shell** -> **Mitigation:** Assert pre/post `HealReport` invariants and explicit `validate()` / watertightness checks on every recoverable case, and keep unrecoverable cases explicitly categorized as refused rather than silently accepted.
- **[Risk] `bored-bspline-cap.step` holed-trim fillet could perturb adjacent bore boundary pcurves and fail Open CASCADE readback** -> **Mitigation:** Re-synchronize both 3D `CurveDef` and 2D `PCurve` on every trimmed face loop after filleting and require passing `scripts/check-step-transfer.sh` (Open CASCADE readback + volume parity) as an acceptance gate.
- **[Risk] Windows loopback TCP IPC could be contacted by an unauthorized local process if port-file auth were weak** -> **Mitigation:** Bind strictly to `127.0.0.1`, reject non-loopback endpoints on client connect, generate a fresh cryptographically random per-session bearer token in the user's private `%LOCALAPPDATA%\cadio\run` directory, reject symlinks/reparse points, and validate the token in constant time before any handler executes.
- **[Risk] Adding `nsh-platform-windows` to `Cargo.toml` could pull in a transitive crate denied by `deny.toml` or break `just arch-check` on Linux/macOS** -> **Mitigation:** Run `just deny`, `just arch-check`, `just ui-layering`, and `cargo tree --target all` locally after locking `nsh-platform-windows = "=0.10.1"` and document any Windows-only license entries if needed.
- **[Risk] Growing `step/assembly.rs` (1,451), `step/part21_shells.rs` (1,424), or `blend/stitch.rs` (1,404) past `1,500` lines** -> **Mitigation:** Place all new Track 3D code in `step/basis_curves.rs`, `step/units.rs`, `heal/pcurve_repair.rs`, and `blend/imported_fillet.rs` and gate every commit with `just source-size`.

## Parallel Execution & Integration Plan

1. **Track 3D** and **Track 3E** branch independently from `main` in isolated worktrees and execute concurrently with zero file collisions against each other or against Change 1 Tracks **3A**, **3B**, and **3C**.
2. Track 3D validates locally with `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just wasm-check`, `just clippy`, `cargo test --offline --locked -p cadio-exchange --test step_interop_corpus`, `cargo test --offline --locked -p cadio-kernel --test imported_step_fillet`, `step_corpus_bench`, and `scripts/check-step-transfer.sh` (Open CASCADE readback).
3. Track 3E validates Linux/macOS static + build gates locally (`just arch-check`, `just deny`, `just ui-layering`, `just source-size`, `just wasm-check`, `just test-fast`, `just test-agent`) and qualifies Windows compilation, agent IPC, and `package-windows.py` + `install.ps1` disposable-home tests on the `windows-latest` GitHub Actions runner.
4. After both tracks merge to `main` with green CI (including Open CASCADE readback and `windows-latest`), archive `openspec/changes/deliver-wave3-step-corpus-and-windows/`.

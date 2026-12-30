# Design: Full `cadio-app` WebAssembly Target on `nsh-platform-web = "=0.11.0"`

## 1. Architecture & Layering Contract

Per `docs/architecture.md` and `scripts/check-rust-architecture.sh`, all windowing, GPU, and browser host dependencies stay strictly confined to `cadio-app`:

```
cadio-model -> cadio-kernel -> cadio-exchange
                            \-> cadio-design
cadio-viewer (independent)
       \____________________/
                 |
             cadio-app  (ONLY crate allowed to depend on nsh-*, wgpu, web-time, wasm-bindgen)
                 ├── native (default = ["nsh"]): nsh-platform-{macos,linux,windows}, IPC, CLI, HW RT
                 └── web (--no-default-features --features nsh-web, target_arch = "wasm32"):
                       nsh-platform-web = "=0.11.0" + nsh-gpu = "=0.11.0" + wgpu (WebGPU/WebGL2)
```

`scripts/check-rust-architecture.sh` extends the forbidden-for-core list to also block `nsh-platform-web`, `wasm-bindgen`, `web-sys`, `js-sys`, and `web-time` in core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`).

## 2. Target-Scoped Dependencies & Feature Matrix

In `crates/cadio-app/Cargo.toml`:

- `default = ["nsh"]` remains unchanged for native desktop and CI workflows.
- `nsh-workbench` keeps the shared NSH UI stack (`async-channel`, `ely-nsh-base`, `nsh-base`, `nsh-core`, `nsh-gpu`, `nsh-ui-sdk`).
- `nsh` keeps native desktop platforms (`nsh-platform-macos`, `nsh-platform-linux`, `nsh-platform-windows`) and `nsh-core/svg` (native `resvg` rasterization; on `wasm32`, `nsh-core` and `nsh-platform-web` render `<svg>` natively in the DOM without `resvg`, while headless `--no-default-features --features nsh-workbench` tests continue to pass without `resvg`).
- `nsh-web = ["nsh-workbench", "dep:nsh-platform-web", "nsh-core/glsl"]` activates the WebAssembly host on `target_arch = "wasm32"`.
- `[target.'cfg(target_arch = "wasm32")'.dependencies]` adds:
  - `nsh-platform-web = { version = "=0.11.0", default-features = false, features = ["editor", "shader"], optional = true }` (pure-Rust runtime without TSX bundler/QuickJS overhead).
  - `web-time = "1"` (drop-in `Instant` / `SystemTime` backed by browser `performance.now()` / `Date.now()`).
  - `getrandom = { version = "0.4", features = ["wasm_js"] }` (ensuring `getrandom` resolves cleanly on `wasm32-unknown-unknown`).
- Native-only crates (`alan-app-sdk`, `nsh-agent-mcp`, `tokio`) stay under `[target.'cfg(unix)'.dependencies]` and are never compiled on `wasm32`.

## 3. Native-Only vs. Browser-Supported Capability Matrix

| Capability | Desktop (`macos`/`linux`/`windows`) | Browser (`wasm32-unknown-unknown`, `nsh-web`) |
|---|---|---|
| Full Focus UI (`shell_nsh`, drawers, inspector, palette, timeline, sketch HUD) | Supported | Supported (rendered to DOM by `nsh-platform-web`) |
| Pure-Rust B-Rep kernel (`cadio-kernel`), constraints, mates, kinematics, DFM | Supported (parallel `std::thread::scope`) | Supported (deterministic single-threaded) |
| Real 3D `wgpu` viewport (`ModelRenderer`, shaded/edges/wireframe/see-through, section, gizmos, PBR materials, zebra/curvature) | Supported (`nsh-gpu` render thread) | Supported (`nsh-gpu` WebGPU `<canvas>` on `requestAnimationFrame`; 2D fallback when WebGPU unavailable) |
| Viewport picking (hover & click selection) | GPU `R32Uint` ID buffer + CPU fallback | Exact CPU ray-picking (`select.at` / `select.hover`, zero synchronous GPU readback stalls) |
| Built-in example documents (`Motor plate`, `Two plates`, `L-Bracket`, etc.) | Start screen + filesystem paths | Embedded in binary (`include_str!`), loadable in-memory with zero disk access |
| Export & Save (`.cadio`, `.step`, `.stl`, `.3mf`, `.glb`, `.svg`, `.dxf`, `.pdf`) | Native OS save dialog + disk write | In-memory serialization + NSH `host_post("cadio.download", ...)` browser download trigger |
| Import (`.cadio`, `.rs`, `.step`, `.stp`) | Native OS open dialog + disk read | NSH `on_host_event("cadio.open_text", ...)` in-memory load (from browser file picker / drop) |
| Local Agent IPC (`agent.sock`, loopback TCP, `co_use_ipc`, `cadio.ap.sock`) | Supported | Explicitly gated (`#[cfg(not(target_arch = "wasm32"))]`) |
| `alan-app-sdk` + `tokio` multi-thread runtime | Supported (Unix) | Explicitly gated (`#[cfg(unix)]` / `not(wasm32)`) |
| CLI subcommands (`cadio mcp`, `cadio lsp`, `cadio eval`, `cadio agent`, `cadio merge-driver`, `cadio update`) | Supported | Explicitly gated (`#[cfg(not(target_arch = "wasm32"))]`) |
| Off-thread `std::thread::spawn` workers (`RebuildScheduler`, `ShareJobHandle`, `HwOffloadWorker`) | Background OS threads | Inline synchronous execution on `wasm32` (`RebuildScheduler`) or explicit refusal/gating (`HwOffloadWorker`, `ShareJobHandle`) |
| Disk-backed `StreamingSessionCache` (`DiskMeshCache` in temp dir) | Supported (`>= 1,000` occurrences) | Explicitly gated (`#[cfg(not(target_arch = "wasm32"))]`, returns explicit refusal on disk cache requests; standard in-memory scene active) |
| Hardware ray-query Studio RT (`EXPERIMENTAL_RAY_QUERY`, ReSTIR DI, OIDN subprocess) | Supported on capable native GPUs | Explicitly gated (`#[cfg(not(target_arch = "wasm32"))]`; raster viewport + safe compute/fallback active) |

## 4. Host Lifecycle & In-Browser Bridge (`shell_nsh/web.rs`)

1. **Entrypoint**: `shell_nsh/web.rs` defines the `nsh_core::element::Root` builder (`web_root()`) mounting `WebWorkbenchRoot` with Cadio's default theme tokens (`crate::theme::nsh::default_tokens()`), app ID `"systems.thinksmart.cadio"`, `register_web_app()`, and `nsh_platform_web::rust_app!(vec![nsh_base::registry()], web_root())` exporting `nsh_app_init`.
2. **Start Screen & Embedded Examples**: `WEB_EXAMPLES` embeds gallery `.cadio` models (`motor_plate`, `l_bracket`, `bolted_flange`, `heatsink_housing`, `hinge_assembly`, `nema17_mount`, `stepped_shaft`) and `assembly-two-plates.step` directly via `include_str!`. Opening `two_plates` parses the embedded STEP assembly in memory via `Session::import_step_text_with_report` / `Session::import_assembly_text` without touching `std::fs`.
3. **Host Events & Browser Download Protocol**:
   - Outbound (`Rust -> JS`): `host_post("cadio.download", { "filename", "mime", "encoding", "data" })` triggers a browser `Blob` download in the embedding page's `createPlayer(..., { host })`.
   - Inbound (`JS -> Rust`): `on_host_event` handlers accept:
     - `"cadio.open_example"` (`{ "id": string }`)
     - `"cadio.open_text"` (`{ "filename": string, "text": string }`)
     - `"cadio.export"` (`{ "format": "source" | "cadio" | "rs" | "step" | "stl" | "3mf" | "glb" | "dxf" | "svg" | "pdf" }`, plus visible Export menu & 2D Drawing export buttons routed to `host_post("cadio.download", ...)` on `wasm32`)
     - `"cadio.theme"` (`{ "dark": bool }`)
4. **Zero `unsafe_code`**: All new and touched Rust code complies strictly with `[workspace.lints.rust] unsafe_code = "deny"`, zero `unwrap()`/`expect()` in production code, `BTreeMap`/`BTreeSet` only, and `<= 1,500` lines per file.

## 5. Verification Strategy

- `just web-check`: Runs `RUSTFLAGS="-D warnings" cargo check --offline --locked --target wasm32-unknown-unknown -p cadio-app --no-default-features --features nsh-web` (plus verifies `wasm32-unknown-unknown` target availability).
- `just web-build`: Builds the `wasm32-unknown-unknown` `cdylib` bundle (`cargo rustc --offline --locked --target wasm32-unknown-unknown --lib -p cadio-app --no-default-features --features nsh-web --crate-type cdylib`) and stages browser harness assets cleanly.
- Native cross-platform unit tests exercise `WebExampleCatalog`, in-memory STEP/STL/3MF/CADIO/SVG export generation, and host-event dispatch logic under `just test-fast`.
- All existing native gates (`fmt-check`, `source-size`, `arch-check`, `deterministic-collections`, `ui-tokens`, `ui-type`, `ui-layering`, `test-layout`, `spec-check`, `governance-test`, `ast-check`, `deny`, `clippy`, `doc-check`, `wasm-check`, `test-fast`, `website` `pnpm build`/`pnpm test`) remain 100% green.

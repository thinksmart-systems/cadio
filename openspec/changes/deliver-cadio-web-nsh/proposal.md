# Proposal: Deliver Full Cadio WebAssembly Host on `nsh-platform-web`

## Why

Cadio's core engineering crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) already compile cleanly to `wasm32-unknown-unknown`, and Cadio's desktop shell (`cadio-app`) already runs on Longbridge NSH `0.11.0` (`nsh-core`, `nsh-base`, `nsh-gpu`, `ely-nsh-base`, `nsh-ui-sdk`) plus `wgpu` 30. Because `nsh-platform-web = "=0.11.0"` and `nsh-gpu = "=0.11.0"` support pure-Rust NSH apps and browser WebGPU `<canvas>` views directly on `wasm32-unknown-unknown`, we can compile and run the **full Cadio workbench** (real Focus UI, real command registry, real pure-Rust B-Rep kernel, real `wgpu` 3D viewport, built-in example documents, and in-browser export/download) in the browser — rather than maintaining a separate lightweight toy playground.

## What Changes

1. **Target-scoped `wasm32` WebAssembly host in `cadio-app`**:
   - Add target-scoped `[target.'cfg(target_arch = "wasm32")'.dependencies]` (`nsh-platform-web = "=0.11.0"`, `web-time`, `getrandom` with `wasm_js`) and an opt-in `nsh-web` feature in `crates/cadio-app/Cargo.toml`, keeping all five core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) 100% free of JS/DOM/windowing/GPU crates.
   - Introduce `crates/cadio-app/src/time.rs` so monotonic and wall-clock timestamps (`Instant`, `SystemTime`) transparently map to `std::time` on native targets and `web_time` on `wasm32-unknown-unknown`, eliminating `std::time::Instant::now()` runtime panics in WebAssembly.
   - Cleanly gate native-only modules and capabilities behind `#[cfg(not(target_arch = "wasm32"))]` (local Unix/TCP agent IPC, `alan-app-sdk` + `tokio` multi-thread runtime, `cadio mcp` / `cadio lsp` / `cadio eval` / `cadio agent` / `cadio merge-driver` / `cadio update` CLI commands, `std::thread::spawn` background offload workers, hardware ray-query pipelines, disk-backed `StreamingSessionCache`, and OS modal file dialogs).
2. **NSH Web Host & In-Browser Workbench (`crates/cadio-app/src/shell_nsh/web.rs`)**:
   - Mount the real `WorkbenchRoot` Focus UI + `wgpu` 3D viewport on `nsh-platform-web = "=0.11.0"` (`nsh_core::element::Root` + `nsh_platform_web::set_root` / `nsh_app_init`).
   - Provide embedded built-in example documents (`Motor plate`, `Two plates`, `L-Bracket`, `Bolted flange`, `NEMA 17 mount`, `Hinge assembly`) loadable with zero local disk access.
   - Provide structured in-browser export/download and import hooks over NSH's host channel (`host_post("cadio.download", ...)` and `on_host_event("cadio.open_example" | "cadio.open_text" | "cadio.export" | "cadio.theme", ...)`) supporting `.cadio`, STEP, ASCII STL, 3MF, glTF/GLB, and SVG artifacts in memory.
   - Route `wasm32` viewport picking through exact CPU ray-picking (`select.at` / `select.hover`) so WebGPU frames never attempt synchronous main-thread `device.poll` readbacks.
3. **Reproducible Web Verification & Bundle Recipes**:
   - Add `just web-check` verifying `RUSTFLAGS="-D warnings" cargo check --offline --locked --target wasm32-unknown-unknown -p cadio-app --no-default-features --features nsh-web`.
   - Add `just web-build` producing the `wasm32-unknown-unknown` `.wasm` module and browser harness assets cleanly, while preserving 100% of native desktop checks and `website/` `pnpm build` / `pnpm test`.

### Non-Goals

- Does NOT add local Unix/TCP IPC, `alan-app-sdk`, `cadio lsp`, `cadio mcp`, disk-backed `StreamingSessionCache`, or hardware `EXPERIMENTAL_RAY_QUERY` path tracing to the browser target.
- Does NOT add any windowing, GPU, or JS/WASM dependency to `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, or `cadio-design`.
- Does NOT replace native desktop (`macOS`, `Linux`, `Windows`) as the primary local workstation build.

## Impact

- Affected specs: `cad-desktop-shell`.
- Affected crates: `cadio-app` only (core crates untouched).
- Affected tooling/docs: `justfile`, `scripts/check-rust-architecture.sh`, `deny.toml` (if needed), `website/` browser host harness (optional standalone `/app` bundle).

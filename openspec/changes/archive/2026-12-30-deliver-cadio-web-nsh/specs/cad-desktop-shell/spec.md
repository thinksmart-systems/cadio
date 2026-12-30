## ADDED Requirements

### Requirement: Full Cadio WebAssembly host runs Focus UI and `wgpu` 3D viewport on `nsh-platform-web`

`cadio-app` SHALL provide an `nsh-web` Cargo feature targeting `wasm32-unknown-unknown` backed by `nsh-platform-web = "=0.11.0"` and `nsh-gpu = "=0.11.0"`, mounting the full Focus UI (`shell_nsh`) and real `wgpu` 3D viewport (`ModelRenderer`) in `crates/cadio-app/src/shell_nsh/web.rs` while keeping all five core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) free of windowing, GPU, and browser/JS dependencies.

#### Scenario: `cadio-app` compiles cleanly to `wasm32-unknown-unknown` with zero warnings

- **WHEN** `just web-check` runs `RUSTFLAGS="-D warnings" cargo check --offline --locked --target wasm32-unknown-unknown -p cadio-app --no-default-features --features nsh-web`
- **THEN** the build succeeds with zero errors and zero compiler warnings
- **AND** `just arch-check` and `just ui-layering` confirm that `nsh-platform-web`, `wasm-bindgen`, `web-sys`, `js-sys`, and `web-time` remain strictly confined to `cadio-app`

#### Scenario: Web workbench mounts Focus UI with embedded example documents and in-browser export/download hooks

- **WHEN** `shell_nsh::web` initializes the browser `WorkbenchRoot` or handles NSH host events (`cadio.open_example`, `cadio.open_text`, `cadio.export`, `cadio.theme`)
- **THEN** embedded example documents including `Motor plate` (`.cadio`) and `Two plates` (`.step` assembly) load directly from memory with zero host filesystem reads
- **AND** saving or exporting (`.cadio`, `.step`, `.stl`, `.3mf`, `.glb`, `.svg`) serializes the artifact in memory and emits a `cadio.download` host message carrying filename, MIME type, encoding, and payload data without attempting OS modal file dialogs

### Requirement: Native-only host capabilities are explicitly gated on `wasm32-unknown-unknown`

On `wasm32-unknown-unknown`, `cadio-app` SHALL gate native-only IPC, CLI, threading, hardware ray-query, disk-backed streaming cache, and OS modal panel modules behind `#[cfg(not(target_arch = "wasm32"))]`, route `Instant`/`SystemTime` through `web-time`, and use CPU ray-picking without blocking GPU readbacks.

#### Scenario: Browser build avoids `std::time` panics, OS thread spawns, and synchronous GPU readbacks

- **WHEN** the `wasm32-unknown-unknown` `nsh-web` build evaluates documents, ticks animations/timers, handles pointer hover/click picking, or renders `wgpu` viewport frames
- **THEN** monotonic and wall-clock timestamps resolve through `web-time` rather than panicking `std::time` stubs
- **AND** document rebuilds execute synchronously in-place without spawning OS threads, viewport picking routes through CPU ray-picking without blocking `device.poll`, and native-only IPC/LSP/MCP/hardware ray-query/disk-cache paths stay explicitly excluded on `wasm32`

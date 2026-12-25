# Cadio Core `wasm32-unknown-unknown` & Browser Preview Harness

This harness demonstrates Cadio's OS-agnostic pure-Rust modeling core compiling cleanly to `wasm32-unknown-unknown` (with zero `unsafe`, zero windowing/GPU crates, and zero host filesystem/clock/thread dependencies under `--no-default-features`) and driving an interactive zero-dependency WebGL2 preview of [`examples/showcase/radial_5_aircraft_engine.rs`](../showcase/radial_5_aircraft_engine.rs).

> **Scope note:** The native macOS/Linux desktop workbench (`just ui`) remains Cadio's primary engineering workstation. This harness proves zero-install browser preview capability without adding external crates or `unsafe` FFI to Cadio's core workspace.

## 1. Verify the `wasm32-unknown-unknown` Core Gate

Requires the Rust `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`):

```sh
just wasm-check
```

This runs offline with `--locked --no-default-features`:
1. `cargo check --offline --locked --target wasm32-unknown-unknown -p cadio-model -p cadio-kernel -p cadio-design --no-default-features` (with `-D warnings`).
2. `cargo test --offline --locked -p cadio-design --no-default-features --test wasm_core_preview`, proving `radial_5_aircraft_engine.rs` evaluates cleanly without `std-fs`, `std::thread`, or `std::time::Instant`, tessellates every part definition into finite meshes, and sweeps `crank_deg` deterministically through closed-loop kinematics.

## 2. Generate the Offline Radial-5 Preview Bundle

Run the pure-core bundle exporter (using `--no-default-features`, zero filesystem cache):

```sh
cargo run --release --offline --locked -p cadio-design --no-default-features \
  --example wasm_preview_bundle > examples/wasm-preview/radial5_preview.json
```

Verify the bundle and WebGL2 transform math offline in Node.js:

```sh
node examples/wasm-preview/verify_preview.mjs examples/wasm-preview/radial5_preview.json
```

## 3. Launch the Interactive Browser Preview

Serve `examples/wasm-preview/` locally with any static HTTP server (no npm install, no CDN):

```sh
python3 -m http.server 8080 --directory examples/wasm-preview
```

Open `http://127.0.0.1:8080/` in a WebGL2 browser:
- Scrub `crank_deg` (`0°..720°`) or click **Play** to drive all 5 cylinders, master/link rods, counter-rotating cam ring, and 4-stroke valvetrain.
- Drag to orbit, scroll to zoom, toggle **Wireframe**, or load any custom `PreviewBundle` JSON.
- A host-side WASM wrapper crate outside the workspace can expose `window.cadioWasm.solveFrame(crankDeg)` to call `cadio_design::preview::PreviewScene::solve_frame` live inside the browser.

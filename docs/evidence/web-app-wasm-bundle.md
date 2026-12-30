# WebAssembly Workbench Bundle Size & Production Delivery Evidence

This record documents honest before-vs-after measurements for Cadio's full browser
workbench (`cadio-app` compiled to `wasm32-unknown-unknown` with `--no-default-features --features nsh-web`
on `nsh-platform-web = "=0.11.0"` and `nsh-gpu = "=0.11.0"`), plus the production `/app/`
Cloudflare Worker delivery architecture.

## Measurement Environment & Baseline

- **Base commit**: `00a15762` (`main`)
- **Host toolchain**: `rustc` (`wasm32-unknown-unknown` target), `wasm-bindgen 0.2.129`, `gzip 1.15`, `brotli 1.2.1` (`wasm-opt` not installed on this measurement host; `scripts/build-web-nsh.py` automatically runs `wasm-opt -Oz` when `wasm-opt` is present on `PATH` or `WASM_OPT`)
- **Core independence invariant**: Zero changes to any of the five core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`), verified by `just arch-check` and `just ui-layering`.
- **Feature parity preserved**: Full Focus UI (`shell_nsh`), real `wgpu` WebGPU 3D viewport (`nsh-gpu`), Rust DSL editor (`nsh_base::editor()`), all 8 embedded example documents (`Motor plate`, `Two plates` STEP, `L-Bracket`, `Bolted flange`, `NEMA 17 mount`, `Hinge assembly`, `Heatsink housing`, `Stepped shaft`), in-browser export downloads (`.cadio`, `.rs`, `.step`, `.stl`, `.3mf`, `.glb`, `.dxf`, `.svg`, `.pdf`), and unified custom feature packages (`.rs` DSL + sandboxed `wasmi` `.wasm`).

## Before-vs-After Measurements (`cadio_app.wasm`)

| Build Configuration | Raw `.wasm` | `gzip -9` | `brotli -q 6` | `brotli -q 9` | `brotli -q 11` | Cloudflare Static Assets (25 MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | :---: |
| **Baseline** (`--release`, `00a15762`) | `73,366,035 B` (`69.97 MiB`) | `19,652,970 B` (`18.74 MiB`) | `14,494,088 B` (`13.82 MiB`) | `13,539,762 B` (`12.91 MiB`) | *(not timed — >120 s on 73 MB)* | **EXCEEDS** (`+44.97 MiB`) |
| **Intermediate** (`--profile wasm-release` + `nsh-ui-sdk#46` + `tracing-subscriber`/`pathtrace_unet` gating) | `30,246,265 B` (`28.85 MiB`) | `11,212,589 B` (`10.69 MiB`) | `9,361,881 B` (`8.93 MiB`) | `9,001,277 B` (`8.58 MiB`) | `7,875,445 B` (`7.51 MiB`) | **EXCEEDS** (`+3.85 MiB`) |
| **Final** (`+` remove unused TSX `nsh_base::registry()` in `shell_nsh/web.rs`) | **`25,135,686 B` (`23.97 MiB`)** | **`9,297,060 B` (`8.87 MiB`)** | **`7,846,262 B` (`7.48 MiB`)** | **`7,566,364 B` (`7.22 MiB`)** | **`6,640,812 B` (`6.33 MiB`)** | **PASS (`1.03 MiB` headroom)** |
| **Delta (Baseline -> Final)** | **`-48,230,349 B` (`-65.7%`)** | **`-10,355,910 B` (`-52.7%`)** | **`-6,647,826 B` (`-45.9%`)** | **`-5,973,398 B` (`-44.1%`)** | — | **Now fits** |

Supporting JS runtime assets staged alongside `cadio_app.wasm`:

| Asset | Raw | `gzip -9` | Role |
| --- | ---: | ---: | --- |
| `nsh.js` (`nsh-platform-web 0.11.0`) | `676,174 B` (`0.64 MiB`) | `198,488 B` (`0.19 MiB`) | NSH browser player, DOM/Canvas/WebGPU bridge |
| `nsh-bindgen.js` (adapted `wasm-bindgen 0.2.129`) | `72,361 B` (`0.07 MiB`) | `12,847 B` (`0.01 MiB`) | `web-sys`/`js-sys` host glue (`__nsh_imports`, `__nsh_finalize`) |

## WebAssembly Section Breakdown (Baseline vs Final)

| Wasm Section | Baseline (`release`) | Final (`wasm-release`) | Delta | Root Cause / Optimization |
| --- | ---: | ---: | ---: | --- |
| `custom:name` | `17,417,686 B` (`16.61 MiB`) | `1,243 B` (`0.00 MiB`) | **`-16.61 MiB` (`-100.0%`)** | `[profile.wasm-release]` `strip = "symbols"` drops 74,635 mangled Rust symbol names |
| `code` | `50,949,515 B` (`48.59 MiB`) | `21,230,638 B` (`20.25 MiB`) | **`-28.34 MiB` (`-58.3%`)** | `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, omitting unused TSX `nsh_base::registry()` (eliminates `emoji-picker`, `plot`, `rich-editor`/`html5ever`/`xml5ever`, `term`/`vte`, `data_table`), gating `tracing-subscriber` (`regex-automata`) & `pathtrace_unet` |
| `data` | `4,812,881 B` (`4.59 MiB`) | `3,780,429 B` (`3.61 MiB`) | **`-0.98 MiB` (`-21.4%`)** | Removes `nsh-base` TSX widget strings/tables and `tracing-subscriber` regex tables while retaining embedded examples, `start-{dark,light}.jpg`, and `finned_heatsink.wasm` |
| Metadata (`type`/`import`/`function`/`export`/`element`) | `185,953 B` (`0.18 MiB`) | `123,376 B` (`0.12 MiB`) | `-0.06 MiB` | Fewer linked functions after fat-LTO DCE |

## Upstream `nsh-ui-sdk#46` Integration

- `realmorrisliu/nsh-ui-sdk#46` (`fix(wasm32): avoid std::time and std::process::id panics on wasm32-unknown-unknown`) passed all 7/7 CI checks (`Rust` macOS/Linux/Windows, `Cargo Deny`, `Formal Check (Quint)`, `AST Check`, `TSX`) and merged cleanly into `main` at commit `a81825b6555c401d9aed0718cddec9bc315b3f6a`.
- `crates/cadio-app/Cargo.toml` and `Cargo.lock` now pin `nsh-ui-sdk`, `nsh-ui-agent`, and `nsh-agent-mcp` to `rev = "a81825b6555c401d9aed0718cddec9bc315b3f6a"`, with `nsh-ui-agent` keeping `default-features = false` on `wasm32` (`mcp` on non-`wasm32`, `ipc-unix` on Unix only).

## Production `/app/` Delivery Architecture (`website/`)

Large `.wasm` build artifacts are **never committed to Git** (`website/.gitignore` excludes `public/app/*.wasm`, `public/app/*.wasm.{gz,br}`, `public/app/nsh.js`, `public/app/nsh-bindgen.js`, and `public/app/web-manifest.json`). Production delivery on `usecad.io/app/` works across both static staging and Git-driven Cloudflare Workers Builds:

1. **Worker-first routing (`website/cloudflare.config.ts`)**: `/app` and `/app/*` run through `website/worker/index.js` first.
2. **Canonical path & cross-origin isolation (`website/worker/index.js`)**:
   - `GET /app` issues a `301` redirect to `/app/` (preserving query parameters such as `?example=motor_plate&theme=dark`) so relative `./nsh.js` and `./cadio_app.wasm` imports resolve cleanly.
   - All `/app/` and `/app/*` responses set `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: credentialless`, `Cross-Origin-Resource-Policy: same-origin`, and baseline security headers.
   - Strict filename allowlist (`cadio_app.wasm`, `nsh.js`, `nsh-bindgen.js`, `web-manifest.json`) blocks path traversal and unlisted files with `404`.
3. **Dual-origin delivery (Static first, streaming Release/CDN fallback)**:
   - Checks `env.ASSETS` first (`x-cadio-web-origin: static`) so local `just web-build` staging or direct static deployments (now `23.97 MiB <= 25 MiB`) serve directly from static assets.
   - When absent from `env.ASSETS` (standard Cloudflare Workers Builds from Git), streams cleanly in O(1) Worker memory from `env.CADIO_WEB_APP_ORIGIN` (optional `https://` override, e.g. R2/CDN) or `https://github.com/thinksmart-systems/cadio/releases/download/web-app/<asset>` (`x-cadio-web-origin: upstream`), rewriting `Content-Type: application/wasm` so browsers activate `WebAssembly.compileStreaming` while Cloudflare's edge applies Brotli/Gzip transfer compression.
   - When the upstream release asset is not yet published (`404`), returns `404` (`x-cadio-web-origin: unavailable`) so `website/public/app/index.html` renders a clean CADIO fallback card linking to `/#download`, GitHub Releases, and local `just web-build`.

## Reproducible Verification Commands

```bash
# Build optimized wasm-release bundle, stage to website/public/app/, emit web-manifest.json & size report
just web-build

# Verify zero-warning wasm32 compilation (core + full app)
just wasm-check && just web-check

# Verify bundler unit tests and website Worker + Cloudflare build output
python3 -m unittest scripts/tests/test_web_nsh_build.py -v
(cd website && pnpm test && pnpm build)
```

## Residual Scope & Optional Further Reduction

- Running Binaryen `wasm-opt -Oz` (wired automatically into `scripts/build-web-nsh.py` whenever `wasm-opt` is installed in CI/release builds) is expected to shave an additional ~10–15% off the `23.97 MiB` raw binary.
- Live headless Chromium WebGPU end-to-end smoke testing against a published `web-app` release tag was not run on this headless Linux host (no browser binary / live Cloudflare deploy credentials in this environment); `WebAssembly.Module` compilation, NSH export contract (`nsh_app_init`, `nsh_start_rust`, `nsh_alloc`, `nsh_dealloc`), bindgen glue adaptation, and Cloudflare Worker unit + build tests all passed locally.

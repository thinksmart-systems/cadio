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

## Automated CI Release Workflow (`.github/workflows/release-web-app.yml`)

Production assets for `https://usecad.io/app/` are built, verified, and published to the rolling
`web-app` GitHub Release by `.github/workflows/release-web-app.yml`:

- **Triggers & safety**:
  - Runs automatically on `push` to `main` when `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/**`, `examples/gallery/**`, `fixtures/exchange/assembly-two-plates.step`, `scripts/build-web-nsh.py`, or `.github/workflows/release-web-app.yml` changes.
  - Supports manual `workflow_dispatch` with `dry_run` defaulting to `true` (matching `.github/workflows/release-beta.yml`); publishing with `dry_run: false` is refused outside `refs/heads/main`.
  - Splits `build` (`permissions: contents: read`, concurrency `release-web-app-${{ github.ref }}`, `cancel-in-progress: true`) from `publish` (`permissions: contents: write`, concurrency `release-web-app-publish-${{ github.ref }}`, `cancel-in-progress: false`) so superseded Rust builds cancel cleanly without ever interrupting an in-flight release cutover.
- **Deterministic toolchain & Binaryen optimization**:
  - Sets `CARGO_TARGET_DIR: ${{ github.workspace }}/target` so `Swatinem/rust-cache@v2` caches `wasm-release` incremental artifacts across runs, then prefetches dependencies (`cargo fetch --locked --offline || cargo fetch --locked`) before invoking `scripts/build-web-nsh.py` offline.
  - Resolves the exact `wasm-bindgen` crate version dynamically from `Cargo.lock` (`python3 scripts/build-web-nsh.py --print-wasm-bindgen-version`) and installs the matching `wasm-bindgen-cli` via `taiki-e/install-action@v2` (verified against `wasm-bindgen --version`).
  - Installs `brotli` and SHA-256-verified Binaryen (`version_133`, `wasm-opt -Oz`), and passes `--require-tools` so CI fails closed if `nsh.js`, `wasm-bindgen`, or `wasm-opt` is absent.
- **Automated bundle verification (`--verify-only --require-wasm-opt --write-checksums`)**:
  - Asserts all four required assets (`cadio_app.wasm`, `nsh.js`, `nsh-bindgen.js`, `web-manifest.json`) exist as non-empty regular files matching `web-manifest.json` sizes and SHA-256 digests, with `wasm_bindgen: true` and `wasm_opt: true`.
  - Asserts `cadio_app.wasm` starts with the WebAssembly v1 magic header and fits within Cloudflare's `25 MiB` static asset cap (`<= 26,214,400 B`).
  - Compiles `dist/web-app/cadio_app.wasm` with Node.js `new WebAssembly.Module(...)` and asserts required NSH exports (`memory`, `nsh_app_init`, `nsh_start_rust`, `nsh_alloc`, `nsh_dealloc`) are present.
  - Asserts `dist/web-app/nsh.js` exports `createPlayer` and `dist/web-app/nsh-bindgen.js` contains zero bare `"nsh"` ES imports or `"nsh":` import-map entries while exporting `__nsh_imports` and `__nsh_finalize`.
  - Generates and verifies `SHA256SUMS.txt` (`sha256sum -c SHA256SUMS.txt`) and uploads `dist/web-app/` as a workflow artifact (`cadio-web-app-<short-sha>`).
- **Immutable versioned bundle + draft-staged atomic rolling `web-app` publication (`--publish-release`)**:
  - Re-verifies the downloaded bundle and `SHA256SUMS.txt` before touching GitHub and blocks stale reruns from regressing `refs/tags/web-app` to an older ancestor commit.
  - Phase 1 computes a content-addressed immutable bundle tag (`web-app-<sha12>-<hash8>`), embeds `bundle_tag` and `commit_sha` into `web-manifest.json`, stages all five assets (`cadio_app.wasm`, `nsh-bindgen.js`, `nsh.js`, `web-manifest.json`, `SHA256SUMS.txt`) on a private draft release, verifies remote asset `state == "uploaded"`, exact byte size, and SHA-256 digest, and publishes the immutable versioned release (`prerelease: true`, `make_latest: "false"`). Previous immutable releases are preserved untouched so returning or in-flight browsers never hit 404s or cross-version Wasm/glue mismatches.
  - Phase 2 stages the rolling `web-app` pointer release in a private draft, parks any prior rolling `web-app` release as a draft during cutover (restoring it automatically on failure), updates `refs/tags/web-app`, and publishes the new rolling pointer (`prerelease: true`, `make_latest: "false"` so desktop `releases/latest` is never hijacked) before retiring the parked prior rolling draft.
  - `website/public/app/index.html` fetches `./web-manifest.json` (`cache: "no-cache"`) first and pins `nsh.js`, `cadio_app.wasm`, and `nsh-bindgen.js` to `./v/<bundle_tag>/*`, which `website/worker/index.js` streams directly from the matching immutable GitHub release with `Cache-Control: public, max-age=31536000, immutable` (while unversioned rolling fallback paths use `max-age=0, must-revalidate` and local `just web-build` static staging continues working with zero config).

## Reproducible Verification Commands

```bash
# Build optimized wasm-release bundle, stage to website/public/app/, emit web-manifest.json & size report
just web-build

# Verify staged bundle (4 assets, <= 25 MiB cap, Node.js WebAssembly.Module exports, JS glue, SHA256SUMS.txt)
python3 scripts/build-web-nsh.py --out website/public/app --verify-only --write-checksums

# Verify zero-warning wasm32 compilation (core + full app)
just wasm-check && just web-check

# Verify bundler/publisher unit tests, workflow YAML contract, and website Worker + Cloudflare build output
python3 -m unittest scripts/tests/test_web_nsh_build.py -v
(cd website && pnpm test && pnpm build)
```

## Residual Scope & Optional Further Reduction

- Binaryen `wasm-opt -Oz` (pinned `version_133` in `.github/workflows/release-web-app.yml`) was verified end-to-end on `dc18dae0` (`scripts/build-web-nsh.py --profile wasm-release --require-tools` + `--verify-only --require-wasm-opt --write-checksums`), producing `23,508,682 B` (`22.42 MiB`) raw (`2.58 MiB` headroom under Cloudflare's `25 MiB` cap), `9,298,905 B` (`8.87 MiB`) `gzip -9`, and `7,626,193 B` (`7.27 MiB`) `brotli -9` while passing Node.js `WebAssembly.Module` compilation, NSH export checks (`memory`, `nsh_app_init`, `nsh_start_rust`, `nsh_alloc`, `nsh_dealloc`), zero bare `"nsh"` ES import checks, and `sha256sum -c SHA256SUMS.txt`.
- Live GitHub Actions execution on `main` (publishing the initial `web-app` release assets) and headless Chromium WebGPU end-to-end smoke testing against `https://usecad.io/app/` take effect once `.github/workflows/release-web-app.yml` lands on `main`.

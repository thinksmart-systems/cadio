# Provenance and contribution policy

Cadio is an independent parametric CAD kernel, exchange pipeline,
and desktop application licensed under the Apache License, Version 2.0
(`LICENSE`).

## Independent authorship principles

1. **Independent authorship**: All source code, geometric algorithms, shaders,
   multi-tone `64 × 64` semantic CAD icons, and test fixtures in this repository
   are independently authored; third-party open-source crates are declared in
   `Cargo.toml` and embedded open-source UI icon assets (IconMCP monochrome chrome
   glyphs, Lucide/Feather via `gpui-kit-assets`) are documented in
   `THIRD-PARTY-NOTICES.md`.
2. **No third-party proprietary payloads**: Commercial SDKs, proprietary CAD
   kernels, activation credentials, and unlicensed third-party CAD models do not
   belong in Git.
3. **Open standards**: Support for public interchange formats (such as STEP
   ISO 10303-21, STL, OBJ, 3MF, DXF, SVG, and PDF) is implemented directly from
   published specifications and verified against repository-owned fixtures and
   self-authored synthetic test generators.
4. **Recording provenance for new fixtures**: When adding a new third-party test
   model or asset to `fixtures/`, record its source, license, and attribution in
   the directory's `README.md` and ensure compatibility with Apache-2.0.

## Glint benchmark

The calibration part, enclosure, mirror and cover controls in `scripts/glint/`
are independently authored CADIO fixtures under Apache-2.0. The replay uses
the repository's existing radial engine, coilover and robot joint. No external
geometry, HDR images, material packs or commercial SDK samples are included.

## Native start screen

The two covers come from CADIO's own App-01 brand study. The native host
embeds the original JPEGs. It renders all text and controls separately.
The original CADIO wordmark remains in `crates/cadio-app/assets/wordmark.svg`.

| Native asset | App-01 source | SHA-256 |
| --- | --- | --- |
| `start-light.jpg` | `assets/Hero.jpg` | `7da69c6da8d71db404ff843be02dd2a32d73a234a7693f8636dc827e08faf9c8` |
| `start-dark.jpg` | `assets/Dark.jpg` | `45cb014804f8f7836883131f689300d963b7904f896b1a56f51627a257a9f4c3` |

The optional motor reference is constructed in the desktop renderer. The
example document supplies the plate geometry and the pilot dimension.
No browser renderer or web icon bundle is embedded in the application.

## Embedded denoiser weights

`crates/cadio-app/assets/oidn/rt_hdr_alb_nrm_small.tza` embeds Intel Open Image Denoise's
`UNetSmall` HDR color + albedo + normal weights from the Apache-2.0
`https://github.com/RenderKit/oidn-weights` repository. The pure-Rust TZA parser and WGSL
tiled denoiser in `crates/cadio-app/src/gpu/pathtrace_unet.{rs,wgsl}` are independently authored
and do not link or redistribute Intel OIDN library code.

| Asset | Source | License | SHA-256 |
| --- | --- | --- | --- |
| `rt_hdr_alb_nrm_small.tza` | `https://github.com/RenderKit/oidn-weights` | Apache-2.0 | `980ea307e7825cae23ed8b1addf8de62ece84b61094795a5631ebf1c91b2e1a7` |

## Open-hardware STEP benchmark corpus

`fixtures/exchange/open-hardware-step/` stores `100` real-world open-hardware STEP AP203/AP214/AP242
parts and assemblies (`H01`–`H100`, `37,945,917` bytes / `36.19 MiB`) collected from `95` unique
permissive-license GitHub repositories (`MIT`: 72, `Apache-2.0`: 15, `BSD-3-Clause`: 9,
`BSD-2-Clause`: 2, `CC0-1.0`: 1, `CERN-OHL-P-2.0`: 1). Every fixture is pinned by upstream
repository, 40-character Git commit SHA, original source path, and SHA-256 digest in
`fixtures/exchange/open-hardware-step/manifest.json` and `sha256sums.txt`, with every upstream
repository's root license archived verbatim under `fixtures/exchange/open-hardware-step/LICENSES/`
and catalogued in `fixtures/exchange/open-hardware-step/README.md`. Zero copyleft or proprietary
payloads are admitted.

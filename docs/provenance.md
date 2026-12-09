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

# Changelog

All notable changes to **CADIO** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Official macOS (Apple Silicon, Developer ID signed & notarized `Cadio.app`) and Linux (`x86_64` GTK4) release distribution pipeline with `stable` and `beta` channels.
- One-line installer (`curl -fsSL https://usecad.io/install.sh | sh`), self-updater (`cadio update`), and `usecad.io` manifest endpoints (`/latest.json`, `/beta.json`).
- Pure-Rust deterministic B-Rep & NURBS CAD kernel (`cadio-kernel`), Engineering Model (`cadio-model`), format exchange (`cadio-exchange`: STEP AP214/AP242, STL, 3MF, DXF R12, SVG 1.1, glTF 2.0, Vector PDF 1.4), viewer (`cadio-viewer`), typed Rust DSL (`cadio-design`), and native NSH + `wgpu` desktop host with CLI, Unix socket, and MCP bridge (`cadio-app`).

[Unreleased]: https://github.com/thinksmart-systems/cadio/commits/main

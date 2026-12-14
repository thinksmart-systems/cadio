# Cadio

**Cadio** is an independent, deterministic, Rust-native CAD stack uniting a pure-Rust B-Rep/NURBS geometric kernel, multi-format CAD exchange, live bidirectional Rust DSL + Document Program authoring, an agent-native command surface, and a nsh 0.9.0/wgpu desktop workbench.

The goal is functional independence from legacy C++ CAD stacks through exact mathematical invariants, exact topology-first modeling, and inspectable, diffable engineering artifacts—without vendor runtimes or opaque binary project files.

The [native desktop migration](docs/native-desktop.md) documents the nsh 0.9.0 build, macOS and Linux installation, update channels, and release qualification.

[![The Last Stroke. Watch the 25-second CADIO film.](website/public/films/The-Last-Stroke.jpg)](https://usecad.io/film)

[Watch The Last Stroke · 0:25](https://usecad.io/film) · [Rebuild the plate in Rust and run the fit tests](website/film/)

## Verified Baseline (`main`)

- **Pure safe Rust workspace (`unsafe_code = "deny"`)**: `~251k` source LOC across 6 crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`, `cadio-app`) with `1,887` `#[test]` functions across the workspace.
- **264 typed commands across 4 equivalent channels**: Every modeling, assembly, inspection, export, and UI action executes through one closed-schema command registry exposed identically over:
  1. **Desktop UI** (`cadio` / `just ui`, nsh 0.9.0 + embedded `wgpu` viewport)
  2. **Headless CLI** (`cadio run <plan.json | document.cadio> [--base <document.cadio>]`)
  3. **Unix Socket** (`cadio agent serve` / `cadio agent call <id> '<json>'`)
  4. **MCP** (`cadio mcp`, JSON-RPC over stdio)
- **Deterministic B-Rep + NURBS kernel (`cadio-kernel` + `cadio-model`)**: Topology-first `Body → Shell → Face → Loop → Coedge → Edge → Vertex` representation preserving analytic surfaces (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`, `Revolution`, `Extrusion`) alongside `NurbsSurface`, `NurbsCurve`, and `PCurve` values, per-entity tolerances (`tol(V) ≥ tol(E) ≥ tol(F)`), BVH-accelerated planar booleans, cellular curved general fuse (`general_fuse` / `general_fuse_many`), edge-chain fillets & chamfers, variable/chordal/tritangent blends, face drafting, 3D RMF sweeps & multi-section NURBS lofts, direct face modeling, feature recognition/defeaturing, tolerance-driven healing, and 2D/3D constraint solvers (`SketchSystem2`, `AssemblySystem3`).
- **Live bidirectional Rust DSL & `# cadio-document 2` Document Program**: Single-truth `Document Program` with `! param`, `! bind`, and `! config` multi-SKU variants, live in-pane Rust DSL editing with Strict AST Ownership (`Inspector | Rust DSL | Program`), live numeric scrubbing, 3D Patch Diff review, and rule-gated engineering checks (`MinWall`, `Mass`, `Fit`, interference).
- **Pure-Rust Exchange & Exact HLR Drawings (`cadio-exchange` + `cadio-viewer`)**: Zero-vendor-runtime STEP AP214/AP242 (complex-instance rational NURBS, `PCURVE`s, torus/revolution/extrusion, CAx-IF colors, hierarchical assemblies), STL (ASCII/binary), 3MF, DXF R12, SVG 1.1, glTF 2.0 (`.glb`/`.gltf`), Vector PDF 1.4 sheets, and exact kernel Hidden Line Removal (HLR) orthographic/section views.

## Quick Start

Use a Rust toolchain supporting **Edition 2024** (checked with Rust `1.96.0`) with `rustfmt` and `clippy`, plus [`just`](https://github.com/casey/just) and OpenSpec for specification checks. On a fresh clone, prefetch crates once from `crates.io` against the committed `Cargo.lock`, after which all `just` gates run strictly offline:

```sh
# First-time dependency fetch (once on a fresh clone)
cargo fetch --locked

# Launch the release desktop shell (needs a display; core crates do not)
just ui

# Run a gallery or benchmark document headlessly from the CLI
cargo run -q -p cadio-app --offline --locked -- run examples/gallery/l_bracket.cadio
cargo run -q -p cadio-app --offline --locked -- run examples/benchmarks/nema17_bracket.cadio

# Fast gate: static hygiene, layout/token/layering checks, spec validation, unit tests
just test-fast

# Domain integration suites
just test-ui       # native shell layout, real-click parity, gallery, and GPU display
just test-agent    # 264-command contract matrix, 4-channel equivalence, MCP, co-edit safety
just test-dsl      # cadio-design DSL matrix, compile-fail guards, round-trip, golden corpus

# Full workspace check and live agent socket demo
just check
just agent-demo
```

See [examples/README.md](examples/README.md) for the interactive Start Surface gallery models (`examples/gallery/*.cadio`) and manufacturable assembly benchmarks (`examples/benchmarks/*.cadio`).

## Workspace Architecture

| Crate | `src/` LOC | Responsibility |
| --- | ---: | --- |
| [`cadio-model`](crates/cadio-model) | ~12.6k | Shared Engineering Model: topology, analytic/NURBS geometry, tolerances, Document Program, Drawing, capability & provenance records |
| [`cadio-kernel`](crates/cadio-kernel) | ~94.6k | Pure-Rust B-Rep evaluation, validation, booleans (`general_fuse`), blends/fillets/chamfers, sweeps/lofts, shell, direct modeling, healing, HLR, solvers, mass/wall/gap queries |
| [`cadio-exchange`](crates/cadio-exchange) | ~19.5k | Pure-Rust format codecs and diagnostics: STEP AP214/AP242, STL, 3MF, DXF R12, SVG 1.1, glTF 2.0, Vector PDF 1.4 |
| [`cadio-viewer`](crates/cadio-viewer) | ~2.6k | Host-neutral display preparation, camera navigation, selection/picking, section/explode, HLR drawing sheets |
| [`cadio-design`](crates/cadio-design) | ~25.6k | Typed Rust DSL front end, Document Program lifting/lowering, Strict AST Ownership, unit/rule checking, project builder |
| [`cadio-app`](crates/cadio-app) | ~96.8k | Desktop host (`cadio` binary): nsh 0.9.0 with an embedded `wgpu` viewport, 264-command registry, headless CLI, Unix socket server, and MCP bridge |

Dependency direction flows strictly downward toward `cadio-model` (`cadio-model` has no workspace dependencies; core crates never depend on UI toolkits). See [docs/architecture.md](docs/architecture.md) for ownership boundaries and frame/performance measurements.

## Documentation & Specifications

- [Brand design](docs/brand.md) covers the original wordmark, typography, color, motion and product examples.
- [CONTEXT.md](CONTEXT.md): domain glossary and shared vocabulary.
- [docs/architecture.md](docs/architecture.md): crate boundaries, dependency direction, and kernel contracts.
- [docs/adr/](docs/adr/): architecture decision records.
- [openspec/specs/cadio-architecture/spec.md](openspec/specs/cadio-architecture/spec.md): baseline OpenSpec specifications.
- [docs/product/roadmap.md](docs/product/roadmap.md): verified competitive baseline and Stage 1–3 product roadmap.
- [docs/roadmap.md](docs/roadmap.md) & [docs/kernel-roadmap.md](docs/kernel-roadmap.md): tracer-bullet ladder and `M0`–`M5` kernel foundation audit.
- [docs/agent-workflow.md](docs/agent-workflow.md): worked agent CLI/socket/MCP workflow verified by `just agent-demo`.
- [docs/agents/testing.md](docs/agents/testing.md): consolidated test suites and verification matrix.
- [AGENTS.md](AGENTS.md): contributor and agent workflow guide.

## Independence and License

Cadio is an independent Rust workspace licensed under the [Apache License, Version 2.0](LICENSE) (see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for embedded MIT/ISC UI icon notices). All kernel observation fixtures under [`fixtures/kernel/observations/`](fixtures/kernel/observations/README.md) are derived purely from closed-form analytic geometry (`analytic-closed-form`). Product accounts, cloud services, and consumer-specific integrations belong outside the core workspace. See [docs/provenance.md](docs/provenance.md) for provenance and contribution rules.

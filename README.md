[![CADIO — 3D CAD for people and agents. A motor plate with a 22.4 mm bore.](docs/brand/github.jpg)](https://usecad.io/)

[Try the model](https://usecad.io/#try) · [Watch the film · 0:25](https://usecad.io/film) · [Install](#install) · [Quick start](#quick-start) · [Desktop setup](docs/native-desktop.md) · [Press kit](docs/brand/)

**CADIO is an open-source 3D CAD system built in Rust.** Model a part in the desktop app or define it in Rust. An agent can edit the design source, rebuild the part with the CADIO CLI and run tests. You can review the change in Git.

## One part. Three ways in.

A 22 mm motor pilot won't fit a 21 mm bore. To leave 0.20 mm of clearance on each side, the bore needs to be 22.4 mm. What happens when the motor changes?

![The native CADIO Code workspace shows the selected bore beside its original 21 mm value in Rust.](docs/brand/code.png)

Replace the fixed diameter with a rule in the [Rust design](website/film/src/lib.rs).

```rust
let clearance = 0.20;
let bore = pilot + 2.0 * clearance;
```

The [fit tests](website/film/tests/fit.rs) rebuild the plate for 16, 22 and 30 mm pilots. They check the nominal clearance and compare the expected volume with the kernel result. [Run the example locally](website/film/).

<details>
<summary>See the original interference and the applied edit in the desktop app</summary>

**Model** · The inspector reports −0.50 mm of radial clearance.

![Motor plate with a selected 21 mm bore and a 22 mm reference pilot.](docs/brand/model.png)

**Review** · The dashed outline marks the original bore. The wider cut removes 286.32 mm³ of material.

![The Review workspace compares the original 21 mm bore with the applied 22.4 mm bore.](docs/brand/review.png)

</details>

## Install

Prebuilt native releases are available for **macOS (Apple Silicon, Developer ID signed & notarized)** and **Linux (`x86_64` GTK4)**, installing both the desktop app (`Cadio.app` / `~/.local/opt/cadio`) and the `cadio` CLI (`~/.local/bin/cadio`):

```sh
# Stable release (macOS Apple Silicon & Linux x86_64)
curl -fsSL https://usecad.io/install.sh | sh

# Beta channel
curl -fsSL https://usecad.io/install.sh | sh -s -- --channel beta

# Self-update or switch channels anytime
cadio update
```

Release manifests are served at [`https://usecad.io/latest.json`](https://usecad.io/latest.json) and [`https://usecad.io/beta.json`](https://usecad.io/beta.json).

## Quick Start

To build from source, use a Rust toolchain supporting **Edition 2024** (see [rust-toolchain.toml](rust-toolchain.toml)) with `rustfmt` and `clippy`, plus [`just`](https://github.com/casey/just) and OpenSpec for specification checks. On a fresh clone, prefetch crates once from `crates.io` against the committed `Cargo.lock`, after which all `just` gates run strictly offline:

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
just test-agent    # command contracts, channel equivalence, MCP, co-edit safety
just test-dsl      # cadio-design DSL matrix, compile-fail guards, round-trip, golden corpus

# Full workspace check and live agent socket demo
just check
just agent-demo
```

See [examples/README.md](examples/README.md) for the interactive Start Surface gallery models (`examples/gallery/*.cadio`) and manufacturable assembly benchmarks (`examples/benchmarks/*.cadio`).

## Verified Baseline (`main`)

- **Geometry** · A deterministic, safe Rust B-Rep and NURBS kernel supports Boolean operations, blends, sweeps, lofts, feature recognition and constraint solving. See the [kernel roadmap](docs/kernel-roadmap.md) for limits and coverage.
- **Design as code** · The Rust DSL and Document Program represent parameters, bindings and configurations. The source editor supports live numeric previews and patch review.
- **Automation** · The desktop, headless CLI, Unix socket and MCP bridge share a typed command registry. Start with the [agent workflow](docs/agent-workflow.md). Use `cadio run` for a file, `cadio agent serve` for a local session, or `cadio mcp` for an MCP client.
- **Exchange and drawings** · Import and export STEP, work with mesh formats including STL and 3MF, and generate projected drawings with hidden-line removal. See the [architecture](docs/architecture.md) for the responsibility of each crate.

## Workspace Architecture

| Crate | Responsibility |
| --- | --- |
| [`cadio-model`](crates/cadio-model) | Shared Engineering Model: topology, analytic/NURBS geometry, tolerances, Document Program, Drawing, capability & provenance records |
| [`cadio-kernel`](crates/cadio-kernel) | Pure-Rust B-Rep evaluation, validation, booleans (`general_fuse`), blends/fillets/chamfers, sweeps/lofts, shell, direct modeling, healing, HLR, solvers, mass/wall/gap queries |
| [`cadio-exchange`](crates/cadio-exchange) | Pure-Rust format codecs and diagnostics: STEP AP214/AP242, STL, 3MF, DXF R12, SVG 1.1, glTF 2.0, Vector PDF 1.4 |
| [`cadio-viewer`](crates/cadio-viewer) | Host-neutral display preparation, camera navigation, selection/picking, section/explode, HLR drawing sheets |
| [`cadio-design`](crates/cadio-design) | Typed Rust DSL front end, Document Program lifting/lowering, Strict AST Ownership, unit/rule checking, project builder |
| [`cadio-app`](crates/cadio-app) | Desktop host (`cadio` binary): nsh 0.9.0 with an embedded `wgpu` viewport, typed command registry, headless CLI, Unix socket server, and MCP bridge |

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

CADIO is an independent Rust workspace licensed under the [Apache License, Version 2.0](LICENSE) (see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for embedded MIT/ISC UI icon notices). All kernel observation fixtures under [`fixtures/kernel/observations/`](fixtures/kernel/observations/README.md) are derived purely from closed-form analytic geometry (`analytic-closed-form`). Product accounts, cloud services, and consumer-specific integrations belong outside the core workspace. See [docs/provenance.md](docs/provenance.md) for provenance and contribution rules.

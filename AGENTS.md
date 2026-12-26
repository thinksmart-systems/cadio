# Cadio Agent Guide

## Contributor baseline & org-wide skills

This repository is self-sufficient for standalone clones (`just --list` exposes all gates):

- Work on a dedicated branch/worktree (never commit directly to `main`), keep PRs small and single-purpose (`<400 LOC` target), and run `just test-fast` / `just clippy` / `just check` before pushing.
- Keep tests behavior-driven (avoid trivial/brittle tests), and report checked commands, unchecked items, residual risk, and an explicit `Operated runtime:` line in every PR description.
- Maintainers with the optional org-scoped `thinksmart-systems/skills` package installed should also load **`tm`** (lifecycle, 7-layer ladder, Rust guardrails, OpenSpec) and **`nsh-desktop`** (Longbridge NSH `0.11.0` + embedded `wgpu` + `nsh-ui-sdk` desktop architecture and testing invariants).

## Start here

Read relevant terms in `CONTEXT.md`, `docs/architecture.md`, and affected ADRs under `docs/adr/` before changing contracts. Discover commands via `just --list` and CLI help.

## Cadio-specific delivery invariants

- **Engineering Model & ownership**: Share the Engineering Model across Exchange, Kernel, and Viewer with the dependency direction in `docs/architecture.md`. Format readers extract source data, Kernel owns geometric computation, and Viewer owns presentation/interaction.
- **Core independence**: Keep core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) free of product accounts, cloud infrastructure, and windowing/GPU toolkits (only `cadio-app` may depend on windowing/GPU crates).
- **Domain naming**: Name types (`Body`, `Occurrence`), methods (`combine`, `cut`), errors (`PlaneParallel`), and parameters from the CAD domain and `CONTEXT.md`, following Rust API guidelines without vendor prefixes.
- **Provenance**: Read `docs/provenance.md` before importing external code or fixtures. Admit only independently authored or Apache-2.0-compatible material with recorded provenance; never commit credentials or proprietary SDKs.
- **Language & scope**: Keep code and durable docs in English; answer users in their language. Report partial or unsupported outcomes explicitly.

## Driving Cadio as an agent

Every Cadio action is a typed command reached over a Unix socket rather than pixels: `skills/cadio/SKILL.md` is the procedure, and `docs/agent-workflow.md` is the worked example executed verbatim by `just agent-demo`.

## OpenSpec scope

Create a change under `openspec/changes/` only for a cross-crate contract change, a new user-facing capability, or an architecture or specification change. For a localized single-PR bug fix that preserves those contracts, record the reproduction and regression tests in the PR. Archive a change once its implementation and acceptance tests have landed on main. Keep only ongoing multi-PR work active.

## Local agent references

- **OpenSpec & wayfinding**: `openspec/` (`just spec-check`) — see `docs/agents/issue-tracker.md`.
- **Domain glossary & ADRs**: `CONTEXT.md` and `docs/adr/` — see `docs/agents/domain.md`.
- **Triage labels**: see `docs/agents/triage-labels.md`.
- **Testing & verification matrix**: 6 consolidated domain suites under `crates/cadio-app/tests/` — see `docs/agents/testing.md`.

## Verification & Change Impact Gate

Follow the 7-layer verification ladder and `Operated runtime:` contract in `tm` using Cadio's commands and ratchets:

- **Static & architecture gates (always)**: `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`.
- **Specs, deps & governance**: `just spec-check`, `just deny`, `just unused-deps`, `just governance-test`, `just formal-check` (Quint specs, when `quint` is installed).
- **Test suites**: `just test-fast` and `just clippy` (core crates); `just test-ui`, `just test-agent`, `just test-dsl`, and `just agent-demo` (UI/GPU/agent/DSL); `just check` (full offline check).
- **Cadio ratchets**: New or untouched Rust files must stay `<= 1,500` lines (`scripts/rust-source-size-baseline.txt`; baselined files may only shrink). Crate dependencies must stay within `scripts/rust-dependency-baseline.txt` (zero windowing/GPU crates outside `cadio-app`). Keep `crates/cadio-app/tests/` inside its 6 domain suites.
- **Operated runtime**: Declare the exact host and CI surfaces exercised (e.g., `Operated runtime: macOS arm64 (local Cargo + offline ratchets) + GitHub Actions ubuntu-latest (Xvfb + Mesa lavapipe) / macos-latest`).

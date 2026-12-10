# Cadio Agent Guide

## Start here

Read the relevant terms in `CONTEXT.md`, then `docs/architecture.md` and the
affected ADRs before changing contracts. Inspect `git status` and preserve
unrelated changes. Discover commands through `just --list` and CLI help.

## Delivery

- Use the shared Engineering Model across Exchange, Kernel, and Viewer.
  Dependency direction is defined in `docs/architecture.md`.
- Keep core code independent of product accounts and cloud infrastructure.
  Consumer-specific adapters belong outside the core.
- Keep algorithms in their owning module; format readers extract source data,
  Kernel owns geometric computation, and Viewer owns presentation/interaction.
- Use OpenSpec for new capabilities, observable behavior, and cross-crate
  contracts. Read the owning stable spec and active change first. A baseline
  requirement or completed planning artifact does not prove implementation.
- For behavioral changes, use an installed TDD skill and test through the public
  interface: fail, implement the smallest complete slice, then refactor.
  Documentation-only and empty-crate scaffolding require structural checks,
  not invented behavioral tests.
- Apply small tracer bullets, KISS, DRY, and YAGNI to every change. Add modules
  and abstractions when a real implementation needs them; capability roadmaps are
  not scaffolding instructions. Report partial/unsupported outcomes explicitly.
- Design from the domain: reuse `CONTEXT.md` terms, keep behavior in the module
  that owns that responsibility, and keep format-, vendor-, and
  presentation-specific detail outside the core. Record consequential trade-offs
  as ADRs; use the domain-modeling skill when terms or boundaries change.
- Name things from the domain and from `CONTEXT.md`: a type says what the thing is
  (`Body`, `Occurrence`), a method says what it does (`combine`, `cut`), an error names the
  condition that occurred (`PlaneParallel`), a parameter names the quantity it carries.
  Rust API guidelines decide the shape — casing, the owning module, no prefix or suffix
  standing in for a namespace. Use terms from the CAD domain and `CONTEXT.md`.
  `just naming` holds the line mechanically.
- Keep code and durable documentation in English; answer users in their language.
- Validate the affected crates and specs with the owning commands in `justfile`
  (`test-fast`, `test-ui`, `test-agent`, `test-dsl`, `agent-demo`, and `check`). Keep
  `crates/cadio-app/tests/` consolidated into its 6 domain suites and update the matching
  contract/matrix tests per `docs/agents/testing.md`.
  State what passed, what was not checked, and remaining capability limits.
- User requests to initialize or edit locally do not authorize remote creation,
  pushing, package publication, deployment, or release.

## Driving Cadio as an agent

Cadio's every action is a typed command, and an agent reaches those commands over a Unix socket rather
than by pointing at pixels: `skills/cadio/SKILL.md` is the procedure, and `docs/agent-workflow.md` is
the worked example that `just agent-demo` executes verbatim.

## Provenance

Before importing external code or fixtures, read `docs/provenance.md`. Admit
only independently authored or Apache-2.0-compatible material with recorded
provenance. Do not commit credentials or proprietary third-party SDKs.

## Agent skills

### Issue tracker

Track capability and contract work through OpenSpec under `openspec/`. See
`docs/agents/issue-tracker.md` for local wayfinding conventions.

### Triage labels

Use the five default triage role strings. See `docs/agents/triage-labels.md`.

### Domain docs

Use one root glossary and root ADR directory. See `docs/agents/domain.md` for
discovery rules and how these documents relate to OpenSpec.

### Testing and verification

Use the 6 domain suites under `crates/cadio-app/tests/` and layered `just` recipes;
see `docs/agents/testing.md` for change-to-test mapping and oracle rules.

## Change Impact Gate

Before finishing a change or opening a PR, run the mechanical gates that match what changed:

- **Always**: `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`.
- **Dependencies / Cargo.toml**: `just deny` (`cargo deny --offline check licenses bans sources`) and `just unused-deps`.
- **Governance scripts**: `just governance-test`.
- **Core / model / kernel / exchange / viewer / design**: `just test-fast` and `just clippy`.
- **UI / GPU / agent / DSL**: `just test-ui`, `just test-agent`, `just test-dsl`, and `just agent-demo` as applicable.

New or untouched Rust files must stay `<= 1,500` lines (`scripts/rust-source-size-baseline.txt`); baselined files may only shrink. Workspace crate dependencies must stay within `scripts/rust-dependency-baseline.txt` and `docs/architecture.md` (no windowing or GPU crate outside `cadio-app`).

## Operated runtime

Every PR description and verification summary must declare an explicit `Operated runtime:` line naming the host environment and verification surface actually exercised (for example: `Operated runtime: macOS arm64 (local Cargo + offline ratchets/unit tests) + GitHub Actions ubuntu-latest (Xvfb + Mesa lavapipe) / macos-latest`). Do not claim UI, GPU, or cross-platform verification that was not actually run.

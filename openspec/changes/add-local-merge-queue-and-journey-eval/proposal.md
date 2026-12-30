## Why

Serializing parallel agent development in Cadio through GitHub pull requests, full cross-OS PR CI, and asynchronous GitHub `@codex review` threads creates a delivery bottleneck while still allowing real user workflows—exact B-Rep kernel determinism, STEP round-trips, agent Unix-socket confinement, Design DSL lowering, native NSH+`wgpu` viewport behavior, and zero-rebuild release packaging—to drift between disjoint subsystem scripts. Meanwhile, building and Apple-notarizing rolling beta releases on every `push: main` causes continuous build cancellation and runner churn without an automated daily quality gate to promote verified betas to Stable.

## What Changes

Distinguishing the long-term capability target from this change's concrete deliverable:

- **Long-term target**: Fully autonomous multi-agent CAD delivery across ThinkSmart Systems repositories where local flagship blind reviews, single-writer Apple Silicon Merge Queues, live-LLM agent-benchmark scorecards, and continuous regression feedback govern every release with zero manual babysitting.
- **This change's deliverable**:
  - Codify Cadio's six canonical **Golden User Journeys (`C1`–`C6`)** as the single end-to-end acceptance north star across kernel modeling (`C1`), STEP exchange (`C2`), agent IPC & confinement (`C3`), typed Design DSL (`C4`), native NSH+`wgpu` viewport (`C5`), and packaging/promotion/CI invariants (`C6`).
  - Add unified Python 3 stdlib-only `just e2e` (`scripts/run_golden_e2e.py`) running deterministic `C1`–`C6` journeys against warm Cargo builds with `--no-tests=fail`, ANSI-safe zero-work guards, explicit OS/GPU scope tagging, and a structured JSON receipt.
  - Add unified Python 3 stdlib-only `just eval` (`scripts/run_eval_scorecard.py`) wrapping `scripts/kernel_eval.py` and `scripts/agent-bench/` (`scorer.py` / `eval_live.py` / `tasks.json`) with exact-SHA binary provenance, zero-tolerance hard redlines, bounded transient retry (`<= 1`), baseline non-regression comparison, opt-in live-LLM spend caps, canonical SHA-256 `Eval Receipt` verification (`verify-receipt`), contiguous auto-patch SemVer bumping (`next-version`), and Layer B regression-candidate export.
  - Specify the local flagship heterogeneous blind review policy, Apple Silicon single-writer Merge Queue (`batch <= 3`, core changes solo with diff-scoped mutants and ABBA benchmarks, `O(log N)` bisect), and isolated `cadio-dev` local binary split (implemented alongside in sibling scripts).
  - Switch `.github/workflows/release-beta.yml` to a non-cancelling hourly debounced cadence (`0 * * * *` + `workflow_dispatch`) backed by `scripts/check_beta_debounce.py`, add `.github/workflows/daily-eval-promote.yml` with idle no-op short-circuit and fail-closed cross-OS CI verification, extend `.github/workflows/promote-stable.yml` with `workflow_call` + exact-SHA `Eval Receipt` enforcement, enable contiguous auto-patch SemVer across `promote-release.py` and packagers, and harden `.github/workflows/ci.yml` with `--no-tests=fail` and fail-closed multi-commit `push: main` path classification.

## Impact

- **Repository workflows & scripts**: Updates `ci.yml`, `release-beta.yml`, `_release-build.yml`, `promote-stable.yml`, `promote-release.py`, `package-{macos,linux,windows}.py`, and `justfile`; adds `daily-eval-promote.yml`, `scripts/run_golden_e2e.py`, `scripts/run_eval_scorecard.py`, `scripts/check_beta_debounce.py`, and their offline `unittest` suites.
- **Core crate independence**: Adds zero new Rust crates, zero public Rust APIs, and zero runtime or third-party Python dependencies; `docs/architecture.md` crate dependency direction and `just arch-check` / `just ui-layering` remain untouched.
- **Release governance**: Preserves `CI required` as the required GitHub ruleset status check and keeps manual `promote-stable.yml` (`dry_run: true` default) and external contributor PR flows intact.

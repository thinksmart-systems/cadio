# Tasks

## Phase 1: Local Blind Review, Single-Writer Merge Queue & `cadio-dev`

- [ ] 1.1 Add local flagship heterogeneous blind review CLI (`scripts/blind_review.py`) enforcing `reviewer_family != builder_family`, flagship allowlist, read-only diff-only context, live-repro blockers only, and a 1–2 round cap, with negative-control unit tests.
- [ ] 1.2 Implement the local Apple Silicon single-writer Merge Queue (`scripts/merge_queue.py`) with FIFO branch intake, batching (`<= 3`), core-crate solo detection (`cadio-model`, `cadio-kernel`, `cadio-exchange`), warm `CARGO_TARGET_DIR` reuse, exact-SHA Layer B execution, fail-closed `O(log N)` bisect isolation, and linear fast-forward push to `origin/main`.
- [ ] 1.3 Add `just install-dev` (`scripts/install-dev-cli.sh`) installing the locally built binary to `~/.local/bin/cadio-dev` without overwriting the installed `stable` `cadio` binary, and wire diff-scoped `cargo-mutants` + core-solo ABBA benchmarks.

## Phase 2: Golden User Journeys (`C1`–`C6`) & Deterministic `just e2e`

- [x] 2.1 Codify Cadio's canonical `C1`–`C6` Golden User Journey specifications, observable contracts, OS/GPU scope tags, and negative controls under `openspec/changes/add-local-merge-queue-and-journey-eval/`.
- [x] 2.2 Implement stdlib-only `scripts/run_golden_e2e.py` (`just e2e`) building `cadio` and `blend_lab` once against warm `CARGO_TARGET_DIR`, enforcing `--no-tests=fail`, ANSI-safe executed-test-count zero-work guards, explicit OS/GPU scope tagging for `C5`, `--journey` filtering, `--dry-run`, and JSON receipt emission (`target/harness/e2e/receipt.json`), backed by `scripts/tests/test_golden_e2e.py`.
- [x] 2.3 Harden `.github/workflows/ci.yml` with `NEXTEST_NO_TESTS=fail`, explicit `--no-tests=fail` / doctest zero-work guards, and fail-closed multi-commit `push: main` linear path classification while preserving the `CI required` status check name.

## Phase 3: Debounced Hourly Beta, `just eval` Scorecard & Daily Eval-Gated Stable Promotion

- [x] 3.1 Implement `scripts/check_beta_debounce.py` and switch `.github/workflows/release-beta.yml` to a non-cancelling hourly schedule (`0 * * * *`) + `workflow_dispatch` with idle/ignored-path no-op short-circuiting and non-cancelling concurrency in `.github/workflows/_release-build.yml` (`RELEASE_PUBLISH_TOKEN || github.token`).
- [x] 3.2 Implement stdlib-only `scripts/run_eval_scorecard.py` (`just eval`) wrapping `scripts/kernel_eval.py`, `scripts/agent-bench/` (`scorer.py` / `eval_live.py` / `tasks.json`), and `scripts/agent-demo.py` with exact-SHA binary provenance verification, zero-tolerance hard redlines, bounded transient retry (`<= 1`), baseline non-regression delta, explicit opt-in live-LLM spend cap, SHA-256 `Eval Receipt` verification (`verify-receipt`), contiguous auto-patch SemVer bumping (`next-version`), and Layer B `C1`–`C6` regression-candidate export, backed by `scripts/tests/test_eval_scorecard.py`.
- [x] 3.3 Add `.github/workflows/daily-eval-promote.yml`, extend `.github/workflows/promote-stable.yml` with `workflow_call` + exact-SHA `Eval Receipt` enforcement, enable contiguous auto-patch SemVer validation in `scripts/promote-release.py` and `scripts/package-{macos,linux,windows}.py`, and verify all workflow/debounce/promotion invariants in `scripts/tests/test_release_promotion_workflows.py`.

## Phase 4: Verification & Archive Readiness

- [ ] 4.1 Run end-to-end verification (`just fast-check`, `just spec-check`, `just release-check`, `actionlint`, `just e2e --dry-run`, `just e2e --journey C1,C6`, and `just eval --dry-run`), recording checked commands, unchecked items, residual risk, and `Operated runtime:`.
- [ ] 4.2 After both Phase 1 (Merge Queue) and Phase 2–3 (Golden E2E & Daily Eval Promote) land on `main`, sync delta specs into `openspec/specs/` and archive this change under `openspec/changes/archive/YYYY-MM-DD-add-local-merge-queue-and-journey-eval/`.

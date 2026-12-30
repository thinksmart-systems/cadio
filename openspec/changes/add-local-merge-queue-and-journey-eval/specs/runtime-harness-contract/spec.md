## ADDED Requirements

### Requirement: Anchor deterministic E2E verification on Cadio Golden User Journeys (C1-C6)

`just e2e` (`scripts/run_golden_e2e.py`) SHALL execute deterministic Golden User Journeys `C1`–`C6` covering B-Rep kernel determinism (`C1`), STEP exchange (`C2`), agent IPC confinement (`C3`), Design DSL (`C4`), viewer/viewport (`C5`), and packaging/CI invariants (`C6`). It SHALL build binaries once against warm `CARGO_TARGET_DIR`, enforce ANSI-safe zero-work guards, tag OS/GPU scope explicitly, and emit a JSON receipt.

#### Scenario: A change passes unit tests but breaks a Golden User Journey or executes zero checks

- **WHEN** a candidate change breaks an observable end-to-end invariant in any selected journey `C1`–`C6`, or a runnable check executes zero tests
- **THEN** `just e2e` fails closed with non-zero exit status and records the failing journey and error in `target/harness/e2e/receipt.json`

#### Scenario: Headless Linux environment lacks GPU or display server for C5 native desktop checks

- **WHEN** `just e2e` runs `C5` on a host without Metal, active `DISPLAY`/`WAYLAND_DISPLAY`, or `xvfb-run`
- **THEN** `C5` still executes its cross-OS `cadio-viewer` tests (`executed_count >= 1`)
- **AND** records the GPU-dependent `cadio-app` suite explicitly as `os_scoped_skip` with its exact reason, keeping source fidelity, representation completeness, and platform consumer eligibility distinct

### Requirement: Gate daily Stable promotion with an exact-SHA Eval Scorecard and regression feedback loop

`just eval` (`scripts/run_eval_scorecard.py`) SHALL wrap `scripts/kernel_eval.py`, `scripts/agent-bench/`, and `scripts/agent-demo.py` across a 12-task `C1`–`C6` catalog against an exact-SHA `cadio` binary and emit a canonical SHA-256 `Eval Receipt`. It SHALL require affirmative binary-to-SHA provenance, zero-tolerance hard redlines, bounded retry (`<= 1`), `min_pass_rate >= 0.90`, baseline delta `<= 0.05`, and explicit live-LLM opt-in.

#### Scenario: Eval detects a hard redline, SHA mismatch, or quality regression

- **WHEN** `just eval` observes any hard-redline violation (`geometry_corruption`, `step_corruption`, `confinement_breach`, `process_hang`, `process_crash`, `ci_not_green`, `sha_mismatch`), budget overflow, or pass-rate/baseline regression failure
- **THEN** `just eval` emits a failing SHA-256 `Eval Receipt`, exits non-zero to block Stable promotion, and writes Layer B `C1`–`C6` regression candidates targeting `just e2e --journey <id>`

#### Scenario: Unattended invocation omits explicit paid-LLM opt-in

- **WHEN** `scripts/run_eval_scorecard.py` is invoked without `--dry-run`, `--offline`, `--runner`, or explicit `--live --i-accept-live-api-spend` with valid credentials and a positive `--max-budget-usd` cap
- **THEN** the scorecard refuses to make any paid LLM API call and exits non-zero

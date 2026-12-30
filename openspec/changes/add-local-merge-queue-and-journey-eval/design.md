# Design: Cadio Local Single-Writer Merge Queue, Golden Journeys (`C1`–`C6`) E2E & Daily Eval-Gated Stable Promotion

## Architecture Overview

```text
[Parallel Worktrees / Agents]
        |  Layer A (<15s): just fast-check + just verify-fast
        v
[Local Flagship Heterogeneous Blind Review]
        |  - Read-only isolated context (diff + C1-C6 + docs/architecture.md)
        |  - Flagship reviewer allowlist; reviewer_family != builder_family
        |  - Live-repro / hard-invariant blockers only; 1-2 rounds max
        v
[Local Single-Writer Merge Queue (Apple Silicon)]
        |  - Sole writer to main; linear history (no merge commits, no force-push)
        |  - Normal changes: batch <= 3; core changes (cadio-model/cadio-kernel/cadio-exchange): solo
        |  - Exact-SHA Layer B (warm CARGO_TARGET_DIR):
        |      * static/governance/spec/arch checks + zero-work guards
        |      * diff-scoped mutation testing (cargo-mutants --in-diff)
        |      * deterministic C1-C6 E2E (just e2e)
        |      * interleaved ABBA perf/RAM benchmark (core changes)
        |  - Fail-closed + O(log N) bisect: bounce faulty change, land clean ones
        |  - Fast-forward push origin main + update ~/.local/bin/cadio-dev
        v
[GitHub Actions on push: main (Async Cross-OS Safety Net)]
        |  - Linux + macOS + STEP transfer verification (CI required preserved)
        |  - Hourly debounced release-beta.yml (0 * * * *, non-cancelling, idle no-op skip)
        v
[Daily Eval Gate -> Auto-Promote Stable (daily-eval-promote.yml)]
        |  - Pin latest rolling beta/beta-v2.json CANDIDATE_SHA (channel_neutral=true)
        |  - Short-circuit with zero macOS/LLM spend if CANDIDATE_SHA == latest stable SHA
        |  - Fail closed unless cross-OS push CI (ci.yml) is green on exact CANDIDATE_SHA
        |  - Download exact-SHA signed/notarized beta archive from immutable v<beta> release
        |  - Run Layer C Eval Scorecard (just eval) -> canonical SHA-256 Eval Receipt
        |  - Zero-tolerance hard redlines + pass_rate >= 0.90 + baseline delta <= 0.05
        |  - Pass -> contiguous auto-patch SemVer handoff to promote-stable.yml (workflow_call)
        |  - Fail -> block promotion and export Layer B C1-C6 regression candidates
```

This change preserves the crate dependency direction in `docs/architecture.md` verbatim (`cadio-model` and `cadio-viewer` zero workspace deps; `cadio-kernel -> cadio-model`; `cadio-exchange -> cadio-kernel, cadio-model`; `cadio-design -> cadio-exchange, cadio-kernel, cadio-model`; windowing/GPU confined strictly to `cadio-app`). All new automation lives in stdlib-only Python 3 scripts under `scripts/` and GitHub Actions workflows without adding speculative crates or public Rust APIs.

## 1. Cadio Golden User Journeys (`C1`–`C6`)

Every deterministic E2E check (`just e2e`) and daily release-qualification evaluation (`just eval`) maps to six extensible Golden User Journeys that keep source fidelity, representation completeness, and consumer eligibility explicitly separated:

| ID | Journey | Real Entrypoint / Substrate | Core Observable Contract | Scope |
| :--- | :--- | :--- | :--- | :--- |
| `C1` | Exact B-Rep kernel modeling, booleans, fillets & Blend Lab | `cadio-model` + `cadio-kernel` tests (`determinism`, `solid_boolean`, `fillet_four_body`, `blend_lab`) + `scripts/kernel_eval.py` over `blend_lab` | Byte-for-byte deterministic topology/entity IDs, closed-form volume/area accuracy, explicit cellular boolean refusals, and Blend Lab G0/G1/replay invariants executed without proprietary kernels | `cross-os` |
| `C2` | STEP & neutral CAD exchange round-trip fidelity | `cadio-exchange` (`step`, `step_ap242`, `assembly`, `proptest_step_roundtrip`) | Exact analytic + rational B-spline STEP round-trip, shared-definition assembly occurrences/BOM without body copying, and explicit `StepError::Unsupported` / cross-unit refusals | `cross-os` |
| `C3` | Agent Unix-socket / MCP command surface & `allow_paths` confinement | Compiled `cadio` binary + `cadio-app --test agent` + `scripts/agent-demo.py` + `scripts/agent-bench/scorer.py --mode validate-manifest` | Real `cadio agent serve` / `cadio agent call` and MCP session: closed-form volume, PNG capture, STL export, fail-closed `path_refused` (exit 1, zero external writes), complete revision-tracked journal, and frozen 30-task benchmark manifest validity | `cross-os` |
| `C4` | Typed Design DSL compilation, rules & multi-SKU configurations | `cadio-design` (`eval_dsl`, `configurations`, `rules`, `export`) + `cadio-app --test dsl` | Deterministic Rust design-source lowering to Document Program, persistent feature identity across edits, rule-gated export, and multi-SKU configuration evaluation independent of windowing or cloud state | `cross-os` |
| `C5` | Native NSH + `wgpu` desktop viewport & GPU display contracts | `cadio-viewer` (`camera`, `frame`, `pick`, `select`) + `cadio-app --test ui_ux --test gpu_display` | Host-neutral viewer math always runs cross-OS; native NSH+`wgpu` camera framing, per-pixel GPU identity picking, 4 display modes, depth occlusion, and HiDPI scaling run wherever Metal/Vulkan/Xvfb display is available, and otherwise record an explicit `os_scoped_skip` (never a silent pass) | `cross-os+gpu-display` |
| `C6` | Packaging, zero-rebuild promotion & zero-work CI invariants | `test_release_publish.py`, `test_promote_release.py`, `test_release_promotion_workflows.py`, `tools/cadio-installer` tests | Multi-OS channel-neutral archive verification, Apple Developer ID signing/notary audit proofs, contiguous auto-patch SemVer promotion, hourly beta debounce, and fail-closed zero-work guards | `cross-os` |

## 2. Three-Layer Verification Split

- **Layer A — Inner Loop (`<15s`, Builder local)**: `just fast-check` and `just verify-fast`.
- **Layer B — Local Merge Queue Gate (exact SHA, deterministic, zero LLM spend)**:
  1. Repository static, architecture, AST, OpenSpec, and governance checks plus **zero-work guards** (`--no-tests=fail`, ANSI-safe executed-test-count parsing, fail-closed multi-commit diff classification).
  2. **Diff-scoped mutation testing** (`cargo-mutants --in-diff`) targeting only touched functions.
  3. **`just e2e`**: builds `cadio` and `blend_lab` once against warm `CARGO_TARGET_DIR`, runs `C1`–`C6` deterministically with per-check `executed_count >= 1` zero-work guards, and writes `target/harness/e2e/receipt.json`.
  4. **Interleaved ABBA benchmarks** on core solo changes (`cadio-model`, `cadio-kernel`, `cadio-exchange`).
- **Layer C — Daily Eval Gate (`just eval`, async, gates Stable promotion)**:
  - Runs `scripts/run_eval_scorecard.py` against the exact-SHA signed/notarized `beta` binary downloaded from immutable `v<beta_version>`.
  - Covers a 12-task catalog spanning `C1`–`C6` backed by `scripts/kernel_eval.py`, `scripts/agent-bench/` (`scorer.py` deterministic offline replay or opt-in paid live-LLM `eval_live.py` with hard `--max-budget-usd` cap), `scripts/agent-demo.py`, and exact-SHA binary provenance verification.
  - Emits a canonical SHA-256 **Eval Receipt** (`kind: "cadio-eval-receipt"`) verified fail-closed by `promote-stable.yml`.
  - **Hard redlines (zero tolerance)**: `geometry_corruption`, `step_corruption`, `confinement_breach`, `process_hang`, `process_crash`, `ci_not_green`, `sha_mismatch`.
  - **Quality thresholds**: bounded transient retry (`<= 1`, never retrying hard redlines), `pass_rate >= 0.90`, and `regression_delta <= 0.05` vs prior verified Stable baseline receipt.
  - Any failure exports `regression-candidates.json` (`kind: "cadio-e2e-regression-candidates"`) mapped directly to Layer B `just e2e --journey <C1..C6>` test stubs.

## 3. Local Flagship Heterogeneous Blind Review & Binary Split

- **Flagship Heterogeneous Blind Review**: Reviewer must come from an explicit flagship allowlist with `reviewer_family != builder_family`, runs strictly read-only without builder transcript history, and blocks only on reproducible defects, hard-invariant violations, or broken `C1`–`C6` contracts (capped at 1–2 rounds).
- **Local Binary Split (`cadio` vs `cadio-dev`)**: Maintainers keep their installed signed `stable` `cadio` binary untouched while `just install-dev` / Merge Queue landings update `~/.local/bin/cadio-dev` from warm builds.

## 4. Debounced Hourly Beta & Contiguous Auto-Patch Stable Promotion

- `release-beta.yml` switches from `push: main` (`cancel-in-progress: true`) to hourly `schedule: "0 * * * *"` + `workflow_dispatch` with `cancel-in-progress: false`. `scripts/check_beta_debounce.py` compares `HEAD` against published `beta/beta-v2.json` and skips idle or docs/website-only hours on Ubuntu before any macOS/Windows/Linux build runner starts—while never ignoring compiled/embedded paths (`crates/`, `tools/cadio-installer/`, `skills/`, `fixtures/`).
- `_release-build.yml` serializes target builds per channel (`cancel-in-progress: false`) and shares a `release-publish` non-cancelling concurrency group with `promote-stable.yml`, supporting `secrets.RELEASE_PUBLISH_TOKEN || github.token`.
- Auto-patch SemVer advances contiguously from `Cargo.toml [workspace.package].version` across existing `vX.Y.Z` tags (`release-beta.yml` computes the next untagged patch; `package-{macos,linux,windows}.py` and `promote-release.py` verify every prior patch tag exists with zero gaps), allowing `daily-eval-promote.yml` to promote `v0.1.2`, `v0.1.3`, ... cleanly without manual `Cargo.toml` bump commits while preserving fail-closed rejection of non-contiguous jumps.

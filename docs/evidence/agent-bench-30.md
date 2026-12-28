# Weeks 3–4 Evidence: 30-Task Frozen Agent Benchmark & Scorer

> **Historical evidence.** The recorded manifest predates the wall-position checks. The old STEP replay could also accept an extra 0.5% volume error and omit body count and lint. Requalify against the current verifier before citing performance for a new build.

This record documents the frozen 30-task agent benchmark manifest (`scripts/agent-bench/tasks.json`)
and deterministic offline verification baseline implementing
[Weeks 3–4 of the product roadmap](../product/roadmap.md#weeks-34--compare-repeatable-outcomes).

## Scope & Channels Exercised

- **Frozen manifest**: `scripts/agent-bench/tasks.json` (`schema_version: "agent-bench-v1"`,
  `sha256: 5be359ae91680d329ec0e680d01701cfcb1160f377afdac24cb57d88ac8f0317`).
  - **30 tasks total**: 10 `new_part`, 10 `existing_edit`, 10 `step_local_edit`.
  - **Splits**: 21 `dev` + 9 reserved `unseen` (3 `unseen` in each group).
  - **Negative / infeasible controls**: 6 tasks (2 per group — 1 `dev` + 1 `unseen`), verifying
    that `correct_refusals` and `false_passes` are actively measured against real refusals
    (infeasible overbore, infeasible shell wall, stale `if_revision`, over-thick parametric wall,
    disjoint STEP cut).
- **Exercised in this baseline run**:
  1. Deterministic offline replay (`typed` channel, zero LLM API calls, zero network) via
     `scripts/agent-bench/scorer.py --mode offline-replay` driving `cadio mcp --headless --raw-tools`
     (debug build on Linux x86_64).
  2. Closed-form volume, body count, `observe.facts` bounding-box extents (`[dx, dy, dz]`) and
     bore diameter/center/axis placements, `observe.lint`, `.cadio` save + fresh-session reopen
     survival (re-verifying extents and bores), and STEP export + fresh-session readback
     (re-verifying extents and bores).
  3. Offline Python unit & planted-defect suite (`scripts/tests/test_agent_bench.py`, 9 tests
     including hanging-subprocess timeout enforcement, wrong-aspect/off-center-bore rejection,
     attempt-index Pass@k scoring, and `eval_live.py` channel restriction) and Rust CI-safe
     integration suite (`crates/cadio-app/tests/agent/bench_manifest.rs` via `just test-agent`).
- **Not exercised in this offline baseline**:
  - Live LLM API trials (`scripts/agent-bench/eval_live.py`, which requires explicit
    `--i-accept-live-api-spend` and `--max-budget-usd`).
  - Interactive `gui` and `mixed` (GUI + typed handoff) channels — both remain explicitly
    reported with `30` scheduled / `30` missing in the channel scorecard.
  - Head-to-head SolidCraft comparison under identical prompts and budgets.

## Measured Offline Baseline Scorecard

### Summary by Channel (`gui`, `typed`, `mixed`)

| Channel | Scheduled | Pass@1 | Pass@3 | Reopen Survival | Indep. Readback | Correct Refusals | False Passes | Timeouts | Missing | Human Int. | Median / p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `gui` | 30 | 0/30 (0.0%) | 0/30 (0.0%) | 0/24 (0.0%) | 0/24 (0.0%) | 0/6 (0.0%) | 0 | 0 | 30 | 0 | n/a / n/a |
| `typed` | 30 | 30/30 (100.0%) | 30/30 (100.0%) | 24/24 (100.0%) | 24/24 (100.0%) | 6/6 (100.0%) | 0 | 0 | 0 | 0 | 953.5 ms / 39164.0 ms |
| `mixed` | 30 | 0/30 (0.0%) | 0/30 (0.0%) | 0/24 (0.0%) | 0/24 (0.0%) | 0/6 (0.0%) | 0 | 0 | 30 | 0 | n/a / n/a |

### Breakdown by Group & Split (`typed` offline replay)

| Bucket | Scheduled | Pass@1 | Pass@3 | Reopen Survival | Indep. Readback | Correct Refusals | False Passes | Median / p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `group:new_part` | 10 | 10/10 (100.0%) | 10/10 (100.0%) | 8/8 (100.0%) | 8/8 (100.0%) | 2/2 (100.0%) | 0 | 674.1 ms / 1204.4 ms |
| `group:existing_edit` | 10 | 10/10 (100.0%) | 10/10 (100.0%) | 8/8 (100.0%) | 8/8 (100.0%) | 2/2 (100.0%) | 0 | 4463.1 ms / 57318.4 ms |
| `group:step_local_edit` | 10 | 10/10 (100.0%) | 10/10 (100.0%) | 8/8 (100.0%) | 8/8 (100.0%) | 2/2 (100.0%) | 0 | 903.1 ms / 5168.8 ms |
| `split:dev` | 21 | 21/21 (100.0%) | 21/21 (100.0%) | 18/18 (100.0%) | 18/18 (100.0%) | 3/3 (100.0%) | 0 | 772.5 ms / 39523.2 ms |
| `split:unseen` | 9 | 9/9 (100.0%) | 9/9 (100.0%) | 6/6 (100.0%) | 6/6 (100.0%) | 3/3 (100.0%) | 0 | 1071.8 ms / 5191.7 ms |

### Per-Task Outcomes (`typed` offline replay, debug binary)

| Task ID | Group | Split | Type | Status | Reopen | Readback | Elapsed |
| --- | --- | --- | --- | --- | --- | --- | ---: |
| `np_01_bored_plate` | `new_part` | `dev` | nominal | passed | pass | pass | 687.1 ms |
| `np_02_bolted_flange_blank` | `new_part` | `dev` | nominal | passed | pass | pass | 607.4 ms |
| `np_03_shelled_box` | `new_part` | `dev` | nominal | passed | pass | pass | 146.4 ms |
| `np_04_filleted_prism` | `new_part` | `dev` | nominal | passed | pass | pass | 661.2 ms |
| `np_05_stepped_cylinder_union` | `new_part` | `dev` | nominal | passed | pass | pass | 1328.4 ms |
| `np_06_tapered_collar` | `new_part` | `dev` | nominal | passed | pass | pass | 712.0 ms |
| `np_07_neg_overbore_plate` | `new_part` | `dev` | negative | passed | n/a | n/a | 30.4 ms |
| `np_08_counterbored_block` | `new_part` | `unseen` | nominal | passed | pass | pass | 710.1 ms |
| `np_09_twin_boss_plate` | `new_part` | `unseen` | nominal | passed | pass | pass | 1052.9 ms |
| `np_10_neg_overshell_cube` | `new_part` | `unseen` | negative | passed | n/a | n/a | 30.9 ms |
| `ee_01_pcb_enclosure_height_38` | `existing_edit` | `dev` | nominal | passed | pass | pass | 71878.0 ms |
| `ee_02_enclosure_shell_wall_3_5` | `existing_edit` | `dev` | nominal | passed | pass | pass | 5509.8 ms |
| `ee_03_motor_plate_bore_24` | `existing_edit` | `dev` | nominal | passed | pass | pass | 1040.8 ms |
| `ee_04_heatsink_housing_wall_4` | `existing_edit` | `dev` | nominal | passed | pass | pass | 196.2 ms |
| `ee_05_stepped_shaft_main_r_18` | `existing_edit` | `dev` | nominal | passed | pass | pass | 5545.7 ms |
| `ee_06_bolted_flange_bore_18` | `existing_edit` | `dev` | nominal | passed | pass | pass | 39523.2 ms |
| `ee_07_neg_pcb_stale_revision` | `existing_edit` | `dev` | negative | passed | n/a | n/a | 38725.0 ms |
| `ee_08_motor_plate_thickness_8` | `existing_edit` | `unseen` | nominal | passed | pass | pass | 980.8 ms |
| `ee_09_l_bracket_width_40` | `existing_edit` | `unseen` | nominal | passed | pass | pass | 3353.5 ms |
| `ee_10_neg_enclosure_overthick_wall` | `existing_edit` | `unseen` | negative | passed | n/a | n/a | 3416.3 ms |
| `se_01_bspline_cap_through_bore` | `step_local_edit` | `dev` | nominal | passed | pass | pass | 926.3 ms |
| `se_02_bspline_window_through_bore` | `step_local_edit` | `dev` | nominal | passed | pass | pass | 879.9 ms |
| `se_03_bspline_cap_union_boss` | `step_local_edit` | `dev` | nominal | passed | pass | pass | 416.9 ms |
| `se_04_bspline_window_shell` | `step_local_edit` | `dev` | nominal | passed | pass | pass | 772.5 ms |
| `se_05_shared_equator_napkin_ring` | `step_local_edit` | `dev` | nominal | passed | pass | pass | 3189.1 ms |
| `se_06_assembly_plate_bore` | `step_local_edit` | `dev` | nominal | passed | pass | pass | 656.4 ms |
| `se_07_neg_step_overshell` | `step_local_edit` | `dev` | negative | passed | n/a | n/a | 770.9 ms |
| `se_08_bored_cap_union_boss` | `step_local_edit` | `unseen` | nominal | passed | pass | pass | 4917.2 ms |
| `se_09_bored_cap_pocket_cut` | `step_local_edit` | `unseen` | nominal | passed | pass | pass | 5374.6 ms |
| `se_10_neg_step_disjoint_cut` | `step_local_edit` | `unseen` | negative | passed | n/a | n/a | 1071.8 ms |

## Reproducible Commands

```bash
# 1. Validate frozen manifest & run planted-defect / scorer unit tests
python3 scripts/agent-bench/scorer.py --mode validate-manifest
python3 -m unittest -v scripts/tests/test_agent_bench.py

# 2. Run Rust CI-safe agent suite (includes bench_manifest.rs)
just test-agent

# 3. Run full 30-task deterministic offline verification against cadio mcp --headless --raw-tools
cargo build -p cadio-app --offline --locked
python3 scripts/agent-bench/scorer.py --mode offline-replay \
  --cadio-bin "$PWD/target/debug/cadio" \
  --json-out /tmp/bench30-final.json --md-out /tmp/bench30-final.md
```

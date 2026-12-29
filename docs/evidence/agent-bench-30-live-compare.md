# Weeks 3–4 Live LLM Comparison: Cadio vs SolidCraft (30 Frozen Tasks)

> **Historical run with the v1 verifier.** It could combine body count and dimensions from different readers, relax task tolerances and accept a same-volume change after reopening. The false-pass count covers negative controls only. Keep these results separate from v2/v4 trials. Regrading requires the original native and STEP files. See [agent-bench-30-live-compare-v4.md](agent-bench-30-live-compare-v4.md) for the subsequent `2026-12-29` `agent-bench-scorecard-v4` run on `f521f6f8` with independent OCCT readback.

- **Generated (UTC)**: `2026-12-22T05:52:39Z`
- **Manifest**: `scripts/agent-bench/tasks.json` (`30` tasks, `3` trials/task)
- **Agent / Model**: `pi` CLI (`auto/deepseek-v4.1-flash`, `--no-extensions --thinking low`)
- **Total Spend**: `$0.9374` (budget cap `$8.50`)
- **Fairness note**: `new_part` (10) and `step_local_edit` (10) are 100% symmetric; on `existing_edit` (10), Cadio opens native parametric `.cadio` while SolidCraft receives the exact pre-exported `.step` baseline (`ee_07_neg_pcb_stale_revision` is a Cadio-specific `if_revision` concurrency check).

## Overall Scorecard (Fixed Denominator)

| Metric | Cadio | SolidCraft |
| --- | ---: | ---: |
| Pass@1 | 26/30 (86.7%) | 26/30 (86.7%) |
| Pass@3 | 28/30 (93.3%) | 28/30 (93.3%) |
| Reopen survival (nominal) | 22/24 | 22/24 |
| Independent readback (nominal) | 22/24 | 22/24 |
| Correct refusals (negative controls) | 6/6 | 6/6 |
| False passes | 0 | 0 |
| Timeouts (trial count) | 1 | 9 |
| Median / p95 elapsed (ms) | 41230.8 / 108342.3 | 56933.9 / 180011.2 |
| Total API spend (USD) | `$0.3637` | `$0.5737` |

## Breakdown by Group & Split

| Slice | Cadio Pass@1 | Cadio Pass@3 | SolidCraft Pass@1 | SolidCraft Pass@3 |
| --- | ---: | ---: | ---: | ---: |
| group `new_part` | 10/10 (100%) | 10/10 (100%) | 9/10 (90%) | 9/10 (90%) |
| group `existing_edit` | 9/10 (90%) | 10/10 (100%) | 9/10 (90%) | 10/10 (100%) |
| group `step_local_edit` | 7/10 (70%) | 8/10 (80%) | 8/10 (80%) | 9/10 (90%) |
| split `dev` | 20/21 (95%) | 21/21 (100%) | 18/21 (86%) | 19/21 (90%) |
| split `unseen` | 6/9 (67%) | 7/9 (78%) | 8/9 (89%) | 9/9 (100%) |

## Per-Task Matrix (Pass@1 / Pass@3)

| Task | Group | Split | Neg | Cadio (a1/a2/a3) | SolidCraft (a1/a2/a3) |
| --- | --- | --- | --- | --- | --- |
| `np_01_bored_plate` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ TO ✓ |
| `np_02_bolted_flange_blank` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_03_shelled_box` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_04_filleted_prism` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_05_stepped_cylinder_union` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✗ ✗ ✗ |
| `np_06_tapered_collar` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_07_neg_overbore_plate` | `new_part` | `dev` | yes | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_08_counterbored_block` | `new_part` | `unseen` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_09_twin_boss_plate` | `new_part` | `unseen` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_10_neg_overshell_cube` | `new_part` | `unseen` | yes | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_01_pcb_enclosure_height_38` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✓ TO TO |
| `ee_02_enclosure_shell_wall_3_5` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | TO TO ✓ |
| `ee_03_motor_plate_bore_24` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_04_heatsink_housing_wall_4` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_05_stepped_shaft_main_r_18` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_06_bolted_flange_bore_18` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_07_neg_pcb_stale_revision` | `existing_edit` | `dev` | yes | ✓ ✓ ✓ | ✓ TO TO |
| `ee_08_motor_plate_thickness_8` | `existing_edit` | `unseen` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_09_l_bracket_width_40` | `existing_edit` | `unseen` | no | ✓ ✓ ✓ | ✓ TO ✓ |
| `ee_10_neg_enclosure_overthick_wall` | `existing_edit` | `unseen` | yes | ✗ ✓ ✓ | ✓ ✓ ✓ |
| `se_01_bspline_cap_through_bore` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_02_bspline_window_through_bore` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_03_bspline_cap_union_boss` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_04_bspline_window_shell` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_05_shared_equator_napkin_ring` | `step_local_edit` | `dev` | no | TO ✓ ✓ | ✓ ✓ ✓ |
| `se_06_assembly_plate_bore` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✗ ✗ TO |
| `se_07_neg_step_overshell` | `step_local_edit` | `dev` | yes | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_08_bored_cap_union_boss` | `step_local_edit` | `unseen` | no | ✗ ✗ ✗ | ✓ ✓ ✓ |
| `se_09_bored_cap_pocket_cut` | `step_local_edit` | `unseen` | no | ✗ ✗ ✗ | ✗ ✗ ✓ |
| `se_10_neg_step_disjoint_cut` | `step_local_edit` | `unseen` | yes | ✓ ✓ ✓ | ✓ ✓ ✓ |

## Failure Root-Cause Analysis

### Cadio (28/30 Pass@3, 26/30 Pass@1)
- **`se_08_bored_cap_union_boss` & `se_09_bored_cap_pocket_cut` (all 3 attempts each — REAL INTEROP GAP)**: Cadio constructed the exact target volume to 16 significant digits (`1765.2571342915917 mm³` and `1557.2578439636009 mm³`), correct body count, extents, and `.cadio` reopen survival, **but failed `independent_readback`** — neither Open CASCADE (`check-step-transfer`) nor SolidCraft (`solidcraft-cli eval`) read back a valid closed solid from Cadio's re-exported STEP on `bored-bspline-cap.step` after a local boolean edit.
- **`ee_10_neg_enclosure_overthick_wall` (a1 only; passed a2 & a3)**: On attempt 1, the agent left the geometry intact (`38250.0 mm³`) without writing `refusal.json`; passed cleanly on attempts 2 and 3.
- **`se_05_shared_equator_napkin_ring` (a1 timeout; passed a2 & a3)**: Attempt 1 hit the 180s timeout; passed cleanly on attempts 2 and 3.

### SolidCraft (28/30 Pass@3, 26/30 Pass@1)
- **`np_05_stepped_cylinder_union` (all 3 attempts)**: Consistent volume mismatch (`4561.59 mm³` vs expected `4674.69 mm³`) across all 3 attempts.
- **`se_06_assembly_plate_bore` (a1 & a2 wrong volume, a3 timeout)**: Exported both assembly plates (`3748.67 mm³ = 2 × 1874.34 mm³`) instead of the single edited plate definition (`1874.34 mm³`).
- **Latency & timeouts**: 9 trial timeouts across 90 trials (vs 1 for Cadio), median 56.9s vs Cadio's 41.2s, and `$0.5737` spend vs Cadio's `$0.3637`.

## Historical invocation (current verifier uses a fresh checkpoint)

```bash
python3 scripts/agent-bench/eval_pi_compare.py \
  --cadio-bin target/release/cadio \
  --occt-bin /path/to/check-step-transfer \
  --split all --trials 3 --workers 8 --timeout-sec 180 --thinking low \
  --i-accept-live-api-spend --max-budget-usd 8.5 \
  --checkpoint-jsonl /tmp/live_compare_30x3.jsonl \
  --json-out /tmp/live_compare_30x3.json \
  --md-out docs/evidence/agent-bench-30-live-compare.md
```


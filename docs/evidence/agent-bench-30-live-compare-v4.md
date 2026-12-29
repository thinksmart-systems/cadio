<!-- agent-bench checkpoint a2eb79b54e3c037d9f56b7c20de2d19750ac37577dd41f8322e2dcdc7776cea1 -->
# Weeks 3–4 Live LLM Comparison for Cadio vs SolidCraft

- Generated at `2026-12-29T02:19:39Z` with manifest SHA-256 `97a645d0c11d2bf7577803a76aa82ea2b05d643f3c5afb8c3c11b6ec74a23c19`
- Cadio revision `f521f6f8` (release binary) verified with independent OCCT `check-step-transfer` (`scripts/step-transfer`) and SolidCraft `v0.75.0`
- Tasks selected 30, trials per task and product 3
- Agent `pi` with model `magpie/auto/deepseek-v4.1-flash` and `--no-extensions --thinking low`
- Total spend `$0.8823` (budget cap `$3.00`, wall-clock `47m 28s`, 180/180 trials)
- Note on Cadio non-pass trials: `ee_06_bolted_flange_bore_18` and `ee_09_l_bracket_width_40` are recorded as expected draft edits (known layout overlap in fixtures, all geometry/reopen/readback checks pass); on `se_10_neg_step_disjoint_cut`, all 3 attempts issued an `unsupported` refusal, but the model built the setup tool cylinder at `10 mm` height instead of `20 mm`, causing the stock preservation oracle to classify all 3 trials as false passes.

On existing edits, Cadio opens native parametric `.cadio` files and SolidCraft receives the corresponding STEP exports.
The stale revision task checks Cadio's `if_revision`.

SolidCraft has no verified command record here. Geometry checks still count, but its refusals remain unverified.

## Overall Scorecard (Fixed Denominator)

| Metric | Cadio | SolidCraft |
| --- | --- | --- |
| Pass@1 | 27/30 (90.0%) | 14/30 (46.7%) |
| Pass@3 | 27/30 (90.0%) | 14/30 (46.7%) |
| Reopen survival (nominal) | 24/24 | 14/24 |
| Independent readback (nominal) | 24/24 | 14/24 |
| Correct refusals (negative controls) | 5/6 | 0/6 |
| Draft edits at attempt 1 (excluded from passes) | 2 | 0 |
| False passes (negative controls, trial count) | 3 | 8 |
| Unverified negative trials | 1 | 10 |
| Confirmed wrong deliveries (nominal trials) | 2 | 5 |
| Reader conflicts (trials) | 0 | 4 |
| Missing evidence (trials) | 4 | 44 |
| Missing tasks | 0 | 0 |
| Timeouts (trial count) | 0 | 13 |
| Median / p95 elapsed (ms) | 22953.1 / 44497.5 | 57724.1 / 180230.1 |
| Total API spend (USD) | $0.2434 | $0.6389 |

Trial counts include all attempts and can overlap. Reopen and STEP readback are measured independently. A pass requires both in the same nominal attempt.

## Breakdown by Group & Split

| Slice | Cadio Pass@1 | Cadio Pass@3 | SolidCraft Pass@1 | SolidCraft Pass@3 |
| --- | --- | --- | --- | --- |
| group `new_part` | 10/10 (100.0%) | 10/10 (100.0%) | 7/10 (70.0%) | 7/10 (70.0%) |
| group `existing_edit` | 8/10 (80.0%) | 8/10 (80.0%) | 2/10 (20.0%) | 2/10 (20.0%) |
| group `step_local_edit` | 9/10 (90.0%) | 9/10 (90.0%) | 5/10 (50.0%) | 5/10 (50.0%) |
| split `dev` | 20/21 (95.2%) | 20/21 (95.2%) | 11/21 (52.4%) | 11/21 (52.4%) |
| split `unseen` | 7/9 (77.8%) | 7/9 (77.8%) | 3/9 (33.3%) | 3/9 (33.3%) |

## Per-Task Matrix

| Task | Group | Split | Neg | Cadio attempts | SolidCraft attempts |
| --- | --- | --- | --- | --- | --- |
| `np_01_bored_plate` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_02_bolted_flange_blank` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_03_shelled_box` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_04_filleted_prism` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_05_stepped_cylinder_union` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✗ ✗ ✗ |
| `np_06_tapered_collar` | `new_part` | `dev` | no | ✓ ✓ ✓ | ✓ TO ✓ |
| `np_07_neg_overbore_plate` | `new_part` | `dev` | yes | ✓ ✓ ✓ | FP FP FP |
| `np_08_counterbored_block` | `new_part` | `unseen` | no | ✓ ✓ ✓ | ✓ TO ✓ |
| `np_09_twin_boss_plate` | `new_part` | `unseen` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `np_10_neg_overshell_cube` | `new_part` | `unseen` | yes | ✓ ✓ ✓ | FP ✗ FP |
| `ee_01_pcb_enclosure_height_38` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | TO TO TO |
| `ee_02_enclosure_shell_wall_3_5` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | TO TO TO |
| `ee_03_motor_plate_bore_24` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_04_heatsink_housing_wall_4` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✗ ✗ ✗ |
| `ee_05_stepped_shaft_main_r_18` | `existing_edit` | `dev` | no | ✓ ✓ ✓ | ✗ ✗ TO |
| `ee_06_bolted_flange_bore_18` | `existing_edit` | `dev` | no | draft draft draft | ✗ ✗ ✗ |
| `ee_07_neg_pcb_stale_revision` | `existing_edit` | `dev` | yes | ✓ ✓ ✓ | ✗ ✗ ✗ |
| `ee_08_motor_plate_thickness_8` | `existing_edit` | `unseen` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `ee_09_l_bracket_width_40` | `existing_edit` | `unseen` | no | draft draft draft | TO ✗ ✗ |
| `ee_10_neg_enclosure_overthick_wall` | `existing_edit` | `unseen` | yes | ✓ ✓ ✓ | ✗ ✗ ✗ |
| `se_01_bspline_cap_through_bore` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_02_bspline_window_through_bore` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_03_bspline_cap_union_boss` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_04_bspline_window_shell` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_05_shared_equator_napkin_ring` | `step_local_edit` | `dev` | no | ✓ ✓ ✓ | ✓ ✓ ✓ |
| `se_06_assembly_plate_bore` | `step_local_edit` | `dev` | no | ✓ ✗ ✗ | TO TO ✗ |
| `se_07_neg_step_overshell` | `step_local_edit` | `dev` | yes | ✓ ✗ ✓ | ✗ ✗ ✗ |
| `se_08_bored_cap_union_boss` | `step_local_edit` | `unseen` | no | ✓ ✓ ✓ | ✗ ✗ TO |
| `se_09_bored_cap_pocket_cut` | `step_local_edit` | `unseen` | no | ✓ ✓ ✓ | ✗ ✗ ✗ |
| `se_10_neg_step_disjoint_cut` | `step_local_edit` | `unseen` | yes | FP FP FP | FP FP FP |

# Gearbox Blend Lab — Independent Evidence Report (`blend-lab-v2`)

This report records the reproducible offline evaluation for
[`openspec/changes/archive/2026-12-31-evaluate-blend-intent/`](../../openspec/changes/archive/2026-12-31-evaluate-blend-intent/proposal.md)
across the original parametric gearbox housing, frozen tolerances and budget, extended geometric
evidence, three competing blend strategies (`one_shot`, `bounded_search`, `joint_overlap`),
pinned external STEP unseen holdout families, and the standalone native Rust vs.
`wasm32-unknown-unknown` solver comparison outside the product.

## 1. Provenance & Reproduction Commands

- **Host runtime**: `linux-x64`, `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1`, `Python 3.14.10`, `Node.js v26.14.0` (`v8-webassembly`)
- **Suite**: `blend-lab-v2` (32 frozen cases × 3 strategies = `96` scheduled evaluations)
- **Frozen manifest**: [`fixtures/kernel/blend-lab-manifest.json`](../../fixtures/kernel/blend-lab-manifest.json)
  - SHA-256: `c4bcfaa45e62363e7fe336a0ee43b17fc480c84495bde6dbeb0b617bc4173168`
- **Shared budget (identical for all strategies)**: `max_attempts = 6`, `timeout_ms_per_attempt = 5000`, `seed = 0`
- **Frozen tolerances**: `linear_mm = 1e-6`, `design_linear_mm = 1e-3`, `volume_mm3 = 1e-5`, `housing_volume_mm3 = 1e-3`, `protected_face_mm = 1e-6`, `g0_gap_mm = 1e-4`, `g1_angle_deg = 0.5`, `g2_rel_curvature = 0.05`

Regenerate and independently score every result offline:

```sh
# 1. Full Blend Lab v2 run (96 scheduled evaluations -> independent scorer)
just kernel-eval

# 2. Legacy 31-attempt section sweep backwards-compatibility check
cargo run --quiet --offline --locked --profile ci -p cadio-kernel --example blend_lab -- --v1 \
  | python3 scripts/kernel_eval.py

# 3. Evaluator unit & real subprocess timeout/crash isolation tests
python3 -B scripts/tests/test_kernel_eval.py

# 4. Gearbox housing, unseen stocks, trim clustering & strategy integration tests
cargo test --offline --locked --profile ci -p cadio-kernel --test blend_lab

# 5. Pinned external unseen STEP digest, import, blend transfer & round-trip tests
(cd fixtures/kernel/blend-lab-external && sha256sum -c sha256sums.txt)
cargo test --offline --locked --profile ci -p cadio-exchange --test blend_lab_external

# 6. Standalone native Rust vs. wasm32-unknown-unknown solver comparison (outside product)
cargo test --manifest-path tools/blend-solver-lab/Cargo.toml --offline
node tools/blend-solver-lab/host_compare.mjs
```

## 2. Full Gearbox Housing & Signed Reference Sections

The parametric gearbox housing (`crates/cadio-kernel/src/blend_lab/housing.rs`) combines:

- **Mounting flange**: `64 × 44 × 6 mm` base with **protected mounting plane** at `z = 0` (`-Z` normal, exact mating area `2737.460184 mm²`).
- **Bolt/bearing boss & coaxial through-bore**: centered at `(-10, 0)`, outer radius `10 mm`, height `14 mm` above flange (`z ∈ [0, 20]`), **protected through-bore** radius `5 mm` (`z ∈ [0, 20]`, minimum boss wall `5.0 mm`).
- **Opposing parallel ribs + crossing rib + rib-to-boss junctions**: two longitudinal ribs along `+X` (`rib_gap = 6.0 mm`, `rib_width = 4.0 mm`, `rib_height = 8.0 mm`) intersecting the convex boss cylinder and joined by a transverse crossing rib at `x = 18.0 mm` reaching both outer flange walls (`y = ±22 mm`).
- **Signed Reference Sections**: Section `S1` cuts across the opposing-rib channel and labels each fillet face by the rib wall it contacts (`y_right - y_left`), preventing contact crossing from hiding behind coordinate sorting, while measuring flange floor thickness and radial clearance to the protected bore.

All four parametric variants validate cleanly, tessellate closed, preserve protected mounting and bore interfaces to `0.0 mm`, and match closed-form analytical volume to `< 1e-3 mm³`:

| Housing Variant | Key Parameter Change | Closed-Form Stock Volume (mm³) | Measured Volume Error (mm³) | Protected Mounting / Bore Dev (mm) |
| --- | --- | ---: | ---: | --- |
| `default` | Baseline (`rib_gap=6, flange_t=6, rib_w=4, cross_x=18`) | `23015.894930` | `< 1e-5` | `0.0 / 0.0` |
| `narrow_pitch` | `rib_gap = 4.0 mm` (shifts tangent limit to `R = 2.0 mm`) | exact closed-form | `< 1e-3` | `0.0 / 0.0` |
| `close_boss` | `cross_rib_x = 12.0 mm` (shorter boss-to-cross bay) | exact closed-form | `< 1e-3` | `0.0 / 0.0` |
| `thin_wall` | `flange_thickness = 4.0 mm, rib_width = 3.0 mm` | exact closed-form | `< 1e-3` | `0.0 / 0.0` |

## 3. Family-Level Holdout Split (`dev` vs. `unseen`)

All parameter and radius variants of one geometry stay in the same split:

- **`dev` families**: `narrow_face`, `rib_roots`, `gearbox_housing`, plus the 6 external public-domain `nist_ftc_dev` controls pinned in [`fixtures/exchange/nist-ftc.sha256`](../../fixtures/exchange/nist-ftc.sha256) (never counted as unseen).
- **`unseen` holdout families** (rotated Y-axis channels, unequal wall heights, twin-ear slot, mixed circular collar + opposing rails, ambiguous selector negative control, and mid-face island rib stress case): `unseen_stepped_pocket`, `unseen_clevis_lug`, `unseen_manifold_block`, `unseen_island_ribs`.

## 4. Comparative Strategy Evaluation Under Identical Budget

Every strategy runs under identical budget (`max_attempts = 6`, `timeout_ms_per_attempt = 5000`, `seed = 0`), is scored independently by [`scripts/kernel_eval.py`](../../scripts/kernel_eval.py), and replays its winning recipe deterministically without search (`geometry_equal = true`, `identities_equal = true`, `volume_delta_mm3 = 0.0` across all built candidates).

### 4.1 Development Split (`split = dev`)

| Contract & Control | Strategy | Met / Scheduled | Family-Balanced Met | False Acceptances | Justified Refusals | Mean Attempts | Outcome Breakdown |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `strict_fillet` · `nominal` | `one_shot` | `8 / 10` | `88.9%` | `—` | `—` | `1.00` | `8 met, 1 mismatch, 1 failed` |
| `strict_fillet` · `nominal` | `bounded_search` | `8 / 10` | `88.9%` | `—` | `—` | `1.40` | `8 met, 1 mismatch, 1 failed` |
| `strict_fillet` · `nominal` | `joint_overlap` | `8 / 10` | `88.9%` | `—` | `—` | `1.00` | `8 met, 1 mismatch, 1 failed` |
| `strict_fillet` · `negative` | `one_shot` | `0 / 6` | `0.0%` | **`0`** | `4 / 6` | `1.00` | `4 refused, 2 mismatch` |
| `strict_fillet` · `negative` | `bounded_search` | `0 / 6` | `0.0%` | **`0`** | `5 / 6` | `2.33` | `5 refused, 1 mismatch` |
| `strict_fillet` · `negative` | `joint_overlap` | `0 / 6` | `0.0%` | **`0`** | **`6 / 6`** | `1.00` | `6 refused` |
| `design_blend` · `nominal` | `one_shot` | `2 / 5` | `33.3%` | `—` | `—` | `1.00` | `2 met, 2 refused, 1 unmeasured` |
| `design_blend` · `nominal` | `bounded_search` | `4 / 5` | `83.3%` | `—` | `—` | `3.00` | `4 met (4 adjusted), 1 unmeasured` |
| `design_blend` · `nominal` | `joint_overlap` | **`5 / 5`** | **`100.0%`** | `—` | `—` | **`1.00`** | `5 met (4 adjusted)` |

### 4.2 Held-Out Unseen Split (`split = unseen`)

| Contract & Control | Strategy | Met / Scheduled | Family-Balanced Met | False Acceptances | Justified Refusals | Mean Attempts | Outcome Breakdown |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `strict_fillet` · `nominal` | `one_shot` | `3 / 5` | `50.0%` | `—` | `—` | `1.00` | `3 met, 1 mismatch, 1 refused` |
| `strict_fillet` · `nominal` | `bounded_search` | **`4 / 5`** | **`75.0%`** | `—` | `—` | `1.60` | `4 met, 1 refused` |
| `strict_fillet` · `nominal` | `joint_overlap` | **`4 / 5`** | **`75.0%`** | `—` | `—` | **`1.00`** | `4 met, 1 refused` |
| `strict_fillet` · `negative` | `one_shot` | `0 / 3` | `0.0%` | **`0`** | `3 / 3` | `0.67` | `2 refused, 1 selection_failed` |
| `strict_fillet` · `negative` | `bounded_search` | `0 / 3` | `0.0%` | **`0`** | `3 / 3` | `2.00` | `2 refused, 1 selection_failed` |
| `strict_fillet` · `negative` | `joint_overlap` | `0 / 3` | `0.0%` | **`0`** | `3 / 3` | `0.67` | `2 refused, 1 selection_failed` |
| `design_blend` · `nominal` | `one_shot` | `0 / 3` | `0.0%` | `—` | `—` | `1.00` | `3 refused` |
| `design_blend` · `nominal` | `bounded_search` | **`3 / 3`** | **`100.0%`** | `—` | `—` | `5.00` | `3 met (3 adjusted)` |
| `design_blend` · `nominal` | `joint_overlap` | **`3 / 3`** | **`100.0%`** | `—` | `—` | **`1.00`** | `3 met (3 adjusted)` |

### 4.3 Key Observed Behavioral Findings

1. **Trim-region overlap clustering beats blind search by `3×–5×` attempts on overlapping regions**:
   On `rib_roots_design_overlap_r3_50`, `gearbox_outer_bay_design_overlap_r3_50`, and all three unseen overlapping channels (`unseen_stepped_pocket`, `unseen_clevis_lug`, `unseen_manifold_block`), `one_shot` refuses (`0/3` unseen), `bounded_search` needs `5` attempts to stumble onto the tangent-meeting radius, and `joint_overlap` computes the exact tangent-meeting radius `r = gap / 2` in **`1` attempt**, removing the zero-width flat cleanly (`flat_consumed = true`, `shared_seam_created = true`, `g1_max_angle_deg = 0.0°`, `protected_mounting_dev_mm = 0.0`, `protected_bore_dev_mm = 0.0`).
2. **Mixed curved + planar cluster partitioning preserves exact analytic geometry**:
   On `unseen_manifold_mixed_rim_and_rails_strict_r1_50`, `one_shot` passes the circular collar rim and opposing straight rails in one call, forcing NURBS fallback (`4` curved faces, sampled radius `[1.4932, 1.5024] mm`, `land = null`, `min_wall = 1.509 mm` -> `mismatch`). `bounded_search` recovers the exact analytic torus + two cylinders on attempt `2` (`3` curved faces, exact `1.500000 mm`, `land = 4.000000 mm`, `g1 = 1.2e-6°`, `min_wall = 3.000 mm`); `joint_overlap` produces the exact same analytic solid on attempt `1`.
3. **Independent continuity and radius checks prevent silent false passes**:
   On `narrow_face_strict_r2_00`, `one_shot` rollover builds a valid closed `1.0 mm` full round (`mismatch` on strict radius), while `bounded_search`'s non-rollover attempt builds a `2.0 mm` cylinder meeting the opposite vertical wall at a **`90.0°` G1 crease** (`mismatch` caught by `continuity`). `joint_overlap` refuses cleanly (`6/6` dev and `3/3` unseen justified refusals, **`0` false acceptances** everywhere).

### 4.4 Separate Shape Review Queue

Shape quality is reviewed strictly **after** hard checks (`shape_reviews` array in `just kernel-eval` output, `52` passing candidates total). Each review entry records `human_review_required: true`, curved face count, sectional curvature extrema (`1/R_max .. 1/R_min`), worst seam highlight normal deviation (`g1_max_angle_deg`), and 3D reference-section sample points (`S1_opposing_rib_bay`) for visual/zebra inspection without conflating aesthetics with dimensional conformance.

## 5. External STEP Transfer & Honest Failure Breakdown

All four independently authored external unseen STEP fixtures under
[`fixtures/kernel/blend-lab-external/`](../../fixtures/kernel/blend-lab-external/README.md) passed
SHA-256 verification, STEP AP214 import (`Unit::Millimetre`), structural validation, closed-mesh
tessellation, `0.000000 mm³` stock volume agreement, and `0.0 mm` protected mounting/bore
verification (`cargo test -p cadio-exchange --test blend_lab_external`):

| External STEP Fixture | Import & Volume Err | Transfer Trials on Imported STEP |
| --- | --- | --- |
| `unseen_stepped_pocket.step` | `valid, closed, 0.000000 mm³` | `strict_r2_50_tangent` (`met` all 3, `g1=0°`); `design_overlap_r3_00` (`one_shot` refused, `bounded_search` 5 att, `joint_overlap` 1 att + STEP re-export round-trip verified!) |
| `unseen_clevis_lug.step` | `valid, closed, 0.000000 mm³` | `strict_r2_00` (`met` all 3, `g1=0°`); `ambiguous_selector_control` (`import_ok=true`, `selector_status=ambiguous`, `selection_ambiguous`, `0` false passes) |
| `unseen_manifold_block.step` | `valid, closed, 0.000000 mm³` | `mixed_collar_and_rails_r1_50` (`one_shot` NURBS `g1=0.120°`; `bounded_search` 2 att & `joint_overlap` 1 att exact analytic `1.500000 mm`, `g1=1.2e-6°`); `design_overlap_r4_00` (`joint_overlap` 1 att vs `bounded_search` 5 att) |
| `unseen_island_ribs.step` | `valid, closed, 0.000000 mm³` | `midface_strict_r1_50` (all 3 strategies honestly `refused`: mid-face rib end cap outside planar closure) |

### Explicit Kernel Failure Breakdown (Honest Open Gaps)

1. **`gearbox_rib_to_boss_junction_strict_r1_50` (`failed: invalid_topology`, 3/3 strategies)**:
   Filleting the vertical degree-3 NURBS intersection edge where the planar rib wall meets the convex cylindrical boss fails post-blend topology validation in Cadio's rolling-ball NURBS path. Preserved as a minimal failing case in the frozen denominator.
2. **`gearbox_boss_rim_and_ribs_strict_r1_50` (`mismatch: radius`, 3/3 strategies)**:
   Because the ribs intersect the boss below `z = 14`, the boolean splits the boss top circle (`z = 20`) into two `180°` semicircle arcs; `blend::rims` only emits an analytic torus on a single `360°` circle edge, routing split arcs to NURBS with `0.0042 mm` chord deviation (`[1.4958, 1.5013] mm` vs strict `1e-6 mm`). Under `design_blend` (`[1.45, 1.55]`), `joint_overlap` succeeds (`met`, `land = 3.0 mm`, `g1 = 0.297°`).
3. **`unseen_island_ribs_midface_strict_r1_50` (`refused`, 3/3 strategies)**:
   Ribs stopping mid-face on a larger planar floor create 4-valence concave end vertices that planar `blend::plan` refuses (`a face beside the blend is not square to the edge it ends on`).
4. **`nist_ftc_dev` (6 external public-domain AP203 files)**:
   Archive stays outside Git; pinned digests and baseline probe observations remain documented in [`fixtures/exchange/README.md`](../../fixtures/exchange/README.md#nist-geometry-controls).

## 6. Standalone Rust vs. `wasm32-unknown-unknown` Comparison (Outside Product)

[`tools/blend-solver-lab/`](../../tools/blend-solver-lab/) implements a standalone, zero-dependency,
`#![forbid(unsafe_code)]` opposing-rib contact-curve and rational quadratic NURBS proposal solver
outside the Cadio workspace, compiled identically to native Rust (`x86_64-unknown-linux-gnu`) and
`wasm32-unknown-unknown`, and benchmarked via `node tools/blend-solver-lab/host_compare.mjs` across
12 gearbox/rib/unseen cases (`50` iterations, `interface_version = 1`):

- **Source SHA-256** (`tools/blend-solver-lab/src/lib.rs`): `345be4e5298f6bc254b29bda9460b5d041db395ff2e29b86c0c5b8236843eb63`
- **Native Binary SHA-256**: `5c1db03105650f05ba3a27a7c7ab0062f398fe214a921330e4d02c708d8ca346`
- **Wasm Module SHA-256**: `2255e0ec27fafd8309fcde45f130c463718a7e94210652e47253bcd7f5dc4d86` (`2,272,957` bytes with `--export-all` and `--max-memory=4194304`)

| Metric | Native Rust (`x86_64-linux`) | `wasm32-unknown-unknown` (V8 Sandbox) | Parity / Ratio |
| --- | ---: | ---: | --- |
| Direct in-process solve (12 cases, zero wire) | `48.995 µs` | `—` | baseline |
| Batched wire solve (12 cases, `2,343 B` in / `23,823 B` out incl. NURBS `control_net` & `weights`) | `175.659 µs` (`1` call) | `293.145 µs` (`3` host calls: `15.149 µs` marshal + `275.705 µs` solve) | **`1.669×`** wire-batch overhead |
| Per-case wire solve (12 cases) | `176.777 µs` | `277.025 µs` (`36` host calls: `17.810 µs` marshal + `258.244 µs` solve) | **`12×`** host-call reduction via batching |
| Output canonical SHA-256 (3× replay) | `9c7329c7b36f...e2746` (`true`) | `9c7329c7b36f...e2746` (`true`) | **Byte-identical** |
| IEEE-754 `f64` bit-exact SHA-256 per case | `12 / 12` match | `12 / 12` match | **`0.0 mm` max deviation** |
| Ambient host imports (`WebAssembly.Module.imports`) | `—` | **`0`** | Denied ambient I/O verified |
| Linear memory peak / hard cap | `—` | `1.25 MiB` / `4.00 MiB` (`1,310,720 B` / `4,194,304 B`) | `16 MiB` alloc probe trapped (`RuntimeError`) |
| Trap isolation (`panic` / `unreachable`) | `—` | Caught (`RuntimeError`); next instance solves identically | Host survived cleanly |
| Execution deadline enforcement (`50 ms` worker cap) | `—` | Spin probe terminated at `50.17 ms` | Runaway guest bounded |
| Host-owned proposal validation gate | `12 / 12` valid admitted; **`8 / 8`** adversarial rejected | **`12 / 12`** decoded Wasm wire proposals validated; tampered wire surface rejected | Independently verifies wire `control_net`, `weights`, rational Bézier radius, rails, bay bounds, refs, `NaN`, oversize, crossed contacts |

### Plugin-Host Decision Recommendation

**Decision: Do NOT introduce a Wasm plugin runtime or public plugin ABI into `cadio-app` or `cadio-kernel` in this cycle.**

1. **General geometric rules belong natively in `cadio-kernel`**: Trim-region overlap clustering (`cluster_overlapping_trim_regions`) transferred directly to unseen families (`100%` unseen design-blend met in `1` attempt vs `5` for search, `75%` unseen strict met) with zero marshalling overhead (`49.0 µs` direct vs `293.1 µs` Wasm batch — `6.0×` faster than full NURBS wire marshalling + Wasm solve) and full access to exact B-Rep topology.
2. **Sandbox feasibility is proven if third-party solvers are needed later**: The experiment confirms that `#![forbid(unsafe_code)]` Rust compiles cleanly to `wasm32-unknown-unknown` with `0` ambient imports, `0.0 mm` IEEE-754 deviation, byte-identical replay, deterministic trap/OOM/timeout isolation, and `12×` fewer host calls under batched linear-memory marshalling. If Cadio later needs untrusted external design solvers, propose a dedicated sandboxed plugin-host ADR requiring: (a) explicit user opt-in (never auto-run on document open), (b) batched versioned linear-memory ABI with zero ambient I/O, (c) hard memory + fuel/deadline budgets, and (d) Cadio-owned entity identity, trimming, sewing, validation, and rule checking.

---

## 7. Phase 2 Kernel Fixes & Before-vs-After Evidence

Phase 2 resolved all three real kernel blend failures documented in Section 5 inside `crates/cadio-kernel/src/blend/` without modifying the frozen manifest (`SHA-256: c4bcfaa45e62363e7fe336a0ee43b17fc480c84495bde6dbeb0b617bc4173168`), tolerances, budget, or scorer:

1. **Vertical rib-to-boss junction (`gearbox_rib_to_boss_junction_strict_r1_50`)**:
   - **Root cause**: `rolling_ball` retired the 4-face upper vertex `Vertex(523)` at `z = 14` where a surviving 4th edge (`Edge(609)` between rib top and upper boss wall) did not belong to either side face, leaving an `open loop` topology error, and approximated the straight parallel plane–cylinder fillet as NURBS.
   - **Fix**: Preserved 4-face vertices carrying a surviving non-side-face edge via the setback triangular cap path (`rolling_ball.rs` + `stitch.rs`), and added closed-form `solve_analytic_parallel_plane_cylinder` + `try_analytic_cyl_end_arcs` for straight constant-radius plane–parallel-cylinder fillets.
   - **Measured after**: `met` across **3/3** strategies in `1` attempt (`curved_faces = 1`, exact analytic `SurfaceDef::Cylinder`, `radius = [1.500000, 1.500000] mm`, `sampled = false`, `g0 = 1.42e-15 mm`, `g1 = 0.0°`, protected mounting/bore `0.0 / 0.0 mm`, `replay.identities_equal = true`, watertight mesh, and OCCT 7.9.3 STEP readback verified).
2. **Split-circle boss rim (`gearbox_boss_rim_and_ribs_strict_r1_50` & `_design_r1_50`)**:
   - **Root cause**: `rims::rim` only activated its multi-panel analytic torus path when `walls.len() > 1`, refusing a 2-arc split circular rim sitting on a single cylindrical boss wall with one seam edge and routing it to NURBS (`0.0042 mm` chord deviation, `g1 = 0.297°`).
   - **Fix**: Generalized `rims::rim` (`split_panel_rim = walls.len() > 1 || group.len() > 1`) and `imported_fillet::is_closed_circular_rim` to handle split circular rims on single or multiple coaxial cylinder walls analytically.
   - **Measured after**: `met` in **`1` attempt** under `joint_overlap` (`strict_fillet` and `design_blend`) and **`2` attempts** under `bounded_search` (`strict_fillet`) — `curved_faces = 4` (`2` analytic `SurfaceDef::Torus` panels + `2` rib cylinders), exact `radius = [1.500000, 1.500000] mm`, `sampled = false`, `g0 = 5.02e-15 mm`, `g1 = 1.21e-6°`, `land = 3.000000 mm`, protected mounting/bore `0.0 / 0.0 mm`, watertight mesh, and OCCT 7.9.3 STEP readback verified. (`one_shot` intentionally stays `mismatch` on mixed rim+ribs passed in a single call, preserving the mixed-cluster experimental contrast.)
3. **Mid-face island ribs (`unseen_island_ribs_midface_strict_r1_50` & `unseen_island_ribs.step`)**:
   - **Root cause**: Concave blends at terminal mid-face vertices lengthen the straight transverse boundary edge collinearly across the shared support floor, which `trim.rs` rejected using finite-segment curve distance.
   - **Fix**: Permitted outward collinear line extension at concave terminal vertices in `blend::trim` when the extended segment stays strictly inside the adjacent planar support face, paired with `validate_rebuilt_planar_loops` in `blend::ruled` to refuse colliding or outer-boundary-escaping internal loops.
   - **Measured after**: `met` across **3/3** strategies in `1` attempt (`curved_faces = 2`, exact analytic cylinders `[1.500000, 1.500000] mm`, `sampled = false`, `land = 2.000000 mm`, `g0 = 0.0 mm`, `g1 = 0.0°`, watertight mesh, deterministic replay, STEP round-trip, and OCCT 7.9.3 readback verified on imported `unseen_island_ribs.step`). Negative colliding (`r = 2.6 mm`) and boundary-escaping (`r = 8.0 mm`) island-rib trials are cleanly refused (`0` false acceptances).

### 7.1 Frozen Suite Before-vs-After Summary (`just kernel-eval`, 96 Scheduled Evaluations)

| Split · Contract · Control | Strategy | Phase 1 Met | Phase 2 Met | Phase 1 Family-Balanced | Phase 2 Family-Balanced | False Acceptances | Phase 2 Mean Attempts |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `dev` · `strict_fillet` · `nominal` | `one_shot` | `8 / 10` | **`9 / 10`** | `88.9%` | **`94.4%`** | `—` | `1.00` |
| `dev` · `strict_fillet` · `nominal` | `bounded_search` | `8 / 10` | **`10 / 10`** | `88.9%` | **`100.0%`** | `—` | `1.10` |
| `dev` · `strict_fillet` · `nominal` | `joint_overlap` | `8 / 10` | **`10 / 10`** | `88.9%` | **`100.0%`** | `—` | **`1.00`** |
| `dev` · `strict_fillet` · `negative` | `joint_overlap` | `0 / 6` | `0 / 6` | `0.0%` | `0.0%` | **`0`** (`6/6` refused) | `1.00` |
| `dev` · `design_blend` · `nominal` | `joint_overlap` | `5 / 5` | **`5 / 5`** | `100.0%` | **`100.0%`** | `—` | **`1.00`** |
| `unseen` · `strict_fillet` · `nominal` | `one_shot` | `3 / 5` | **`4 / 5`** | `50.0%` | **`75.0%`** | `—` | `1.00` |
| `unseen` · `strict_fillet` · `nominal` | `bounded_search` | `4 / 5` | **`5 / 5`** | `75.0%` | **`100.0%`** | `—` | `1.20` |
| `unseen` · `strict_fillet` · `nominal` | `joint_overlap` | `4 / 5` | **`5 / 5`** | `75.0%` | **`100.0%`** | `—` | **`1.00`** |
| `unseen` · `strict_fillet` · `negative` | `joint_overlap` | `0 / 3` | `0 / 3` | `0.0%` | `0.0%` | **`0`** (`3/3` refused) | `0.67` |
| `unseen` · `design_blend` · `nominal` | `joint_overlap` | `3 / 3` | **`3 / 3`** | `100.0%` | **`100.0%`** | `—` | **`1.00`** |

Passing candidates entering the separate `shape_reviews` queue increased from **`52`** to **`60`** (`+8`), with **`0` false acceptances** and **`0` regressions** across all 32 frozen cases.

### 7.2 Bonus External STEP Toroidal Rim & Pre-Filleted Part Probes (`W16`, `W17`, `H02`)

- **`W16` (`fixtures/exchange/wild-step/16_elbow_pipe_90deg.step`, bonus unlocked in `blend/`)**:
  Added local torus surface-tolerance grading (`sync_blend_pcurves`) and exact non-periodic half-torus splitting (`split_periodic_torus_face` in `blend/periodic.rs`). **Both** circular torus–plane rims (`Edge(4)` and `Edge(6)`, `r = 0.5 mm`) now pass `validate()`, tessellate watertight (`is_closed = true`), reduce solid volume as expected, round-trip through Cadio STEP export/import, and pass live OCCT 7.9.3 `BRepCheck_Analyzer` + volume parity readback.
- **`W17` (`fixtures/exchange/wild-step/17_hollow_elbow_tube.step`, bonus unlocked in `blend/`)**:
  Combined `split_periodic_torus_face`, internal-hole loop preservation (`try_relimit_internal_hole_loop`), and untouched loop-sense preservation (`rebuild_subface`). **All 4** rims (`Edge(6)`, `Edge(7)`, `Edge(9)`, `Edge(11)`, `r = 0.5 mm`) now build and pass `validate()`; both outer rims (`Edge(6)`, `Edge(9)`) and inner bore rim `Edge(11)` tessellate watertight (`is_closed = true`) and pass live OCCT 7.9.3 STEP readback (`Edge(7)` on the reversed-sense planar cap validates cleanly, while its tessellation closure remains an open follow-up outside `blend/`).
- **`H02` (`fixtures/exchange/open-hardware-step/02_so101_4040_base_mount.step`, honest open boundary)**:
  All 6 remaining sharp edges (`Edge(387, 388, 423, 540, 543, 577)`) sit on short pre-filleted 5-sided NURBS/Cylinder junction faces (`Face(658, 668, 738, 753)`) where `face_split::split_face` (outside `crates/cadio-kernel/src/blend/`) refuses open-face parting relimitation at both `r = 0.15 mm` and `r = 0.30 mm`. Left honestly refused rather than violating module boundaries.

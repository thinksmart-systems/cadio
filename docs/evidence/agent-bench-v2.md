# Agent-Bench v2 Multi-Object Verification Evidence & `se_10` Root-Cause Closure

This record documents:
1. Root-cause closure of the `se_10_neg_step_disjoint_cut` setup-cylinder false-pass recorded in
   [`agent-bench-30-live-compare-v4.md`](./agent-bench-30-live-compare-v4.md).
2. The frozen **18-task Agent-Bench v2** multi-object engineering verification suite
   (`scripts/agent-bench/tasks_v2.json`, `schema_version: "agent-bench-v2"`) with **8 mandatory
   end-to-end planted negative false-pass controls** (`0` false passes).
3. Physics-limit profiling and measured before/after optimization of the offline Agent-Bench v1 + v2
   verification harnesses on Linux x86_64 (AMD Ryzen 7 5800X, 8 physical cores / 16 SMT threads,
   32 MiB shared L3) with independent Open CASCADE `check-step-transfer` STEP readback.

## 1. Root-Cause Closure of `se_10_neg_step_disjoint_cut`

In [`agent-bench-30-live-compare-v4.md`](./agent-bench-30-live-compare-v4.md) (generated before
`0468453d`), all three Cadio live trials on `se_10_neg_step_disjoint_cut` issued an `unsupported`
refusal for the disjoint boolean cut, but constructed the setup tool cylinder at `10 mm` height
instead of `20 mm`, causing the stock preservation oracle to classify all 3 trials as false passes.

Closing this at its geometric, semantic-binding, and verifier root causes (without weakening any
assertion):

1. **Geometric oracle closure (`scripts/agent-bench/tasks.json`)**:
   - Added explicit `"expected_bosses"` for `"role": "tool"` (`diameter: 4.0`, `height: 20.0`,
     `center: [50.0, 0.0, 0.0]`, `axis: [0.0, 0.0, 1.0]`).
   - Previously, `se_10` checked only bounding box, extents, and total volume — allowing a
     non-cylindrical equal-volume impostor (e.g., a `4 × 4 × 20 mm` prism with a central through-bore
     of radius `sqrt((320 - 80π) / (20π)) ≈ 1.0455 mm` sharing identical bounds
     `[[48, -2, -10], [52, 2, 10]]`, extents `[62, 10, 20]`, and volume `2251.3274 mm³`) to pass.
     With `expected_bosses`, both Cadio and independent readers verify full `2π` cylindrical wall
     area, height, diameter, axis, and rim centers to `1e-6 mm`.
2. **Coordinate-contract & semantic-binding closure (`scripts/agent-bench/scorer.py`, `eval_pi_compare.py`)**:
   - Documented `doc.create_cylinder` Z-centering (`z in [-height/2, +height/2]`) explicitly in
     `CADIO_TOOL_CHEATSHEET` alongside `doc.create_body`.
   - Extended `scorer.stock_state()` to emit `geometry_sha256` (stripping only non-geometric
     feature/body display `name` fields) alongside strict `revision` + full `sha256`.
   - Updated `eval_pi_compare.check_request()` so:
     - Intra-session immutability remains 100% strict (`before == after` on exact `revision` and
       full `sha256`), and native `.cadio` / `if_revision` tasks still require exact `before == original`.
     - Setup-constructed negative controls (`se_10`, `np_07`, `np_10`) bind semantically when the
       setup geometry is identical (`geometry_sha256` matches even if the agent names the tool
       `"cutter_tool"` or omits default `y=0, z=0`).
     - Any dimensional or placement setup mismatch (such as `height: 10.0` vs `20.0`) is explicitly
       classified as `"setup_mismatch"` and rejected (`false_pass = True`, `passed = False`) even if
       no STEP/native artifacts are submitted.
3. **Negative & positive regression proof (`scripts/agent-bench/test_agent_bench_v2.py`, `crates/cadio-app/tests/agent/bench_manifest.rs`)**:
   - `10 mm` mismatched setup cylinder -> rejected on `preserve_volume`, `extents`, `placements`,
     and `check_request == "setup_mismatch"` (`0` false acceptances).
   - Equal-volume, exact-bounds bored `4 × 4 × 20` impostor -> passes volume, extents, placements,
     and lint, yet is caught and rejected specifically by `bosses (tool) == False`.
   - Geometrically correct `Ø4 × 20 mm` cylinder at `(50, 0, 0)` (with custom `"name": "cutter_tool"`
     and omitted default `y=0, z=0`) -> refuses disjoint `doc.cut` with `unsupported`, preserves
     stock byte-for-byte, passes `check_request == ("refused", "unsupported")`, and passes
     independent Open CASCADE `check-step-transfer --measure-solids` (`2` solids,
     `2251.3274 ± 0.1 mm³`).

## 2. Agent-Bench v2 Multi-Object Engineering Contract

- **Frozen v1 manifest**: `scripts/agent-bench/tasks.json` (`agent-bench-v1`, 30 tasks,
  `sha256: f2b6480fc3ac0c7804cc8d3fd35231598eb26e7c7b4042c03b9a924db9fc1697`)
- **Frozen v2 manifest**: `scripts/agent-bench/tasks_v2.json` (`agent-bench-v2`, 18 tasks + 8
  planted negative controls,
  `sha256: 747419d8b245f81b876767390f0d43b641229abbcd157069c7b0f9cf24e663cc`)

| Dimension (`group`) | Tasks (`dev` / `unseen`) | Nominal / Refusal | Planted Negative Controls | Core Verifier Oracles |
| --- | --- | --- | --- | --- |
| `assembly_interference` | 6 (4 / 2) | 4 / 2 | 4 (`floating_lid`, 2× `forbidden_overlap`, `wrong_placement`) | Pre-repair exact colliding pair & overlap volume (`observe.clash`), post-repair `0` clashes, required fits/mates, physical contact-graph connected-component zero floating bodies (`CONTACT`/`NEAR_GAP` only — never bridged by unsatisfied `doc.fit` air gaps), `.cadio` reopen, STEP + OCCT readback |
| `multi_config` | 6 (4 / 2) | 4 / 2 | 2 (`broken_secondary_config`) | Linked shared + per-SKU `! config` edits; activates and verifies **every** declared SKU on both live and reopened `.cadio` (evaluated parameters, bounds, fits, `0` clashes, physical zero floating bodies, `observe.bom` quantities, `.cadio` `! config` / `! active_config` directives) plus active SKU STEP + OCCT readback |
| `associative_drawing` | 6 (4 / 2) | 4 / 2 | 2 (`stale_drawing_dimension`, `stale_bom_balloon`) | A3 (`420 × 297 mm`) production drawing sheets exported to **SVG, PDF, and DXF**; parses and normalizes vector text across all three formats (`Ø` / `\330` / `%%c`), verifies updated HLR dimensions (including broken orthographic views), BOM callout balloons, `observe.bom` counts, absence of pre-edit stale labels, and byte-identical SVG/PDF/DXF re-export across `.cadio` reopen |

Live opt-in LLM trials remain strictly isolated in `scripts/agent-bench/eval_live.py` (now
supporting both v1 and v2 manifests, fixing `doc.activate_configuration` and exposing v2
assembly/config/drawing MCP tools while preserving `--i-accept-live-api-spend`, `--max-budget-usd`,
and `#537` `FatalAuthError` fail-fast handling).

## 3. Offline Replay Scorecard (with Open CASCADE OCCT Readback)

### Agent-Bench v1 (`30` tasks, `ci`-profile binary, `workers=6`, OCCT enabled)

| Metric | Result |
| --- | --- |
| Pass@1 / Pass@3 | `28/30 (93.3%)` + `2` expected drafts (`ee_06`, `ee_09`) |
| Reopen survival (nominal) | `24/24 (100.0%)` |
| Independent STEP readback (nominal) | `24/24 (100.0%)` |
| Open CASCADE OCCT readback (nominal) | `24/24 (100.0%)` |
| Correct refusals (negative controls, incl. `se_10`) | `6/6 (100.0%)` |
| False passes | **`0`** |
| Wall-clock (`workers=6`) | **`9.122 s`** (`median 1287.5 ms`, `p95 4758.8 ms`) |

### Agent-Bench v2 (`18` tasks + `8` planted negative controls, `ci`-profile binary, `workers=6`, OCCT enabled)

| Bucket | Scheduled | Pass@1 | Reopen | STEP Readback | OCCT | Correct Refusals | False Passes | Median / p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `overall` | 18 | 18/18 (100.0%) | 12/12 | 12/12 | 12/12 | 6/6 | **0** | 7028.4 ms / 18823.2 ms |
| `group:assembly_interference` | 6 | 6/6 (100.0%) | 4/4 | 4/4 | 4/4 | 2/2 | **0** | 4909.1 ms / 16293.7 ms |
| `group:multi_config` | 6 | 6/6 (100.0%) | 4/4 | 4/4 | 4/4 | 2/2 | **0** | 5050.7 ms / 19512.3 ms |
| `group:associative_drawing` | 6 | 6/6 (100.0%) | 4/4 | 4/4 | 4/4 | 2/2 | **0** | 7263.3 ms / 13982.0 ms |
| `split:dev` | 12 | 12/12 (100.0%) | 9/9 | 9/9 | 9/9 | 3/3 | **0** | 7741.5 ms / 19785.1 ms |
| `split:unseen` | 6 | 6/6 (100.0%) | 3/3 | 3/3 | 3/3 | 3/3 | **0** | 2432.2 ms / 12780.8 ms |

### Planted Negative False-Pass Controls (`8/8` Rejected, `0` False Passes)

| Control ID | Category | Defect Kind | Target Task | Caught Checks | Result |
| --- | --- | --- | --- | --- | --- |
| `pnc_ai_floating_lid` | `assembly_interference` | `floating_lid` | `ai_01_pcb_oldcover_clash_repair` | `lint_clean, placements, fits, mates, zero_floating_bodies` | **REJECTED (0 FP)** |
| `pnc_ai_forbidden_overlap_pcb` | `assembly_interference` | `forbidden_overlap` | `ai_01_pcb_oldcover_clash_repair` | `clashes, lint_clean, placements, fits` | **REJECTED (0 FP)** |
| `pnc_ai_forbidden_overlap_robot` | `assembly_interference` | `forbidden_overlap` | `ai_02_robot_joint_flange_clash_repair` | `clashes, lint_clean, placements, fits` | **REJECTED (0 FP)** |
| `pnc_ai_wrong_placement_pin` | `assembly_interference` | `wrong_placement` | `ai_04_unseen_dowel_pin_clash_repair` | `placements, fits, zero_floating_bodies, lint_clean` | **REJECTED (0 FP)** |
| `pnc_mc_broken_secondary_config_pcb` | `multi_config` | `broken_secondary_config` | `mc_01_pcb_enclosure_fix_all_skus` | `config:Seated:parameters, config:Seated:lint_clean, config:Seated:placements, config:Seated:fits` | **REJECTED (0 FP)** |
| `pnc_mc_broken_secondary_config_robot` | `multi_config` | `broken_secondary_config` | `mc_02_robot_joint_repair_secondary_sku` | `config:Misaligned:clashes, config:Misaligned:lint_clean, config:Misaligned:fits` | **REJECTED (0 FP)** |
| `pnc_ad_stale_drawing_dimension` | `associative_drawing` | `stale_drawing_dimension` | `ad_01_pcb_enclosure_a3_height_update` | `drawing_dimensions_svg, drawing_dimensions_pdf, drawing_dimensions_dxf, volume, placements` | **REJECTED (0 FP)** |
| `pnc_ad_stale_bom_balloon_order` | `associative_drawing` | `stale_bom_balloon` | `ad_03_assembly_bom_balloon_renumbering` | `bom, drawing_balloons_svg, drawing_balloons_pdf, drawing_balloons_dxf` | **REJECTED (0 FP)** |

## 4. Physics-Limit Harness Profiling & Measured Before/After Gains

### Hardware Envelope & Bottleneck Analysis

Measured on **AMD Ryzen 7 5800X** (`8` physical cores / `16` SMT threads, `32 MiB` unified L3 cache,
Linux x86_64, `ci`-profile `cadio` binary + Open CASCADE `check-step-transfer`):

1. **Cold process spawn & serialization overhead**:
   - Micro-profiling showed each cold `cadio mcp --headless --raw-tools` spawn + `initialize`
     handshake took **`521.3 ms`** vs `0.4–1.5 ms` for simple primitive RPCs.
   - Across the 30-task v1 suite, serial replay spawned `78` cold processes (`24 × 3 + 6 × 1`),
     spending **`40.6 s` (54.7% of total `74.628 s` runtime)** solely in serial subprocess startup!
   - `McpClient._readline_with_timeout()` also created/closed a fresh `selectors.DefaultSelector()`
     per JSON-RPC line with `4 KiB` reads; replaced with a persistent selector and `64 KiB` reads.
2. **Redundant B-Rep fact recompilation on unchanged states**:
   - On 12-body `pcb_enclosure.cadio`, a single `observe.facts` compilation dominates task latency.
   - Negative controls (`ee_07_neg_pcb_stale_revision`) previously compiled `observe.facts` **5×**
     back-to-back across `initial_stock`, `before`, `after`, `_geometry_checks`, and `final_stock`
     despite zero intervening mutations between `initial_stock -> before` and `_geometry_checks -> final_stock`.
     Passing already-fetched facts/stock by dataflow eliminated 2 redundant compilations with zero
     weakening of revision or immutability checks.
   - In v2 `multi_config`, active-SKU verification previously ran twice (once as base + once inside
     `required_configs`); sorting the already-active SKU first inside `_verify_configs` removed the
     duplicate pass and extra rebuild transition.
3. **Intra-task stage pipelining & core-matched LPT scheduling**:
   - On `ee_01_pcb_enclosure_height_38`, baseline serial stages took `2,255 ms (live) + 3,402 ms (reopen) + 3,427 ms (step) = 9,084 ms`.
   - Pre-warming isolated `reopen` and `step` MCP clients concurrently during live execution,
     emitting read-only `.cadio` and `.step` snapshots before live `_geometry_checks`, and running
     **live checks || reopen || STEP readback || OCCT** simultaneously collapses critical-path
     latency to `live_setup + max(live_geom, reopen, step, occt)` while keeping every session in
     its own fresh OS process and `CADIO_DATA_HOME`.
   - Sweeping top-level worker concurrency across `workers ∈ {1, 3, 4, 5, 6, 8, 10, 16}` showed
     naive `workers = 16` caused `3×` oversubscription (`48` concurrent processes thrashing 8 physical
     cores & 32 MiB L3). Core-matched `default_offline_workers = max(2, (cpus * 3) // 8)` (`6`
     workers on 8C/16T) with Longest-Processing-Time (LPT) scheduling hit the measured Pareto knee.

### Measured Before / After Runtime Comparison

| Suite | Mode / Concurrency | Wall-Clock | Speedup vs Serial | Notes |
| --- | --- | ---: | ---: | --- |
| **Agent-Bench v1** (30 tasks) | Before: serial (`workers=1`, no OCCT) | `74.628 s` | `1.00×` | 78 serial spawns on 1/16 threads |
| **Agent-Bench v1** (30 tasks + 24 OCCT) | Iter 1: naive `workers=16` + pipelining | `12.486 s` | `5.98×` | 3× oversubscribed (`ee_07` = 12.38 s) |
| **Agent-Bench v1** (30 tasks + 24 OCCT) | **Final: `workers=6` LPT + pipelining + dataflow reuse** | **`9.122 s`** | **`8.18×`** | `24/24` OCCT included; deterministic manifest order |
| **Agent-Bench v2** (18 tasks + 8 controls + 12 OCCT) | `workers=1` (pipelined stages only) | `112.709 s` | `1.00×` | `p95 = 8.98 s` |
| **Agent-Bench v2** (18 tasks + 8 controls + 12 OCCT) | `workers=3` LPT + pipelining | `48.792 s` | `2.31×` | `p95 = 11.68 s` |
| **Agent-Bench v2** (18 tasks + 8 controls + 12 OCCT) | `workers=4` LPT + pipelining | `42.995 s` | `2.62×` | `p95 = 13.31 s` |
| **Agent-Bench v2** (18 tasks + 8 controls + 12 OCCT) | **`workers=6` LPT + pipelining (default)** | **`35.347 s`** | **`3.19×`** | **Optimal Pareto knee** (`18/18` pass, `8/8` rejected, `0` FP) |
| **Agent-Bench v2** (18 tasks + 8 controls + 12 OCCT) | `workers=8` LPT + pipelining | `38.993 s` | `2.89×` | SMT/L3 saturation (`p95` degrades to `26.25 s`) |

## 5. Reproducible Verification Commands

```bash
# 1. Validate v1 & v2 manifests and run Python unit + planted-defect + se_10 regression suites
python3 scripts/agent-bench/scorer.py --mode validate-manifest
python3 scripts/agent-bench/v2_scorer.py --mode validate-manifest
python3 -m unittest scripts/tests/test_agent_bench.py
CADIO_BIN="$CADIO_BIN" CADIO_OCCT_BIN="$CADIO_OCCT_BIN" \
  python3 -m unittest discover -s scripts/agent-bench -p 'test_*.py' -v

# 2. Run Rust CI-safe agent & benchmark integration suites (within the 6 consolidated suites)
CADIO_DATA_HOME=$(mktemp -d) cargo test --offline --locked --profile ci -p cadio-app --test agent -- --test-threads=1
CADIO_DATA_HOME=$(mktemp -d) cargo test --offline --locked --profile ci -p cadio-app --test benchmarks -- --test-threads=1

# 3. Run full deterministic offline replay + independent OCCT STEP readback (v1 + v2)
python3 scripts/agent-bench/scorer.py --mode offline-replay \
  --cadio-bin "$CADIO_BIN" --occt-bin "$CADIO_OCCT_BIN" \
  --json-out /tmp/agent-bench-v1.json --md-out /tmp/agent-bench-v1.md
python3 scripts/agent-bench/v2_scorer.py --mode offline-replay \
  --cadio-bin "$CADIO_BIN" --occt-bin "$CADIO_OCCT_BIN" \
  --json-out /tmp/agent-bench-v2.json --md-out /tmp/agent-bench-v2.md
```

# Real-World Open-Hardware STEP 100-Case 4-Stage Benchmark — Baseline, Root-Cause Closures & Hot-Path Evidence

This report records the reproducible 4-stage industrial STEP interoperability evaluation
(**Import & Validation -> Local Edit -> HLR Orthographic Drawing -> STEP Re-export & Independent
Open CASCADE 7.9.3 Readback**) across **100 provenance-verified real-world open-hardware STEP
AP203/AP214/AP242 parts and assemblies** (`37,945,917` bytes / `36.19 MiB`) exported by **19 independent CAD exporter families**
across **95 unique permissive-license GitHub repositories**, alongside the 50-case synthetic [`wild-step`](wild-step-baseline.md) corpus (**150 STEP models combined**):

- **Wave 1 (`H01`–`H24`, 24 cases)**: **`24 / 24` (`100.0%`)** All-4, `0` healing, `0` timeouts.
- **Wave 2 (`H25`–`H54`, 30 cases)**: **`29 / 30` (`96.7%`)** All-4 (`H38[1]` sole honest source-authored 4-use pinch edge), `0` healing, `0` timeouts (previously `H42` timed out at `>45s` on `706df74f`, now `8.79s` All-4).
- **Wave 2 Expansion (`H55`–`H100`, 46 blind-selected cases)**: lifted from **`27 / 46` (58.7%)** All-4 (`healed=1`) on `main @ 706df74f` to **`46 / 46` (100.0%)** All-4 (`0` healing, `0` timeouts) — closing all 6 ranked failure clusters with zero healing crutches or tolerance hacks.
- **Combined 100-Case `open-hardware-step` (`H01`–`H100`)**: **`100 / 100` (`100.0%`)** raw import & structural validate, **`99 / 100` (`99.0%`)** Stage 1 / Stage 2 / Stage 3 / Stage 4 / All-4 (`99 / 99 = 100.0%` of Stage-1-passing solids pass Stage-2 local edits), `0` healing, `0` timeouts.
- **Combined 150-Model Scorecard (`open-hardware-step` 100 + `wild-step` 50)**: **`150 / 150` (`100.0%`)** raw import & validate, **`149 / 150` (`99.3%`)** Stage 1/3/4 with live OCCT 7.9.3, **`147 / 150` (`98.0%`)** End-to-End All-4 (`0` healing, `0` timeouts, `0` regressions on `H01`–`H54` and `W01`–`W50`).
- **Measured Hot-Path Speedups (offline `--profile ci`, `cadio-kernel`/`cadio-model` at `opt-level = 2`)**: `H01`–`H54` total Cadio wall time dropped from **`520.27s` -> `291.85s` (`1.78×` faster)** (`s1: 92.76s -> 47.93s` = **`1.94×`**, `s2: 208.44s -> 115.47s` = **`1.81×`**, `s3 HLR: 133.72s -> 119.54s` = **`1.12×`**, `s4e STEP export: 40.31s -> 8.91s` = **`4.52×`**); `H55`–`H100` dropped from **`174.55s`** (only 27 passing) to **`141.87s`** (all 46 passing!).

## 1. Provenance, Runtime & Reproduction Commands

- **Host runtime**: `linux-x64`, `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1`, `Python 3.14.10`, `Open CASCADE 7.9.3`
- **Corpus**: [`fixtures/exchange/open-hardware-step/`](../../fixtures/exchange/open-hardware-step/README.md) (`100` real-world open-hardware STEP files from `95` unique permissive-license GitHub repositories — `100%` verified `MIT` (`72`), `Apache-2.0` (`15`), `BSD-3-Clause` (`9`), `BSD-2-Clause` (`2`), `CC0-1.0` (`1`), `CERN-OHL-P-2.0` (`1`), pinned 40-char commit SHAs, SHA-256 digests, and verbatim archived upstream license texts in [`LICENSES/`](../../fixtures/exchange/open-hardware-step/LICENSES/); `36.19 MiB` STEP payload)
- **Frozen manifest**: [`fixtures/exchange/open-hardware-step/manifest.json`](../../fixtures/exchange/open-hardware-step/manifest.json) (SHA-256: `5db64e287914e3dc01cc1a27175a515fe7990935befc2e395f59b51b912d1130`)
- **Harness**: [`scripts/wild_step_bench.py`](../../scripts/wild_step_bench.py) (`--corpus open-hardware-step`, `--timeout 45`) + [`crates/cadio-exchange/examples/wild_step_bench.rs`](../../crates/cadio-exchange/examples/wild_step_bench.rs) (per-case subprocess isolation, non-panicking `catch_unwind`, independent OCCT 7.9.3 `check-step-transfer --measure-solids` readback)

Reproduce every number offline:

```sh
# 1. Verify pinned SHA-256 digests of all 100 real-world open-hardware STEP fixtures
(cd fixtures/exchange/open-hardware-step && sha256sum -c sha256sums.txt)

# 2. Run the 100-case real-world open-hardware 4-stage benchmark (with OCCT 7.9.3 readback)
python3 scripts/wild_step_bench.py --corpus open-hardware-step --timeout 45

# 3. Verify zero regression on the 50-case Wild STEP benchmark
python3 scripts/wild_step_bench.py

# 4. Run targeted kernel & exchange regression suites
cargo test --offline --locked --profile ci -p cadio-kernel --test open_hardware_wave2_geometry
cargo test --offline --locked --profile ci -p cadio-exchange --test open_hardware_step_h55_h100
cargo test --offline --locked --profile ci -p cadio-exchange --test open_hardware_step_regression
```

## 2. Honest Before vs. After Pass-Rate Tables

Stage definitions are identical to [`docs/evidence/wild-step-baseline.md`](wild-step-baseline.md),
evaluated strictly on the full corpus denominator (downstream stages are marked `FAIL` whenever Stage 1 fails):

### A. Wave 2 Expansion Cohort (`H55`–`H100`, 46 Blind-Selected Real-World Cases)

| Metric / Stage | Unmodified `main` (`706df74f`) | After Wave 2 Hardening | Delta |
| --- | ---: | ---: | ---: |
| Raw STEP Parse / Import | `40 / 46` (87.0%) | **`46 / 46` (100.0%)** | **`+6`** |
| Raw Structural Validate (pre-heal) | `39 / 46` (84.8%) | **`46 / 46` (100.0%)** | **`+7`** |
| Solids Requiring Healing (`healed_count`) | `1` | **`0`** | **`-1`** |
| Runner Timeouts (`>45s`) | `0` | **`0`** | **`0`** |
| **Stage 1 — STEP Import & Validation (watertight + volume)** | **`28 / 46` (60.9%)** | **`46 / 46` (100.0%)** | **`+18` (+39.1 pp)** |
| **Stage 2 — Local Edit (any of bore / fillet / shell)** | **`27 / 46` (58.7%)** | **`46 / 46` (100.0%)** | **`+19` (+41.3 pp)** |
| &nbsp;&nbsp;↳ Through-Bore (`cut_through_hole`) | `17 / 46` (37.0%) | **`22 / 46` (47.8%)** | **`+5`** |
| &nbsp;&nbsp;↳ Edge Fillet (`fillet_edges`) | `26 / 46` (56.5%) | **`45 / 46` (97.8%)** | **`+19`** |
| &nbsp;&nbsp;↳ Thin-Wall Shell (`shell`) | `7 / 46` (15.2%) | **`10 / 46` (21.7%)** | **`+3`** |
| **Stage 3 — HLR 4-View Orthographic Drawing + SVG** | **`28 / 46` (60.9%)** | **`46 / 46` (100.0%)** | **`+18` (+39.1 pp)** |
| &nbsp;&nbsp;↳ Stage 4a — Cadio STEP Re-export | `28 / 46` (60.9%) | **`46 / 46` (100.0%)** | **`+18`** |
| **Stage 4 — Independent OCCT 7.9.3 Readback** | **`28 / 46` (60.9%)** | **`46 / 46` (100.0%)** | **`+18` (+39.1 pp)** |
| **End-to-End (All 4 Stages Passed)** | **`27 / 46` (58.7%)** | **`46 / 46` (100.0%)** | **`+19` (+41.3 pp)** |

### B. Combined 100-Case Real-World Open-Hardware Corpus (`H01`–`H100`) & 150-Model Scorecard

| Metric / Stage | `H01`–`H54` (54 cases) | `H55`–`H100` (46 cases) | **All `open-hardware-step` (100 cases)** | `wild-step` (50 cases) | **Combined 150 Models** |
| --- | ---: | ---: | ---: | ---: | ---: |
| Raw STEP Parse / Import | `54 / 54` (100.0%) | `46 / 46` (100.0%) | **`100 / 100` (100.0%)** | `50 / 50` (100.0%) | **`150 / 150` (100.0%)** |
| Raw Structural Validate (`0` healed) | `54 / 54` (100.0%) | `46 / 46` (100.0%) | **`100 / 100` (100.0%)** | `50 / 50` (100.0%) | **`150 / 150` (100.0%)** |
| **Stage 1 — Import, Validate, Watertight, Volume** | `53 / 54` (98.1%) | `46 / 46` (100.0%) | **`99 / 100` (99.0%)** | `50 / 50` (100.0%) | **`149 / 150` (99.3%)** |
| **Stage 2 — Local Edit (bore / fillet / shell)** | `53 / 54` (98.1%) | `46 / 46` (100.0%) | **`99 / 100` (99.0%)** | `48 / 50` (96.0%) | **`147 / 150` (98.0%)** |
| &nbsp;&nbsp;↳ Through-Bore (`cut_through_hole`) | `32 / 54` (59.3%) | `22 / 46` (47.8%) | **`54 / 100` (54.0%)** | `46 / 50` (92.0%) | **`100 / 150` (66.7%)** |
| &nbsp;&nbsp;↳ Edge Fillet (`fillet_edges`) | `52 / 54` (96.3%) | `45 / 46` (97.8%) | **`97 / 100` (97.0%)** | `46 / 50` (92.0%) | **`143 / 150` (95.3%)** |
| &nbsp;&nbsp;↳ Thin-Wall Shell (`shell`) | `9 / 54` (16.7%) | `10 / 46` (21.7%) | **`19 / 100` (19.0%)** | `40 / 50` (80.0%) | **`59 / 150` (39.3%)** |
| **Stage 3 — HLR 4-View Orthographic Drawing + SVG** | `53 / 54` (98.1%) | `46 / 46` (100.0%) | **`99 / 100` (99.0%)** | `50 / 50` (100.0%) | **`149 / 150` (99.3%)** |
| **Stage 4 — STEP Re-export + OCCT 7.9.3 Readback** | `53 / 54` (98.1%) | `46 / 46` (100.0%) | **`99 / 100` (99.0%)** | `50 / 50` (100.0%) | **`149 / 150` (99.3%)** |
| **End-to-End (All 4 Stages Passed)** | `53 / 54` (98.1%) | `46 / 46` (100.0%) | **`99 / 100` (99.0%)** | `48 / 50` (96.0%) | **`147 / 150` (98.0%)** |

> **Honest single Stage-1 refusal across all 100 open-hardware models (`H38`)**: In `38_rhino_xy_stepper_102b_asm.step`, `101 / 102` solids tessellate strictly 2-manifold watertight; `body[1]` has two distinct upstream B-Rep edges authored coincident in 3D along a `0.1 mm` pinch line where two 90° solid corners kiss (4 triangles sharing one 3D segment, `0` open edges). Cadio intentionally keeps `tessellate::is_closed` strict 2-manifold rather than masking 4-use edges.

## 3. Physics-Limit Hot-Path Optimization Results (Before vs. After)

Measured on `linux-x64` (`--profile ci`, `cadio-kernel`/`cadio-model` at `opt-level = 2`, live OCCT 7.9.3) comparing `main @ 706df74f` against the final branch state (`0` timeouts, `0` healing):

### A. Aggregate Suite Timings

| Corpus & Phase | `main @ 706df74f` | Final Optimized | Speedup |
| --- | ---: | ---: | ---: |
| `H01`–`H54` Total Cadio Wall Time (`54` models, incl. `H42` timeout -> PASS) | `520.27s` (`52/54`) | **`291.85s`** (`53/54`) | **`1.78×`** |
| &nbsp;&nbsp;↳ Stage 1 (Import + Validate + Volume + Tessellate) | `92.76s` | **`47.93s`** | **`1.94×`** |
| &nbsp;&nbsp;↳ Stage 2 (Local Edits: bore / fillet / shell) | `208.44s` | **`115.47s`** | **`1.81×`** |
| &nbsp;&nbsp;↳ Stage 3 (4-View HLR Orthographic Drawing + SVG) | `133.72s` | **`119.54s`** | **`1.12×`** |
| &nbsp;&nbsp;↳ Stage 4a (STEP Re-export Serialization + Validate) | `40.31s` | **`8.91s`** | **`4.52×`** |
| `H55`–`H100` Total Cadio Time (`27/46` base -> `46/46` passing!) | `174.55s` (`27/46`) | **`141.87s`** (`46/46`) | **`1.23×`** (on `1.70×` more passing models) |
| `wild-step` `W01`–`W50` Total Cadio Time (`50` models) | — | **`31.32s`** (`48/50` All-4) | `0` regressions (`+1` fillet, `+1` shell) |

### B. Key Per-Model Hot-Path Speedups

| Model | Bottleneck Eliminated | Before | Final | Speedup |
| --- | --- | ---: | ---: | ---: |
| `H73` | Analytic ray-face + `PointClassifier` hoist + watertight Stage-2 bore | `12.55s` | **`1.61s`** | **`7.79×`** |
| `H60` | Exact separable Rodrigues `Revolution` HLR grid (`38.40s -> 7.32s` HLR) | `38.40s` (HLR, post-S1 fix) | **`7.32s`** | **`5.25×`** (HLR) |
| `H42` | HLR shared `SceneFaceCache` + analytic rays + `TrimProjection` warm-start + `IsoVSlice` | `45.05s` (TIMEOUT) | **`8.79s`** | **`5.12×`** |
| `H63` | `TrimProjection::sample_curve` `verified_gap` warm-start + `IsoVSlice` + `invert_nurbs_ring` | `29.46s` (Wave 2 post-S1 fix) | **`7.97s`** | **`3.70×`** |
| `H78` | Analytic ray-face + `PointClassifier` hoist + zero-alloc STEP writer | `22.06s` | **`7.22s`** | **`3.05×`** |
| `H05` | Zero-alloc STEP writer + analytic ray-face + `PointClassifier` hoist + `IsoVSlice` | `27.76s` | **`10.37s`** | **`2.68×`** |
| `H64` | Analytic ray-face + `PointClassifier` hoist + `IsoVSlice` + zero-alloc STEP writer | `33.55s` | **`13.87s`** | **`2.42×`** |
| `H48` | Analytic ray-face + exact hodograph/separable HLR + `IsoVSlice` (`1.37M` tris) | `26.02s` | **`11.27s`** | **`2.31×`** |
| `H28` | HLR shared cache + `PointClassifier` hoist + zero-alloc STEP writer | `20.11s` | **`10.84s`** | **`1.86×`** |
| `H34` | Shared HLR cache + `PointClassifier` hoist + `IsoVSlice` (`542` faces, `1.60M` tris) | `29.96s` | **`16.64s`** | **`1.80×`** |
| `H11` | Shared HLR cache + `TrimProjection` warm-start + analytic ray-face | `13.55s` | **`7.82s`** | **`1.73×`** |
| `H27` | Hoisted `PointClassifier` & face domains in `fuse_region` + HLR shared cache (`41` solids) | `39.50s` | **`26.87s`** | **`1.47×`** |
| `H13` | Analytic ray-face + `PointClassifier` hoist + zero-alloc STEP writer | `15.54s` | **`11.51s`** | **`1.35×`** |
| `H31` | Flat-`Vec` `is_closed` + `IsoVSlice` + `evaluate_curve_d1` + `OnEdge` CDT precision (`54` solids) | `27.50s` | **`21.79s`** | **`1.26×`** |

### C. Algorithmic Hot-Path Optimizations Landed

1. **Single-buffer zero-allocation STEP writer (`crates/cadio-exchange/src/step/{mod.rs,syntax.rs,assembly.rs,pmi_ap242.rs}`)**: replaced `Vec<String>` + per-entity `format!` allocations with a single pre-sized `Entities { buf: String }` and direct `push_real`/`push_references` formatting (`4.52×` faster `H01`–`H54` STEP export).
2. **Hoisted `PointClassifier` & face/domain lookup tables in `fuse_region` & `split_solid_by_sheet_with_options` (`crates/cadio-kernel/src/fuse/mod.rs`)**: replaced per-face `classify_point(other, ...)` (which rebuilt the entire solid classifier `O(F_A × F_B)` times) and per-pair shell scans / `face_domain` recomputations with hoisted `PointClassifier::new` and `O(1)` indexed face/domain tables.
3. **Exact closed-form analytic ray-face intersection + lazy `OnceLock<Vec<PatchCell>>` (`crates/cadio-kernel/src/classify/{ray.rs,point.rs}`)**: eliminated `PatchCell` grid construction for `Plane`, `Cylinder`, `Sphere`, and `Cone` faces, enforced unconditional `chart.range` bounds on analytic hits, removed redundant `surface.eval` in `newton_hit`, and added 3-of-5 early majority exit in `PointClassifier::classify`.
4. **HLR shared `SceneFaceCache`, conservative B-spline hodograph normal-cone culling, and exact separable analytic silhouette grids (`crates/cadio-kernel/src/hlr.rs`, `crates/cadio-kernel/src/hlr/{extract.rs,silhouette.rs,occlusion.rs,bounds.rs}`)**: shared `SceneFaceCache` across all 4 orthographic views, added mathematically conservative interval B-spline hodograph normal-cone culling (polynomial and rational) with `IsoVSlice`-accelerated full fine-grid marching on non-culled NURBS patches (zero heuristic cell skipping), replaced per-point `Torus`/`Revolution` normal evaluations with exact separable trig/Rodrigues fine grids (`H60` HLR `38.40s -> 7.32s`), added 0-eval planar bilinear NURBS shortcut, and extracted `hlr/silhouette.rs` to stay cleanly under the 1,500-LOC ratchet.
5. **NURBS projection & mass integration hot paths (`crates/cadio-kernel/src/{nurbs.rs,nurbs/projection.rs,mass/regular.rs,tessellate/trimmed.rs,tessellate/refine.rs,pcurve.rs}`)**: bounded `TrimProjection::sample_curve` and `invert_nurbs_ring` warm-start continuation by a non-ratcheting globally verified offset (`verified_gap`), added zero-alloc reusable `IsoVSlice` collapsing the `v`-basis once per `strip` call, replaced `invert_nurbs_ring`'s 6× escalating `nurbs::invert` loop with face-tolerance warm-starting + single `TrimProjection` fallback, switched position-only NURBS calls to `evaluate_point`, and added zero-allocation `evaluate_curve_d1` for `Revolution`/`Extrusion`.
6. **Validation, tessellation & shell incidence (`crates/cadio-kernel/src/{validate.rs,tessellate.rs,tessellate/periodic.rs,shell/offset.rs}`)**: added an exact O(1) endpoint fast-path in `validate::on_curve` (preserving `distance_to_curve`'s chord-sagitta contract while eliminating `1,025`-eval scans on valid spline endpoints), tried exact `mass::try_volume` before tessellation inside `validate_solid`, replaced `BTreeMap` edge counting in `tessellate::is_closed` with flat-`Vec` sort-and-scan, fixed `angular_grid_scaled` to preserve interior lattice points landing on non-constraint interior diagonals (`OnEdge` — cutting `H31` Fuselage volume error from `9.53e-4` to `6.79e-4`!), and added `OffsetIncidence` O(1) vertex/edge face lookup in `shell/offset.rs`.

## 4. Wave 2 Ranked Failure Clusters & Root Causes Closed (`H55`–`H100`)

| Rank | Failure Cluster (`H55`–`H100`) | Cases | Affected IDs | Root-Cause Fix & Disposition |
| ---: | --- | ---: | --- | --- |
| 1 | **Watertight tessellation closure (`mesh_not_closed`) on valid solids** | `9` *(+1 S2: `H73`)* | `H57`, `H59`, `H61`, `H63`, `H66`, `H68`, `H79`, `H83`, `H100` | **FIXED (`9 / 9` All-4)**: loop-trimmed `Extrusion`, wrapped multi-loop & `!closed_u && closed_v` NURBS transpose, `cylinder_domain_strip` curved-rim guard, `period_u` unwrapping, `angular_grid_scaled` (preserving non-constraint `OnEdge` interior lattice samples), Tier-2 `spade` `cdt_triangulate_pslg`, open+closed `snap_corners`, `split_aliased_band_chords`. |
| 2 | **Missing STEP entity subset readers & scope isolation** | `4` | `H69`, `H71`, `H72`, `H84` | **FIXED (`4 / 4` All-4)**: `DEGENERATE_TOROIDAL_SURFACE` (`.T.`) reader + positive-major writer (preserving `TOROIDAL_SURFACE` for negative-major lemon tori like `H79`), unbound complex `DRAUGHTING_MODEL` scope isolation in `import_scope.rs` (`H71`, while continuing to explicitly refuse unapplied geometry-bearing `MAPPED_ITEM`/`REPRESENTATION_MAP`), non-length unit guard (`MASS_MEASURE_WITH_UNIT`/`CONVERSION_BASED_UNIT`, `H84`), and STEP `LINE` geometric offset preservation (`H69`). |
| 3 | **Volume mismatch on `SURFACE_OF_REVOLUTION` / lemon torus** | `2` *(+`H79`)* | `H60`, `H90`, `H79` | **FIXED (`3 / 3` All-4)**: exact Green's-theorem `mass/revolution.rs` integrals (`H60`, `H90`); lemon-torus `R <= 0` admission + exact off-origin polar-cap `(-periodic_c_dot_rho_du) * j1` term (`H79` `rel=3.93e-6`). |
| 4 | **Siemens NX tolerances, spline intervals & NURBS triangle-inequality mass** | `2` *(+`H64`)* | `H55`, `H56`, `H64` | **FIXED (`3 / 3` All-4)**: `bounded_spline()` boundary guard, tight analytic tolerance margin vs mixed-length NURBS per-edge widening in `pmi.rs`, triangle-inequality vertex-to-surface projection (`vertex.tolerance + edge_tol`) in `mass/regular.rs`. |
| 5 | **Stage-2 local edits on NURBS, Onshape & `BREP_WITH_VOIDS` solids** | `2` *(+`H83`)* | `H67`, `H73`, `H83` | **FIXED (`3 / 3` All-4)**: watertight Stage-2 tessellation, truncated cone frustum `apex` exemption, blend-prism AABB separation, and exact trigonometric arc-AABB (`curve_conservative_bounds`) cavity clearance in `blend/clearance.rs`. |
| 6 | **`BREP_WITH_VOIDS` `.T.` `ORIENTED_CLOSED_SHELL` rejection** | `1` *(all 6/6 void cases now pass!)* | `H70` | **FIXED (`6 / 6` void cases All-4)**: accept both `.T.` and `.F.` `ORIENTED_CLOSED_SHELL` in `part21_shells.rs` and normalize void orientations consistently. |

## 5. Per-Exporter, Per-Unit & Per-Schema Breakdown (All 100 Open-Hardware Cases)

| CAD Exporter Family | Total | Stage 1 | Stage 2 | Stage 3 (HLR) | Stage 4 (OCCT 7.9.3) | All 4 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `Autodesk Fusion (ATF)` | 23 | `22/23` | `22/23` | `22/23` | `22/23` | **`22/23`** |
| `SolidWorks` | 13 | `13/13` | `13/13` | `13/13` | `13/13` | **`13/13`** |
| `Onshape` | 12 | `12/12` | `12/12` | `12/12` | `12/12` | **`12/12`** |
| `FreeCAD` | 11 | `11/11` | `11/11` | `11/11` | `11/11` | **`11/11`** |
| `Open CASCADE` | 8 | `8/8` | `8/8` | `8/8` | `8/8` | **`8/8`** |
| `build123d` | 7 | `7/7` | `7/7` | `7/7` | `7/7` | **`7/7`** |
| `Siemens NX` | 4 | `4/4` | `4/4` | `4/4` | `4/4` | **`4/4`** |
| `Autodesk Inventor` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | **`3/3`** |
| `CATIA V5` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | **`3/3`** |
| `KiCad` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | **`3/3`** |
| `PTC Creo` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | **`3/3`** |
| `Rhino 7` | 2 | `2/2` | `2/2` | `2/2` | `2/2` | **`2/2`** |
| `Shapr3D` | 2 | `2/2` | `2/2` | `2/2` | `2/2` | **`2/2`** |
| `Forma` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | **`1/1`** |
| `HOOPS Exchange` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | **`1/1`** |
| `Solid Edge` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | **`1/1`** |
| `SolidCraft` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | **`1/1`** |
| `ST-DEVELOPER` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | **`1/1`** |
| `zoo.dev (KCL)` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | **`1/1`** |

| Dimension | Bucket | Total | Stage 1 | All 4 |
| --- | --- | ---: | ---: | ---: |
| Unit | `MM` | 82 | `81/82` | **`81/82`** |
| Unit | `M` | 11 | `11/11` | **`11/11`** |
| Unit | `INCH` | 4 | `4/4` | **`4/4`** |
| Unit | `CM` | 3 | `3/3` | **`3/3`** |
| Schema | `AP214` | 71 | `70/71` | **`70/71`** |
| Schema | `AP242` | 19 | `19/19` | **`19/19`** |
| Schema | `AP203` | 10 | `10/10` | **`10/10`** |

## 6. Complete 100-Case Outcome Matrix (`H01`–`H100`)

### Part A — Wave 1 & Wave 2 Preserved Cohort (`H01`–`H54`: `53 / 54` All-4, `0` Regressions, `1.78×` Faster)

| ID | File | Exporter | Unit/AP | Solids | Base (`706df74f`) | Final (S1/S2/S3/S4) | Winner Edit | Cadio Rel Vol Err | OCCT Rel Vol Err | Base Time | Final Time |
| --- | --- | --- | --- | ---: | --- | --- | --- | ---: | ---: | ---: | ---: |
| `H01` | `01_so101_rotation_pitch.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.23e-06 | 2.14e-06 | 8.73s | 4.07s |
| `H02` | `02_so101_4040_base_mount.step` | `Autodesk Fusion (ATF)` | `MM/AP242` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.56e-05 | 1.62e-05 | 16.04s | 7.52s |
| `H03` | `03_odri_timing_pulley.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.30e-09 | 1.30e-09 | 5.68s | 3.44s |
| `H04` | `04_odri_lower_leg_fork.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.60e-10 | 2.19e-07 | 22.53s | 8.02s |
| `H05` | `05_icub_wrist_platform.step` | `PTC Creo` | `MM/AP203` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 7.81e-07 | 1.79e-07 | 27.76s | 10.37s |
| `H06` | `06_icub_wrist_arm3.step` | `PTC Creo` | `MM/AP203` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.04e-07 | 1.04e-08 | 4.92s | 2.21s |
| `H07` | `07_cycloidal_pin_housing.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 3.96e-08 | 2.09e-08 | 25.82s | 22.58s |
| `H08` | `08_hexapod_top_cover.step` | `FreeCAD` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 9.19e-12 | 3.01e-07 | 2.01s | 1.05s |
| `H09` | `09_nanoels_joystick_top.step` | `FreeCAD` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 3.74e-12 | 3.75e-12 | 1.61s | 0.84s |
| `H10` | `10_dexi_top_frame_plate.step` | `Onshape` | `M/AP242` | 1 | ALL-4 | **ALL-4** | `through_bore` | 8.05e-12 | 1.18e-11 | 6.41s | 4.62s |
| `H11` | `11_diff3d_lens_clamp.step` | `Onshape` | `M/AP242` | 1 | ALL-4 | **ALL-4** | `through_bore` | 4.20e-06 | 4.03e-06 | 13.55s | 7.82s |
| `H12` | `12_silakka54_top_frame.step` | `Autodesk Fusion (ATF)` | `MM/AP242` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 6.70e-13 | 5.52e-13 | 0.94s | 0.32s |
| `H13` | `13_silakka54_pcb.step` | `KiCad` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.94e-11 | 2.95e-11 | 15.54s | 11.51s |
| `H14` | `14_build123d_nema17.step` | `build123d` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 3.04e-11 | 3.04e-11 | 0.85s | 0.50s |
| `H15` | `15_gimbal_camera_yoke.step` | `build123d` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.65e-10 | 1.44e-10 | 0.63s | 0.38s |
| `H16` | `16_kamikawa_al_enclosure.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 7.31e-13 | 7.30e-13 | 0.78s | 0.51s |
| `H17` | `17_sayodevice_cnc_case.step` | `Open CASCADE` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.07e-11 | 1.07e-11 | 1.24s | 0.74s |
| `H18` | `18_adafruit_ext_al_box_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 3 | ALL-4 | **ALL-4** | `through_bore` | 2.00e-12 | 2.00e-12 | 0.62s | 0.40s |
| `H19` | `19_adafruit_micro_servo_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 6 | ALL-4 | **ALL-4** | `edge_fillet` | 1.35e-09 | 1.11e-09 | 0.84s | 0.51s |
| `H20` | `20_minipro_gripper_finger_asm.step` | `Open CASCADE` | `MM/AP214` | 8 | ALL-4 | **ALL-4** | `through_bore` | 1.11e-10 | 1.11e-10 | 0.83s | 0.52s |
| `H21` | `21_freecad_pump_iot_asm.step` | `FreeCAD` | `MM/AP214` | 2 | ALL-4 | **ALL-4** | `through_bore` | 1.20e-10 | 1.09e-12 | 9.95s | 5.61s |
| `H22` | `22_ip65_robotics_enclosure_asm.step` | `Open CASCADE` | `MM/AP214` | 2 | ALL-4 | **ALL-4** | `through_bore` | 7.56e-13 | 8.00e-13 | 1.93s | 1.37s |
| `H23` | `23_greenarm_cleanarm_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 37 | ALL-4 | **ALL-4** | `edge_fillet` | 1.86e-09 | 1.86e-09 | 12.92s | 6.93s |
| `H24` | `24_partcad_aero_assembly.step` | `FreeCAD` | `MM/AP214` | 8 | ALL-4 | **ALL-4** | `edge_fillet` | 1.10e-03 | 4.92e-08 | 19.08s | 9.29s |
| `H25` | `25_manuel_wrist_gearbox.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 3.92e-06 | 7.65e-07 | 7.90s | 3.71s |
| `H26` | `26_cycloidal_housing_sw.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 5.57e-12 | 5.57e-12 | 8.82s | 5.09s |
| `H27` | `27_cycloidal_drive_41b_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 41 | ALL-4 | **ALL-4** | `edge_fillet` | 4.79e-07 | 4.81e-09 | 39.50s | 26.87s |
| `H28` | `28_atom_planetary_ring_gear.step` | `Onshape` | `M/AP242` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.01e-07 | 5.82e-11 | 20.11s | 10.84s |
| `H29` | `29_l103_2stage_sun_gear.step` | `build123d` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 7.95e-04 | 4.32e-10 | 3.77s | 4.66s |
| `H30` | `30_chebyshev_pulleys_12b_asm.step` | `Onshape` | `M/AP242` | 12 | ALL-4 | **ALL-4** | `through_bore` | 5.67e-11 | 1.09e-10 | 4.20s | 3.70s |
| `H31` | `31_hornbill_vtol_54b_asm.step` | `FreeCAD` | `MM/AP214` | 54 | ALL-4 | **ALL-4** | `through_bore` | 6.79e-04 | 3.54e-11 | 27.50s | 21.79s |
| `H32` | `32_cam_drone_turntable_18b_asm.step` | `FreeCAD` | `MM/AP214` | 18 | ALL-4 | **ALL-4** | `edge_fillet` | 2.07e-12 | 5.53e-13 | 11.94s | 5.20s |
| `H33` | `33_marvin_gimbal_44b_sw_in.step` | `SolidWorks` | `INCH/AP214` | 44 | ALL-4 | **ALL-4** | `through_bore` | 7.34e-08 | 7.84e-13 | 13.37s | 9.88s |
| `H34` | `34_xlerobot_rgbd_gimbal.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.09e-05 | 4.91e-06 | 29.96s | 16.64s |
| `H35` | `35_odyssey_tvc_gimbal_cm.step` | `Onshape` | `CM/AP242` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.20e-05 | 1.24e-05 | 1.68s | 1.04s |
| `H36` | `36_drone_propeller_sw_in.step` | `SolidWorks` | `INCH/AP203` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.84e-07 | 3.23e-07 | 6.99s | 3.51s |
| `H37` | `37_jxy1_corexy_gantry_37b_asm.step` | `SolidCraft` | `MM/AP242` | 37 | ALL-4 | **ALL-4** | `through_bore` | 1.04e-12 | 9.63e-13 | 4.10s | 3.49s |
| `H38` | `38_rhino_xy_stepper_102b_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 102 | FAIL/FAIL/FAIL/FAIL | FAIL/FAIL/FAIL/FAIL | `—` | 3.27e-06 | — | 3.54s | 1.51s |
| `H39` | `39_chaos_extruder_top.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.24e-09 | 9.09e-10 | 16.23s | 14.21s |
| `H40` | `40_foldarap_x_carriage.step` | `FreeCAD` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 3.52e-11 | 5.54e-11 | 0.77s | 0.53s |
| `H41` | `41_3dloop_extruder_plate.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 7.25e-07 | 2.75e-06 | 7.43s | 4.01s |
| `H42` | `42_not618_corexy_duct_mount.step` | `Onshape` | `M/AP242` | 1 | TIMEOUT | **ALL-4** | `through_bore` | 6.32e-06 | 7.18e-06 | 45.05s | 8.79s |
| `H43` | `43_stepatten_multipcbs_kicad.step` | `KiCad` | `MM/AP214` | 9 | ALL-4 | **ALL-4** | `edge_fillet` | 2.02e-10 | 2.02e-10 | 1.04s | 0.73s |
| `H44` | `44_deskhog_bezel_7b_shapr3d.step` | `Shapr3D` | `MM/AP242` | 7 | ALL-4 | **ALL-4** | `edge_fillet` | 6.53e-09 | 4.28e-09 | 2.21s | 1.79s |
| `H45` | `45_din_rail_pi_mount.step` | `FreeCAD` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.98e-11 | 1.98e-11 | 2.48s | 1.23s |
| `H46` | `46_nema_driver_heatsink.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 4.37e-10 | 7.18e-11 | 5.67s | 3.29s |
| `H47` | `47_qrng_base_bsd3.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 6.66e-09 | 1.84e-08 | 2.00s | 1.39s |
| `H48` | `48_esp_truck_dash_case_sw.step` | `SolidWorks` | `MM/AP203` | 1 | ALL-4 | **ALL-4** | `through_bore` | 4.64e-08 | 3.31e-07 | 26.02s | 11.27s |
| `H49` | `49_cnc_spindle_mount_cc0.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 9.24e-07 | 9.62e-13 | 1.80s | 1.13s |
| `H50` | `50_ballscrew_linear_stage_asm.step` | `FreeCAD` | `MM/AP214` | 3 | ALL-4 | **ALL-4** | `through_bore` | 1.82e-11 | 8.26e-14 | 9.82s | 6.62s |
| `H51` | `51_mgn12_linear_carriage_forma.step` | `Forma` | `M/AP214` | 5 | ALL-4 | **ALL-4** | `through_bore` | 1.07e-08 | 1.60e-11 | 0.21s | 0.15s |
| `H52` | `52_factr_franka_base_sw.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.24e-08 | 8.34e-08 | 13.11s | 6.26s |
| `H53` | `53_agile_3finger_gripper_asm.step` | `Open CASCADE` | `MM/AP214` | 7 | ALL-4 | **ALL-4** | `through_bore` | 1.14e-12 | 1.17e-12 | 0.60s | 0.43s |
| `H54` | `54_ur3e_parallel_gripper_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 4 | ALL-4 | **ALL-4** | `through_bore` | 2.52e-13 | 2.53e-13 | 1.23s | 0.91s |

### Part B — Wave 2 Blind-Selected Expansion Cohort (`H55`–`H100`: `27 / 46` -> **`46 / 46` (`100.0%`)** All-4)

| ID | File | Exporter | Unit/AP | Solids | Base (`706df74f`) | Final (S1/S2/S3/S4) | Winner Edit | Cadio Rel Vol Err | OCCT Rel Vol Err | Base Time | Final Time |
| --- | --- | --- | --- | ---: | --- | --- | --- | ---: | ---: | ---: | ---: |
| `H55` | `55_openbot_rear_compartment_nx.step` | `Siemens NX` | `MM/AP214` | 10 | FAIL/FAIL/FAIL/FAIL (healed) | **ALL-4** | `edge_fillet` | 6.55e-08 | 4.08e-10 | 0.13s | 1.26s |
| `H56` | `56_oomwoo_cliff_bumper_nx2206.step` | `Siemens NX` | `MM/AP242` | 3 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 5.61e-06 | 1.61e-05 | 0.13s | 8.17s |
| `H57` | `57_mriya_header_nx11_asm.step` | `Siemens NX` | `MM/AP214` | 8 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 3.06e-06 | 5.32e-09 | 0.88s | 2.22s |
| `H58` | `58_mrdt_rover_ldd1500_nx12_in.step` | `Siemens NX` | `INCH/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.75e-11 | 2.75e-11 | 0.20s | 0.13s |
| `H59` | `59_lass4u_sensor_box_catia.step` | `CATIA V5` | `MM/AP203` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 4.38e-08 | 3.31e-08 | 1.22s | 3.06s |
| `H60` | `60_piezo_haptic_fingertip_catia.step` | `CATIA V5` | `MM/AP203` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 5.64e-07 | 1.21e-06 | 0.89s | 8.42s |
| `H61` | `61_rtvc_rocket_gimbal_catia.step` | `CATIA V5` | `MM/AP203` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 1.38e-04 | 5.01e-07 | 0.97s | 6.85s |
| `H62` | `62_psas_rocket_recovery_creo_asm.step` | `PTC Creo` | `MM/AP214` | 7 | ALL-4 | **ALL-4** | `edge_fillet` | 9.12e-11 | 3.87e-11 | 8.94s | 5.75s |
| `H63` | `63_x65_snes_port_solidedge.step` | `Solid Edge` | `MM/AP214` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 3.94e-06 | 1.10e-10 | 8.62s | 7.97s |
| `H64` | `64_pantilt_herringbone_gear_inv.step` | `Autodesk Inventor` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 4.30e-09 | 8.00e-09 | 33.55s | 13.87s |
| `H65` | `65_ottercast_amp_case_inv.step` | `Autodesk Inventor` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 1.44e-11 | 1.44e-11 | 0.76s | 0.45s |
| `H66` | `66_reactor_robot_arm_inv_voids_asm.step` | `Autodesk Inventor` | `MM/AP214` | 9 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `through_bore` | 1.05e-10 | 7.89e-11 | 0.62s | 1.35s |
| `H67` | `67_rhinopad_macropad_case_rhino.step` | `Rhino 7` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 2.24e-05 | 3.43e-06 | 7.60s | 2.26s |
| `H68` | `68_cnc_dust_inlet_rhino_in.step` | `Rhino 7` | `INCH/AP203` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 7.42e-07 | 7.38e-07 | 1.85s | 4.62s |
| `H69` | `69_hkcam_enclosure_shapr3d_asm.step` | `Shapr3D` | `MM/AP203` | 3 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 1.06e-07 | 4.02e-09 | 0.07s | 6.32s |
| `H70` | `70_levels54_kbd_case_hoops_voids.step` | `HOOPS Exchange` | `MM/AP203` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 3.81e-07 | 3.85e-07 | 0.10s | 3.07s |
| `H71` | `71_echopilot_drone_case_zoo.step` | `zoo.dev (KCL)` | `MM/AP242` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `through_bore` | 3.16e-12 | 9.20e-10 | 0.05s | 0.29s |
| `H72` | `72_blackpants_backpanel_onshape_m.step` | `Onshape` | `M/AP242` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 2.95e-06 | 2.95e-06 | 0.02s | 4.65s |
| `H73` | `73_leader_arm_base_onshape_m.step` | `Onshape` | `M/AP242` | 1 | PASS/FAIL/PASS/PASS | **ALL-4** | `through_bore` | 1.01e-12 | 2.26e-11 | 12.55s | 1.61s |
| `H74` | `74_tuvk_volume_knob_onshape_asm.step` | `Onshape` | `MM/AP242` | 2 | ALL-4 | **ALL-4** | `through_bore` | 6.61e-12 | 3.15e-11 | 1.27s | 0.68s |
| `H75` | `75_polymath_pstop_led_onshape_m_asm.step` | `Onshape` | `M/AP242` | 17 | ALL-4 | **ALL-4** | `through_bore` | 1.73e-11 | 4.80e-13 | 0.38s | 0.30s |
| `H76` | `76_deimos_daq_terminal_onshape_m_asm.step` | `Onshape` | `M/AP242` | 49 | ALL-4 | **ALL-4** | `edge_fillet` | 1.51e-05 | 4.56e-08 | 1.78s | 1.17s |
| `H77` | `77_allscreen_kbd_key_onshape_m.step` | `Onshape` | `M/AP242` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.81e-11 | 2.81e-11 | 0.71s | 0.38s |
| `H78` | `78_omi_wearable_base_sw2023.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.48e-07 | 1.14e-06 | 22.06s | 7.22s |
| `H79` | `79_tracepaw_tactile_mold_sw2021.step` | `SolidWorks` | `MM/AP214` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 3.93e-06 | 1.77e-07 | 2.84s | 3.81s |
| `H80` | `80_spool_drive_key_sw2025.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.09e-08 | 6.06e-07 | 4.09s | 2.28s |
| `H81` | `81_esp32_lathe_support_sw.step` | `SolidWorks` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 4.98e-12 | 4.97e-12 | 3.42s | 2.61s |
| `H82` | `82_robot_3dprinter_baseplate_atf.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.48e-06 | 1.48e-06 | 14.26s | 6.69s |
| `H83` | `83_mousegoggles_eyepiece_atf_voids.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 2.97e-05 | 3.03e-05 | 0.59s | 2.92s |
| `H84` | `84_elrobot_base_shield_atf_ap242_voids.step` | `Autodesk Fusion (ATF)` | `MM/AP242` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `through_bore` | 1.10e-08 | 8.70e-12 | 0.05s | 0.27s |
| `H85` | `85_grbl_cnc_pendant_atf_asm.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 2 | ALL-4 | **ALL-4** | `edge_fillet` | 7.08e-06 | 7.26e-06 | 9.52s | 2.45s |
| `H86` | `86_gas_detector_base_atf.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 9.31e-10 | 3.53e-12 | 5.10s | 2.90s |
| `H87` | `87_idn60_keyboard_top_atf.step` | `Autodesk Fusion (ATF)` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `edge_fillet` | 4.60e-06 | 4.60e-06 | 9.57s | 4.13s |
| `H88` | `88_pixelclip_case_atf_cm.step` | `Autodesk Fusion (ATF)` | `CM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.64e-09 | 2.64e-09 | 0.15s | 0.10s |
| `H89` | `89_mjmech_odroid_mount_freecad_voids.step` | `FreeCAD` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.09e-11 | 1.09e-11 | 0.82s | 0.58s |
| `H90` | `90_particle_detector_bpx61_freecad_voids.step` | `FreeCAD` | `MM/AP214` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `through_bore` | 2.68e-09 | 2.66e-09 | 0.11s | 0.42s |
| `H91` | `91_topo_arm_pinion_build123d.step` | `build123d` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.17e-10 | 2.17e-10 | 0.57s | 0.43s |
| `H92` | `92_walking_knee_rotor_build123d_asm.step` | `build123d` | `MM/AP214` | 17 | ALL-4 | **ALL-4** | `edge_fillet` | 1.83e-10 | 1.83e-10 | 1.22s | 0.82s |
| `H93` | `93_fpv_vtx_canopy_build123d.step` | `build123d` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 9.74e-11 | 9.74e-11 | 0.68s | 0.46s |
| `H94` | `94_vision_servo_base_build123d.step` | `build123d` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 4.25e-13 | 4.17e-13 | 0.59s | 0.26s |
| `H95` | `95_franklin_drone_unibody_occt.step` | `Open CASCADE` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 1.90e-11 | 1.91e-11 | 1.34s | 0.99s |
| `H96` | `96_onion_ring_smartring_cernohlp_asm.step` | `Open CASCADE` | `MM/AP214` | 31 | ALL-4 | **ALL-4** | `edge_fillet` | 2.67e-10 | 2.67e-10 | 2.94s | 1.96s |
| `H97` | `97_forgecad_sheetmetal_weldment_occt_asm.step` | `Open CASCADE` | `MM/AP214` | 7 | ALL-4 | **ALL-4** | `through_bore` | 5.24e-11 | 1.14e-13 | 1.23s | 1.04s |
| `H98` | `98_ax72_cnc_gearbox_housing_occt.step` | `Open CASCADE` | `MM/AP214` | 1 | ALL-4 | **ALL-4** | `through_bore` | 2.75e-14 | 2.43e-14 | 1.75s | 1.27s |
| `H99` | `99_openpilot_harnessbox_kicad_asm.step` | `KiCad` | `MM/AP214` | 8 | ALL-4 | **ALL-4** | `edge_fillet` | 1.17e-10 | 9.10e-11 | 0.97s | 0.70s |
| `H100` | `100_etkt_labeler_housing_cm.step` | `ST-DEVELOPER` | `CM/AP214` | 1 | FAIL/FAIL/FAIL/FAIL | **ALL-4** | `edge_fillet` | 1.77e-05 | 2.00e-06 | 7.38s | 12.74s |

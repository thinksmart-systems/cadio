# Wild STEP 50-Case 4-Stage Benchmark — Baseline & Kernel Hardening Evidence

This report records the reproducible 4-stage industrial STEP interoperability evaluation
(**Import & Validation -> Local Edit -> HLR Orthographic Drawing -> STEP Re-export & Independent
Open CASCADE 7.9 Readback**) across 50 clean-provenance STEP AP203/AP214/AP242 parts and
assemblies, the unfiltered baseline on `origin/main` (`afd859da`), the ranked Top 5 failure
root causes, and the measured before-vs.-after impact of fixing the Top 2 highest-impact
kernel root causes.

## 1. Provenance, Runtime & Reproduction Commands

- **Host runtime**: `linux-x64`, `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1`, `Python 3.14.10`, `Open CASCADE 7.9.3`
- **Corpus**: [`fixtures/exchange/wild-step/`](../../fixtures/exchange/wild-step/README.md) (`50` cases across `10` industrial categories, `1.98 MiB` total, `100%` independently authored & Apache-2.0 clean provenance)
- **Frozen manifest**: [`fixtures/exchange/wild-step/manifest.json`](../../fixtures/exchange/wild-step/manifest.json) (SHA-256: `60e43dd25455fef1b273687ef4c76978d28d1be1a6dcfd2a6b960c4c585c0932`)
- **Generator**: [`scripts/wild-step-gen/generate.cpp`](../../scripts/wild-step-gen/generate.cpp) (standalone C++17 tool using live OCCT 7.9.3; Cadio's Rust workspace has zero OCCT dependency). Determinism verified: `50/50` byte-identical on regeneration, `50/50` certified valid by OCCT `check-step-transfer --measure-solids`, `0` host-path leaks.
- **Harness**: [`scripts/wild_step_bench.py`](../../scripts/wild_step_bench.py) + [`crates/cadio-exchange/examples/wild_step_bench.rs`](../../crates/cadio-exchange/examples/wild_step_bench.rs) (per-case subprocess isolation, `30s` timeout, non-panicking `catch_unwind`).

Reproduce every number offline:

```sh
# 1. Verify pinned SHA-256 digests of all 50 clean-provenance STEP fixtures
(cd fixtures/exchange/wild-step && sha256sum -c sha256sums.txt)

# 2. Run the full 50-case 4-stage benchmark (automatically compiles check-step-transfer when OCCT 7.9 is installed)
python3 scripts/wild_step_bench.py

# 3. Run targeted kernel unit tests & exchange wild-STEP regression tests (with live OCCT 7.9 readback)
cargo test --offline --locked --profile ci -p cadio-kernel --lib -- nurbs::tests nurbs_ops::tests mass::sphere::tests
bash scripts/check-step-transfer.sh
```

## 2. Honest Before vs. After Pass-Rate Table (50 Cases)

Stage definitions (evaluated strictly on the full `50`-case denominator; downstream stages are
marked `FAIL` whenever Stage 1 fails):

- **Stage 1 — STEP Import & Validation**: import into `Unit::Millimetre`, optional `HealOptions::industrial()`, exact solid count parity, `BodyKind::Solid`, `validate()` pass, watertight `tessellate()` (`is_closed == true`), and `mass::volume()` within `1e-2` relative error of OCCT 7.9 ground truth.
- **Stage 2 — Local Edit**: deterministic probes for through-bore (`cut_through_hole`), edge fillet (`fillet_edges`, up to 32 edges), and thin-wall shell (`shell`), each requiring `validate()` + watertight `is_closed(&tris)`. Stage 2 passes if at least one local edit succeeds; per-operation pass rates and refusals are reported separately.
- **Stage 3 — HLR Orthographic Drawing**: 4-view `orthographic_sheet` (`Front`, `Top`, `Right`, `Iso`) + `svg_sheet` verifying non-empty finite segments, visible/silhouette coverage, consistent 2D bounds (`<= 3x` model diagonal), and valid `NaN`-free SVG.
- **Stage 4 — STEP Re-export & Independent OCCT 7.9 Readback**: `write_step` / `write_step_assembly` re-export certified by standalone `check-step-transfer --measure-solids` (`BRepCheck_Analyzer::IsValid()`, exact solid count, volume within `1e-2` relative error).

| Metric / Stage | Baseline (`origin/main` `afd859da`) | After Root-Cause Fixes #1 & #2 | After `HYPERBOLA` Conic Closure | After General Bore & Torus Offset Shell | Total Delta |
| --- | ---: | ---: | ---: | ---: | ---: |
| Raw STEP Parse / Import | `47 / 50` (94.0%) | `49 / 50` (98.0%) | `50 / 50` (100.0%) | **`50 / 50` (100.0%)** | **`+3`** |
| Raw Structural Validate (pre-heal) | `47 / 50` (94.0%) | `49 / 50` (98.0%) | `50 / 50` (100.0%) | **`50 / 50` (100.0%)** | **`+3`** |
| **Stage 1 — STEP Import & Validation (watertight + volume)** | **`45 / 50` (90.0%)** | **`49 / 50` (98.0%)** | **`50 / 50` (100.0%)** | **`50 / 50` (100.0%)** | **`+5`** |
| **Stage 2 — Local Edit (any of bore / fillet / shell)** | **`42 / 50` (84.0%)** | **`44 / 50` (88.0%)** | **`45 / 50` (90.0%)** | **`48 / 50` (96.0%)** | **`+6`** |
| &nbsp;&nbsp;↳ Through-Bore (`cut_through_hole`) | `3 / 50` (6.0%) | `3 / 50` (6.0%) | `3 / 50` (6.0%) | **`46 / 50` (92.0%)** | **`+43`** |
| &nbsp;&nbsp;↳ Edge Fillet (`fillet_edges`) | `40 / 50` (80.0%) | `42 / 50` (84.0%) | `43 / 50` (86.0%) | **`43 / 50` (86.0%)** | **`+3`** |
| &nbsp;&nbsp;↳ Thin-Wall Shell (`shell`) | `35 / 50` (70.0%) | `35 / 50` (70.0%) | `37 / 50` (74.0%) | **`39 / 50` (78.0%)** | **`+4`** |
| **Stage 3 — HLR 4-View Orthographic Drawing + SVG** | **`45 / 50` (90.0%)** | **`49 / 50` (98.0%)** | **`50 / 50` (100.0%)** | **`50 / 50` (100.0%)** | **`+5`** |
| &nbsp;&nbsp;↳ Stage 4a — Cadio STEP Re-export | `45 / 50` (90.0%) | `49 / 50` (98.0%) | `50 / 50` (100.0%) | **`50 / 50` (100.0%)** | **`+5`** |
| **Stage 4 — Independent OCCT 7.9 Readback (`check-step-transfer`)** | **`45 / 50` (90.0%)** | **`49 / 50` (98.0%)** | **`50 / 50` (100.0%)** | **`50 / 50` (100.0%)** | **`+5`** |
| **End-to-End (All 4 Stages Passed)** | **`42 / 50` (84.0%)** | **`44 / 50` (88.0%)** | **`45 / 50` (90.0%)** | **`48 / 50` (96.0%)** | **`+6`** |

## 3. Baseline Top 5 Failure Root-Cause Clusters (Zero Sugarcoating)

On the unmodified `origin/main` baseline (`42 / 50` end-to-end, `8` cases failing at least one stage):

| Rank | Baseline Failure Cluster | Cases | Affected IDs | Disposition |
| ---: | --- | ---: | --- | --- |
| 1 | **Stage 2 local edits unsupported/failing on swept toroidal & spline pipes** (`cut_through_hole` previously plate-only; `shell` failed `curve off surface` on toroidal elbow rims `W16`/`W17`; `fillet_edges` fails `curve off surface` on `W16`/`W17` and refuses spline rims on `W20`) | `3` | `W16`, `W17`, `W20` | **FIXED for `shell` (`W16`, `W17`) & general `cut_through_hole` (`W16`, `W17`, `W20`)** — all 3 now pass `4/4`! Toroidal elbow `fillet` remains open |
| 2 | **>30s timeout during NURBS blend PCurve reconstruction on lofted high-degree B-spline solids** (`O(M^2)` adaptive `fit_cubic_curve` + un-warm-started `project_spline` refining all 6 seeds even after exact convergence + heap allocs at degree `>7`) | `2` | `W26`, `W27` | **FIXED (Root Cause #1)** — both now pass all 4 stages (`4/4`)! |
| 3 | **Boolean-trimmed `SurfaceDef::Extrusion` tessellates non-watertight (`mesh_not_closed`)** (inner elliptical wall resampled raw `ELLIPSE` generator instead of shared `edge_cache` NURBS rims, creating T-junction cracks against planar caps) | `1` | `W30` | **FIXED (Root Cause #2b)** — now watertight, passes S1/S3/S4 (`rel_vol_err = 1.20e-5`)! |
| 4 | **Trimmed `SurfaceDef::Sphere` mass/area silently returns `0.0` on non-circular B-spline trims** (`W33` sphere with off-axis bore measured `-1603.797 mm^3` — bore wall only — vs. ground truth `+14790.703 mm^3`) | `1` | `W33` | **FIXED (Root Cause #2a)** — now exact `+14790.7032 mm^3` (`rel_err = 9.85e-12`), passes S1/S3/S4! |
| 5 | **Out-of-closure STEP `HYPERBOLA` conic entity** (hex nut conical bevel intersecting flat hex faces) | `1` | `W05` | **FIXED (`support-step-hyperbola-conic`)** — exact rational degree-2 NURBS conversion; now passes all 4 stages (`4/4`, OCCT `rel_vol_err = 2.61e-08`)! |

## 4. Root Causes Fixed in `cadio-kernel`

### Root Cause #1 — Quadratic `O(M^2)` Cubic Fitting & Uncached High-Degree NURBS Surface Projection (`W26`, `W27`)

- **Diagnosis**: Live backtrace on `W26` (`26_lofted_square_to_circle.step`, degree-8 OCCT `ThruSections` NURBS) and `W27` (`27_lofted_twisted_blade.step`, degree-13 NURBS) showed Stage 1 completing cleanly, followed by a `>30s` hang inside `blend::imported_fillet::sync_blend_pcurves -> heal::pcurve_repair::reconstruct_pcurve -> nurbs_ops::fit_cubic_curve -> surface_eval::project_spline`. `fit_cubic_curve` recomputed every span from scratch on every bisection (`~39,520` evaluations at `max_spans = 64`), `project_spline` ran all 6 Newton seeds even after seed #1 hit `1e-13` and computed full partial derivatives on the `9x9` coarse grid, `reconstruct_pcurve` discarded its initial 17-station UV estimates instead of warm-starting `refine_spline`, and `nurbs::MAX_INLINE_DEGREE = 7` caused 12 heap allocations per evaluation on degree `8..16` OCCT lofts.
- **Fix**:
  1. `crates/cadio-kernel/src/nurbs_ops.rs`: cached per-knot `(point, tangent)` and per-span `(segment, error)` in `fit_cubic_curve`, reducing adaptive bisection from `O(M^2)` to `O(M)` with bit-identical results.
  2. `crates/cadio-kernel/src/nurbs.rs`: added position-only `evaluate_point` (skipping derivative basis computation) and raised `MAX_INLINE_DEGREE` from `7` to `16`.
  3. `crates/cadio-kernel/src/surface_eval.rs`: used `evaluate_point` for `project_spline` coarse grid and `refine_spline` backtracking, and broke early once a seed converges within `1e-12 * (1 + |target|)`.
  4. `crates/cadio-kernel/src/heal/pcurve_repair.rs`: warm-started `refine_spline` from interpolated/previous UV coordinates in `reconstruct_pcurve` before falling back to full grid search.
- **Impact**: `W26` dropped from `>30s` timeout to **`6.16s`** total (`4/4` stages PASS, OCCT readback `rel_vol_err = 3.19e-12`); `W27` dropped from `>30s` timeout to **`14.54s`** total (`4/4` stages PASS, OCCT readback `rel_vol_err = 8.43e-13`).

### Root Cause #2 — Trimmed Analytic Surface Mass & Watertight Tessellation Gaps (`W33`, `W30`)

- **2a — Trimmed `SurfaceDef::Sphere` Stokes' Boundary Integration (`W33`)**:
  - **Diagnosis**: `mass::volume_term` and `mass::surface_area` fell through to `sphere::patch_area` (which only accepts `>= 3` great-circle polygon corners) and returned `0.0` whenever a spherical face was trimmed by non-circular curves (such as an off-axis cylinder-sphere B-spline intersection). On `W33`, this omitted the entire sphere shell and reported `-1603.797 mm^3` instead of `+14790.703 mm^3`.
  - **Fix**: Added `crates/cadio-kernel/src/mass/sphere.rs` implementing exact Stokes'/Green's-theorem 16-point Gauss-Legendre integration over spatial coedges in an automatically pole-avoiding orthonormal frame `(e1, e2, e3)`, wired into `crates/cadio-kernel/src/mass.rs`.
  - **Impact**: `W33` volume error dropped from **`111%` (wrong sign)** to **`9.85e-12`** (`14790.7032 mm^3` vs. `14790.7032 mm^3`), passing Stage 1, Stage 3 HLR, and Stage 4 independent OCCT 7.9 readback (`rel_err = 3.40e-12`).
- **2b — Conforming `edge_cache` Tessellation for Boolean-Trimmed `SurfaceDef::Extrusion` (`W30`)**:
  - **Diagnosis**: `tessellate.rs` tessellated `SurfaceDef::Extrusion` by resampling its raw `generator` curve (`ellipse_points`), ignoring `edge_cache`. When OCCT boolean cuts replace a rim with a `B_SPLINE_CURVE_WITH_KNOTS` edge (`W30` inner elliptical passage), planar caps sample the `edge_cache` NURBS curve while the extruded wall samples the analytic `ELLIPSE`, producing T-junction open edges (`mesh_not_closed`).
  - **Fix**: Added `extrusion_band` in `crates/cadio-kernel/src/tessellate/rings.rs` (wired into `crates/cadio-kernel/src/tessellate.rs`) to consume the exact shared `edge_cache` rim chains via `ring_of_chain_cached` whenever a closed extruded wall spans two constant-elevation closed rim chains, oriented directly against `SurfaceEval::eval().normal * face.sense.sign()`.
  - **Impact**: `W30` now tessellates `100%` watertight (`is_closed == true`), passing Stage 1 (`69 ms`), Stage 3 HLR, and Stage 4 OCCT 7.9 readback (`rel_vol_err = 1.20e-5`).

### Exact STEP `HYPERBOLA` Conic Closure (`W05`, OpenSpec `support-step-hyperbola-conic`)

- **Diagnosis**: Conical bevel intersections against flat hex faces in `W05` (`05_hex_flange_nut.step`) emit 6 ISO 10303-42 `HYPERBOLA` curves wrapped by `SURFACE_CURVE`.
- **Fix**: Added `crates/cadio-exchange/src/step/hyperbola.rs` converting bounded 3D and 2D `HYPERBOLA` arcs into exact rational degree-2 NURBS curves (`C0 = P(t0)`, `C1 = O + (P(tm) - O) / cosh(alpha)`, `C2 = P(t1)`, middle weight `w = cosh(alpha)`), subdividing spans `|dt| > 1.0` for numerical conditioning, validating positive finite semi-axes and positive-branch vertex incidence, and preserving `StepError::Unknown` for out-of-closure entities (`CLOTHOID`).
- **Impact**: `W05` now passes **all 4 stages** (`0.32 s`, `edge_fillet` winner, Cadio `rel_vol_err = 6.91e-10`, independent OCCT 7.9.3 readback `rel_vol_err = 2.61e-08`), lifting `wild-step` Stage 1 / Stage 3 / Stage 4 to **`50 / 50` (`100.0%`)** with `0` solids requiring healing and end-to-end all-4 pass rate to **`45 / 50` (`90.0%`)**.

### Toroidal Pipe Elbow Closed-Rim Offset Fitting (`W16`, `W17`)

- **Diagnosis**: On `W16` (`16_elbow_pipe_90deg.step`) and `W17` (`17_hollow_elbow_tube.step`), `shell::offset::compute_offset_edge_curve` assumed every closed circular edge remains a circle when projected onto its shifted cap plane. When a planar end-cap shifts parallel to a torus meridian plane, its intersection with the offset torus is no longer a circle, causing `validate()` to fail with `curve off surface`.
- **Fix**: `crates/cadio-kernel/src/shell/offset.rs` verifies that the candidate shifted circle actually lies on all adjacent offset surfaces within `tolerance.linear()` and falls back to `fit_offset_nurbs_curve()` with local-normal surface-offset seeding for closed rims (where normals rotate 360°).
- **Impact**: Both **`W16`** and **`W17`** now pass thin-wall `shell()` (`validate()` + watertight `is_closed` + OCCT 7.9.3 readback), lifting `wild-step` `shell` pass rate to **`39 / 50` (`78.0%`)** and end-to-end all-4 pass rate to **`48 / 50` (`96.0%`)** (`swept_pipes: 5 / 5`).

## 5. Post-Fix Local-Edit Refusal Breakdown (50 Stage-1 Passing Solids)

Honest breakdown of individual local-edit refusals/failures across all 50 solids passing Stage 1:

| Operation & Normalized Refusal / Failure Signature | Count |
| --- | ---: |
| `edit_shell: degenerate input: offset surfaces do not meet at vertex within tolerance` | `3` |
| `edit_bore: unsupported capability \`boolean removal\`: the tool lies outside the stock material and removes nothing` | `2` |
| `edit_fillet: result failed the \`curve off surface\` check` | `2` |
| `edit_fillet: unsupported capability \`round all four top edges of a box\`: Edge(N) is bounded by 1 faces, expected 2 for a solid blend` | `2` |
| `edit_shell: unsupported capability \`boolean removal\`: closed rim curve is not a circle` | `2` |
| `edit_shell: watertight: mesh_not_closed` | `2` |
| `edit_bore: unsupported capability \`boolean removal\`: edge 47 is named by 1 faces (63): the result is not a closed manifold` | `1` |
| `edit_bore: unsupported capability \`boolean removal\`: tangent contact leaves a non-manifold pinch vertex` | `1` |
| `edit_fillet: result failed the \`edge use\` check` | `1` |
| `edit_fillet: unsupported capability \`round all four top edges of a box\`: a solid's edge Edge(N) is bounded by exactly two faces` | `1` |
| `edit_fillet: unsupported capability \`round all four top edges of a box\`: this build blends a straight edge or a circular rim` | `1` |
| `edit_shell: degenerate input: the offset trim leaves its supporting surfaces` | `1` |
| `edit_shell: result failed the \`Euler characteristic\` check` | `1` |
| `edit_shell: unsupported capability \`boolean removal\`: inner offset shell requires boolean trimming` | `1` |
| `edit_shell: unsupported capability \`boolean removal\`: surface kind is outside the offset closure` | `1` |

### Remaining Honest Open Gaps (for Future Kernel Waves)

1. **Seam-edge single-face solids in Stage 2 (`W30`, `W33`, `2 / 50`)**: `W30` (hollow elliptical duct) and `W33` (bored sphere) pass Stage 1, Stage 3 HLR, and Stage 4 OCCT 7.9.3 readback, but their deterministic bore probes fall inside the central void (`tool lies outside the stock material`) and their single-face seam / non-circular NURBS rims remain outside the current fillet/shell closure.
2. **Toroidal pipe elbow `fillet_edges` (`W16`, `W17`)**: Thin-wall `shell()` and `cut_through_hole()` both pass `4/4`, while `fillet_edges` on toroidal end-cap rims still fails `curve off surface` (blend rolling-ball relimit work is tracked separately).

## 6. Per-Category Pass Rates (Latest)

| Category | Total | Stage 1 (Import) | Stage 2 (Edit) | Stage 3 (HLR) | Stage 4 (OCCT 7.9) | All 4 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `flanges_plates` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `housings_fillets` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `revolved_turned` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `swept_pipes` | 5 | `5/5` | **`5/5`** | `5/5` | `5/5` | **`5/5`** |
| `thin_shells_pockets` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `freeform_nurbs_lofts` | 5 | `5/5` | `4/5` | `5/5` | `5/5` | `4/5` |
| `intersections_seams` | 5 | `5/5` | `4/5` | `5/5` | `5/5` | `4/5` |
| `units_schemas` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `assemblies` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `industrial_composite` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |

## 7. Complete 50-Case Before vs. After Outcome Matrix

| ID | File | Schema / Unit | Before (S1/S2/S3/S4) | After (S1/S2/S3/S4) | Winner Edit | OCCT Rel Vol Err | Notes |
| --- | --- | --- | --- | --- | --- | ---: | --- |
| `W01` | `01_bolted_pipe_flange.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `4.19e-13` | - |
| `W02` | `02_mounting_plate_counterbored.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `4.62e-13` | - |
| `W03` | `03_slotted_bracket_plate.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.21e-10` | - |
| `W04` | `04_eccentric_ring_hub.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `3.05e-11` | - |
| `W05` | `05_hex_flange_nut.step` | `AP214IS/MM` | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `2.61e-08` | **FIXED** (`support-step-hyperbola-conic`: exact rational deg-2 NURBS) |
| `W06` | `06_filleted_enclosure_block.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `6.64e-12` | - |
| `W07` | `07_ribbed_motor_housing.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.41e-12` | - |
| `W08` | `08_filleted_l_bracket.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `3.61e-12` | - |
| `W09` | `09_chamfered_manifold_block.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.01e-10` | - |
| `W10` | `10_variable_fillet_lug.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.73e-10` | - |
| `W11` | `11_stepped_drive_shaft.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.07e-12` | - |
| `W12` | `12_tapered_pipe_reducer.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `9.41e-14` | - |
| `W13` | `13_bell_nozzle_revolve.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.51e-13` | - |
| `W14` | `14_v_belt_pulley.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.19e-12` | - |
| `W15` | `15_partial_revolve_clamp.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.26e-11` | - |
| `W16` | `16_elbow_pipe_90deg.step` | `AP214IS/MM` | `P/F/P/P` | `P/P/P/P` | `through_bore` | `6.11e-13` | **FIXED** (`shell` PASS via torus rim NURBS offset fallback + `through_bore` PASS) |
| `W17` | `17_hollow_elbow_tube.step` | `AP214IS/MM` | `P/F/P/P` | `P/P/P/P` | `through_bore` | `1.23e-12` | **FIXED** (`shell` PASS via torus rim NURBS offset fallback + `through_bore` PASS) |
| `W18` | `18_s_bend_conduit.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `through_bore` | `8.47e-12` | - |
| `W19` | `19_rect_sweep_elbow.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `through_bore` | `3.55e-13` | - |
| `W20` | `20_spline_swept_handle.step` | `AP214IS/MM` | `P/F/P/P` | `P/P/P/P` | `through_bore` | `1.21e-08` | **FIXED** (`through_bore` PASS; fillet/shell still refuse spline rim) |
| `W21` | `21_shelled_box_enclosure.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `4.03e-16` | - |
| `W22` | `22_shelled_filleted_cup.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `9.37e-12` | - |
| `W23` | `23_pocketed_cnc_plate.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `3.02e-12` | - |
| `W24` | `24_cylindrical_cup_shell.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `4.75e-13` | - |
| `W25` | `25_twin_bay_chassis.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `0.00e+00` | - |
| `W26` | `26_lofted_square_to_circle.step` | `AP214IS/MM` | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `3.19e-12` | **FIXED** (was `runner_timeout (>30s)`) |
| `W27` | `27_lofted_twisted_blade.step` | `AP214IS/MM` | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `8.43e-13` | **FIXED** (was `runner_timeout (>30s)`) |
| `W28` | `28_nurbs_dome_cap_solid.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `4.74e-09` | - |
| `W29` | `29_bored_nurbs_cap_block.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.98e-09` | - |
| `W30` | `30_swept_elliptical_duct.step` | `AP214IS/MM` | `F/F/F/F` | `P/F/P/P` | `-` | `1.20e-05` | **FIXED S1/S3/S4** (was `mesh_not_closed`; S2 still refused on seam/extrusion) |
| `W31` | `31_tee_pipe_junction.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.45e-10` | - |
| `W32` | `32_unequal_cross_cylinders.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `5.18e-10` | - |
| `W33` | `33_sphere_with_bore.step` | `AP214IS/MM` | `F/F/F/F` | `P/F/P/P` | `-` | `3.40e-12` | **FIXED S1/S3/S4** (was `-1603.797 mm^3`; S2 still refused on seam/non-circular rims) |
| `W34` | `34_torus_miter_cut.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `shell` | `4.81e-11` | - |
| `W35` | `35_cone_oblique_cut.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `shell` | `3.69e-07` | - |
| `W36` | `36_inch_bracket_ap214.step` | `AP214IS/IN` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.08e-12` | - |
| `W37` | `37_metre_beam_ap214.step` | `AP214IS/M` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.91e-16` | - |
| `W38` | `38_cm_flange_ap203.step` | `AP203/CM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `5.83e-13` | - |
| `W39` | `39_inch_filleted_block_ap242.step` | `AP242DIS/IN` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `5.92e-12` | - |
| `W40` | `40_mm_manifold_ap203.step` | `AP203/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `7.84e-11` | - |
| `W41` | `41_asm_two_plates_offset.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.13e-16` | - |
| `W42` | `42_asm_shaft_and_collar.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.67e-13` | - |
| `W43` | `43_asm_flange_bolt_pair.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.98e-12` | - |
| `W44` | `44_asm_nested_subassembly.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `through_bore` | `5.82e-13` | - |
| `W45` | `45_asm_inch_two_blocks.step` | `AP214IS/IN` | `P/P/P/P` | `P/P/P/P` | `through_bore` | `2.22e-16` | - |
| `W46` | `46_clevis_yoke.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.43e-12` | - |
| `W47` | `47_pillow_block_bearing.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `3.15e-12` | - |
| `W48` | `48_valve_body_three_port.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.72e-10` | - |
| `W49` | `49_heat_sink_finned.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.28e-12` | - |
| `W50` | `50_gearbox_cover_plate.step` | `AP214IS/MM` | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.88e-12` | - |

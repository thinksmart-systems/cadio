# Real-World Open-Hardware STEP 54-Case 4-Stage Benchmark — Baseline & Kernel Hardening Evidence

This report records the reproducible 4-stage industrial STEP interoperability evaluation
(**Import & Validation -> Local Edit -> HLR Orthographic Drawing -> STEP Re-export & Independent
Open CASCADE 7.9 Readback**) across **54 provenance-verified real-world open-hardware STEP
AP203/AP214/AP242 parts and assemblies** exported by **12 independent CAD systems** (Autodesk
Fusion / ATF, SolidWorks, PTC Creo, Onshape, FreeCAD, KiCad, build123d, Open CASCADE 7.8/7.9,
PartCAD, SolidCraft, Shapr3D, and Forma), tracking:

- **Wave 1 (`H01`–`H24`)**: baseline on `origin/main` (`00a15762`) -> `24 / 24` Stage 1/3/4 and `23 / 24` All-4; closed to **`24 / 24` (`100.0%`) All-4** with P1 Track B kernel-tail closure on `H02`.
- **Wave 2 (`H25`–`H54` expansion + hardening, updated by P1 Track B kernel-tail closure)**: expanding the corpus by `30` harder real-world fixtures (up to `102`-solid assemblies, `54`-solid VTOL aircraft with polar NURBS ellipsoids and thin airfoils, `286`-B-spline extruders, `BREP_WITH_VOIDS` enclosures, outer-lobe spindle-torus fillets, and colliding ECAD/MCAD leaf product tuples) from **`17 / 30` (`56.7%`)** to **`29 / 30` (`96.7%`)** Stage 1/2/3/4 and All-4 — bringing the combined **54-case real-world corpus** to **`53 / 54` (`98.1%`)** Stage 1/2/3/4 and **`53 / 54` (`98.1%`)** All-4 (`100.0%` of all `53` Stage-1-passing models pass Stage 2 local edits, with `0` timeouts and `0` healing), alongside **`50 / 50` (`100.0%`)** Stage 1/3/4 and **`48 / 50` (`96.0%`)** All-4 on [`wild-step`](wild-step-baseline.md) (**`103 / 104` (`99.0%`)** Stage 1/3/4 and **`101 / 104` (`97.1%`)** All-4 across all 104 STEP models).

## 1. Provenance, Runtime & Reproduction Commands

- **Host runtime**: `linux-x64`, `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1`, `Python 3.14.10`, `Open CASCADE 7.9.3`
- **Corpus**: [`fixtures/exchange/open-hardware-step/`](../../fixtures/exchange/open-hardware-step/README.md) (`54` real-world open-hardware STEP files from `49` permissive-license GitHub repositories — `100%` verified `MIT` (`40`), `Apache-2.0` (`7`), `BSD-3-Clause` (`6`), or `CC0-1.0` (`1`), with pinned 40-char commit SHAs, SHA-256 digests, and verbatim archived upstream license texts in [`LICENSES/`](../../fixtures/exchange/open-hardware-step/LICENSES/); `22.95 MiB` STEP payload)
- **Frozen manifest**: [`fixtures/exchange/open-hardware-step/manifest.json`](../../fixtures/exchange/open-hardware-step/manifest.json) (SHA-256: `de30a334b44012397102dca4b6d5e13ae8f5d1bf6dac1306d33882da6726f01e`)
- **Harness**: [`scripts/wild_step_bench.py`](../../scripts/wild_step_bench.py) (`--corpus open-hardware-step`, `--timeout 45`) + [`crates/cadio-exchange/examples/wild_step_bench.rs`](../../crates/cadio-exchange/examples/wild_step_bench.rs) (per-case subprocess isolation, non-panicking `catch_unwind`, independent OCCT 7.9.3 `check-step-transfer --measure-solids` readback)

Reproduce every number offline:

```sh
# 1. Verify pinned SHA-256 digests of all 54 real-world open-hardware STEP fixtures
(cd fixtures/exchange/open-hardware-step && sha256sum -c sha256sums.txt)

# 2. Run the 54-case real-world open-hardware 4-stage benchmark (with OCCT 7.9.3 readback)
python3 scripts/wild_step_bench.py --corpus open-hardware-step --timeout 45

# 3. Verify zero regression + W16/W17 shell gains on the 50-case Wild STEP benchmark
python3 scripts/wild_step_bench.py

# 4. Run targeted kernel & exchange regression suites (with live OCCT 7.9.3 readback)
cargo test --offline --locked --profile ci -p cadio-kernel --lib spindle_torus_outer_lobe
cargo test --offline --locked --profile ci -p cadio-kernel --lib monotone_and_ear_clip_preserve_collinear
bash scripts/check-step-transfer.sh
```

## 2. Honest Before vs. After Pass-Rate Tables

Stage definitions are identical to [`docs/evidence/wild-step-baseline.md`](wild-step-baseline.md),
evaluated strictly on the full corpus denominator (downstream stages are marked `FAIL` whenever
Stage 1 fails):

### A. Wave 2 Expansion Cohort (`H25`–`H54`, 30 New Real-World Cases)

| Metric / Stage | Unmodified `main` (`431568dd`) | After Wave 2 Hardening | Delta |
| --- | ---: | ---: | ---: |
| Raw STEP Parse / Import | `25 / 30` (83.3%) | **`30 / 30` (100.0%)** | **`+5`** |
| Raw Structural Validate (pre-heal) | `24 / 30` (80.0%) | **`30 / 30` (100.0%)** | **`+6`** |
| Solids Requiring Healing (`healed_count`) | `1` | **`0`** | **`-1`** |
| Runner Timeouts (`>45s`) | `3` | **`0`** | **`-3`** |
| **Stage 1 — STEP Import & Validation (watertight + volume)** | **`17 / 30` (56.7%)** | **`29 / 30` (96.7%)** | **`+12` (+40.0 pp)** |
| **Stage 2 — Local Edit (any of bore / fillet / shell)** | **`17 / 30` (56.7%)** | **`29 / 30` (96.7%)** | **`+12` (+40.0 pp)** |
| &nbsp;&nbsp;↳ Through-Bore (`cut_through_hole`) | `11 / 30` (36.7%) | **`18 / 30` (60.0%)** | **`+7`** |
| &nbsp;&nbsp;↳ Edge Fillet (`fillet_edges`) | `16 / 30` (53.3%) | **`28 / 30` (93.3%)** | **`+12`** |
| &nbsp;&nbsp;↳ Thin-Wall Shell (`shell`) | `3 / 30` (10.0%) | **`4 / 30` (13.3%)** | **`+1`** |
| **Stage 3 — HLR 4-View Orthographic Drawing + SVG** | **`17 / 30` (56.7%)** | **`29 / 30` (96.7%)** | **`+12` (+40.0 pp)** |
| &nbsp;&nbsp;↳ Stage 4a — Cadio STEP Re-export | `17 / 30` (56.7%) | **`29 / 30` (96.7%)** | **`+12`** |
| **Stage 4 — Independent OCCT 7.9.3 Readback** | **`17 / 30` (56.7%)** | **`29 / 30` (96.7%)** | **`+12` (+40.0 pp)** |
| **End-to-End (All 4 Stages Passed)** | **`17 / 30` (56.7%)** | **`29 / 30` (96.7%)** | **`+12` (+40.0 pp)** |

### B. Combined 54-Case Real-World Open-Hardware Corpus (`H01`–`H54`) & 104-Model Scorecard

| Metric / Stage | `H01`–`H24` (24 cases) | `H25`–`H54` (30 cases) | **All `open-hardware-step` (54 cases)** | `wild-step` (50 cases) | **Combined 104 Models** |
| --- | ---: | ---: | ---: | ---: | ---: |
| Raw STEP Parse / Import | `24 / 24` (100.0%) | `30 / 30` (100.0%) | **`54 / 54` (100.0%)** | `50 / 50` (100.0%) | **`104 / 104` (100.0%)** |
| Raw Structural Validate (`0` healed) | `24 / 24` (100.0%) | `30 / 30` (100.0%) | **`54 / 54` (100.0%)** | `50 / 50` (100.0%) | **`104 / 104` (100.0%)** |
| **Stage 1 — Import, Validate, Watertight, Volume** | `24 / 24` (100.0%) | `29 / 30` (96.7%) | **`53 / 54` (98.1%)** | `50 / 50` (100.0%) | **`103 / 104` (99.0%)** |
| **Stage 2 — Local Edit (bore / fillet / shell)** | `24 / 24` (100.0%) | `29 / 30` (96.7%) | **`53 / 54` (98.1%)** | `48 / 50` (96.0%) | **`101 / 104` (97.1%)** |
| &nbsp;&nbsp;↳ Through-Bore (`cut_through_hole`) | `13 / 24` (54.2%) | `18 / 30` (60.0%) | **`31 / 54` (57.4%)** | `46 / 50` (92.0%) | **`77 / 104` (74.0%)** |
| &nbsp;&nbsp;↳ Edge Fillet (`fillet_edges`) | `24 / 24` (100.0%) | `28 / 30` (93.3%) | **`52 / 54` (96.3%)** | `45 / 50` (90.0%) | **`97 / 104` (93.3%)** |
| &nbsp;&nbsp;↳ Thin-Wall Shell (`shell`) | `5 / 24` (20.8%) | `4 / 30` (13.3%) | **`9 / 54` (16.7%)** | `39 / 50` (78.0%) | **`48 / 104` (46.2%)** |
| **Stage 3 — HLR 4-View Orthographic Drawing + SVG** | `24 / 24` (100.0%) | `29 / 30` (96.7%) | **`53 / 54` (98.1%)** | `50 / 50` (100.0%) | **`103 / 104` (99.0%)** |
| **Stage 4 — STEP Re-export + OCCT 7.9.3 Readback** | `24 / 24` (100.0%) | `29 / 30` (96.7%) | **`53 / 54` (98.1%)** | `50 / 50` (100.0%) | **`103 / 104` (99.0%)** |
| **End-to-End (All 4 Stages Passed)** | `24 / 24` (100.0%) | `29 / 30` (96.7%) | **`53 / 54` (98.1%)** | `48 / 50` (96.0%) | **`101 / 104` (97.1%)** |

> **Honest single Stage-1 refusal (`H38`)**: In `38_rhino_xy_stepper_102b_asm.step`, `101 / 102`
> solids now tessellate strictly 2-manifold watertight (fixing the Cadio collinear-generator bug on
> `H38[0]`). The remaining solid (`body[1]`, one stepper bracket) contains two distinct upstream B-Rep
> edges authored coincident in 3D along `(-25.65, ±[8.05, 8.15], 3.0)` where two opposing 90° solid
> corners kiss along a `0.1 mm` geometric pinch edge (4 triangles share that 3D segment, `0` single-use
> open edges). Cadio intentionally keeps `tessellate::is_closed` strict 2-manifold rather than masking
> 4-use edges, so `H38` is reported honestly as `FAIL` on Stage 1.

## 3. Wave 2 Ranked Failure Clusters & Root Causes Fixed (`H25`–`H54`)

On unmodified `main` (`431568dd`), `13 / 30` newly scouted real-world fixtures failed across
6 distinct root-cause clusters:

| Rank | Baseline Failure Cluster (`H25`–`H54`) | Cases | Affected IDs | Disposition |
| ---: | --- | ---: | --- | --- |
| 1 | **Watertight tessellation cracks (`mesh_not_closed`)** on partial cylinder sectors with holes, subdivided generator edges, NURBS sliver flips, and `BREP_WITH_VOIDS` | `5` | `H35`, `H38`, `H41`, `H42`, `H46` | **FIXED (`4 / 5` pass S1/S3/S4; `101/102` solids on `H38`)** — `H42`, `H46` pass `4/4`; `H35`, `H41` pass S1/S3/S4 (honest S2 refusal); `H38` fixed `H38[0]`, `body[1]` honest source pinch edge |
| 2 | **`>45s` runner timeouts** on high-B-spline (`286` NURBS) and large multi-solid (`41` solids / `645` faces) bodies during boolean bore probes, UV classification, and HLR | `3` | `H27`, `H34`, `H39` | **FIXED (`3 / 3` pass `4/4`, `0` timeouts)** |
| 3 | **`ambiguous source product identity`** when multiple leaf `PRODUCT_DEFINITION`s share an empty or duplicated `PRODUCT` tuple across disjoint shape representations | `2` | `H30`, `H43` | **FIXED (`2 / 2` pass `4/4`)** — `H30` (`12` solids) & `H43` (`9` solids) both pass `4/4` |
| 4 | **Spindle-torus `mass::volume` blanket refusal (`R < r`)** on trimmed outer-lobe SolidWorks fillets | `1` | `H48` | **FIXED (`4 / 4`, OCCT `rel_vol_err = 3.31e-07`)** — trimmed outer-lobe patches integrated; untrimmed/inner-lobe/cusp still refused |
| 5 | **`BREP_WITH_VOIDS` void shell sign/orientation mismatch** (`rel_vol_err = 1.27e-2`) | `1` | `H47` | **FIXED (`4 / 4`, `rel_vol_err = 9.17e-09`, OCCT `6.93e-09`)** |
| 6 | **54-solid VTOL assembly (`52` vs `54` solids)**: closed polar `VERTEX_LOOP` NURBS ellipsoids, meridian seam-split caps, multi-hole periodic fuselage skin, and thin airfoil trailing edges | `1` | `H31` | **FIXED (`4 / 4`, `54/54` solids, OCCT `rel_vol_err = 3.54e-11`)** |

### Wave 2 Root-Cause Fixes Summary

- **Cluster 1 — Conforming Watertight Tessellation (`H35`, `H38[0]`, `H41`, `H42`, `H46`)**:
  - `crates/cadio-kernel/src/tessellate/rings.rs`: rejected faces with internal holes, `CylinderSeam`/`Nurbs` coedges, or subdivided `Line` side generators from `band_rings()` so they route cleanly to `trimmed_parameter_surface()`.
  - `crates/cadio-kernel/src/tessellate/periodic.rs`: unconditionally aligned closed inner hole loops' `u` coordinates into `parameter[0]`'s `[u_min, u_max]` window (removing the `>= period * 0.5` guard that left partial cylinder sector holes unwrapped on `H35`) and hardened `angular_grid()` with strict `PositionInTriangulation::OnFace(_)` + post-insert `num_constraints` preservation.
  - `crates/cadio-kernel/src/tessellate/polygon.rs`: deferred collinear boundary pops/ears (`eps = 1e-9 * e1 * e2`) in both `triangulate_monotone_face()` and `bridge_and_ear_clip()` so subdivided generator/iso-curve vertices fan cleanly to interior vertices instead of emitting zero-area boundary slivers.
  - `crates/cadio-kernel/src/tessellate/refine.rs`: tightened `warm_start_nurbs_uv()` convergence to `(1e-12 * (1 + |target|)).min(admitted)` (12 iters) and locked near-collinear sliver triangles in `refine_nurbs_parameter_mesh()` (`area2 <= 1e-10 * max_e^2 + 1e-16`), making `H41` 100% watertight.
- **Cluster 2 — Eliminating `>45s` Timeouts (`H27`, `H34`, `H39`)**:
  - `crates/cadio-kernel/src/fuse/prepare.rs` & `crates/cadio-kernel/src/fuse/post.rs`: replaced full-body `tessellate_faces()` inside `face_bounds()` (which previously emitted `>1M` triangles per bore probe on `H27`) with conservative analytic/convex-hull `Aabb3` bounds, and added `O(1)` `curve_aabb` culling before `validate::distance_to_curve` in `split_coedge`/`curves_overlap_from_end`.
  - `crates/cadio-kernel/src/classify/{mod.rs,chart.rs}` & `crates/cadio-kernel/src/nurbs.rs`: added `O(1)` `flat_band_v` fast path, early-abort `clearance_above()`, 32-segment chunked UV AABBs (`uv_chunks`), and warm-started `parameter_coverage()`.
  - `crates/cadio-kernel/src/hlr.rs` & `crates/cadio-kernel/src/hlr/classify.rs`: stored depth in `SplitterIndex`'s BVH and switched both `SplitterIndex` and `is_point_occluded` to allocation-free `visit_aabb` with 3D depth pruning.
  - `crates/cadio-kernel/src/blend/ruled.rs` & `crates/cadio-kernel/src/tessellate.rs` (`discretize_edges_for`): added 2D AABB + `min_x` sweep-and-prune culling to `validate_rebuilt_planar_loops` and per-loop/per-face edge discretization in `ring_of_loop`/`trimmed_patch`/`offset_mesh`, preventing quadratic hangs on `544`-hole planar PCBs (`H13`: `>90s` -> `13.51s`).
- **Cluster 3 — Disjoint-Shape Colliding Product Identity Disambiguation (`H30`, `H43`)**:
  - `crates/cadio-exchange/src/step/assembly_reader.rs`: when distinct `PRODUCT_DEFINITION`s share a role-qualified identity tuple, disambiguate them via record-number-independent canonical usage paths **only** when their owned shape representations are non-empty and pairwise disjoint; genuine identity conflicts sharing a representation remain strictly rejected.
- **Cluster 4 — Trimmed Outer-Lobe Spindle Torus Integration (`H48`)**:
  - `crates/cadio-kernel/src/mass/torus.rs` & `crates/cadio-kernel/src/mass.rs`: added `spindle_stays_on_outer_lobe()` with exact analytic conic `v`-extrema (`PCurve::{Line2, Circle2, Ellipse2}`) and dense 3D fallback, verifying that trimmed spindle-torus faces (`R < r`) stay strictly on the regular outer lobe (`R + r cos(v) > 0`) with a cusp-gap-free radial margin (`radius > outer_lobe_tol * r / (2 R)`) across all loops and domains, while continuing to refuse untrimmed, hole-complement, cusp-crossing, and inner-lemon spindle tori.
- **Cluster 5 — `BREP_WITH_VOIDS` Inward Void Orientation (`H47`, `H41`)**:
  - `crates/cadio-exchange/src/step/part21_build.rs` & `part21_shells.rs`: added `normalize_void_shell_orientations()` to flip double-flipped outward-oriented `SolidBoundary::Void` shells back to inward orientation and recompute `face.domain`, reducing `H47` volume error from `1.27e-2` to `9.17e-9`.
- **Cluster 6 — Polar `VERTEX_LOOP` NURBS, Seam-Split Caps, Periodic Skins & Thin Airfoils (`H31`)**:
  - `crates/cadio-exchange/src/step/{syntax.rs,part21_shells.rs,part21_build.rs}` & `crates/cadio-kernel/src/{nurbs.rs,tessellate/grid.rs,tessellate/refine.rs}`: synthesized meridian seam loops for closed polar `VERTEX_LOOP` NURBS surfaces (`is_closed_polar_surface` + `iso_curve`), generalized `collapsed_ends` and `patch_band` to two-pole closed/truncated ellipsoids (`52 -> 54` solids).
  - `crates/cadio-kernel/src/tessellate/{trimmed.rs,refine.rs}`, `crates/cadio-kernel/src/nurbs/projection.rs`, & `crates/cadio-kernel/src/mass/regular.rs`: stripped paired F/R meridian seam edges before `patch_band`/`trimmed_periodic_band`, promoted the largest-UV-area ring when STEP swaps `FACE_OUTER_BOUND`/`FACE_BOUND` on periodic tubes, seeded curved trimmed NURBS interiors via `periodic::angular_grid` followed by cached/bounded conforming chordal refinement (`eval_cache` + `converged` edge cache + `6,144`-triangle cap so localized bulges refine within tolerance without exploding smooth skins), distributed multi-span NURBS curve subdivisions across knot spans in `TrimProjection::sample_curve` with bit-exact nested reuse in `boundary_terms`, and upgraded `TrimProjection` to 8 coarse seeds + curve warm-start + fallback inversion (`H31`: `21.78s`, `54/54` solids, OCCT `rel_vol_err = 3.54e-11`).
- **Wave 1 History (`H01`–`H24`)**: Preserved at **`24 / 24` (`100.0%`)** Stage 1/3/4 and **`23 / 24` (`95.8%`)** All-4 with zero healing (collapsed-pole & helical NURBS trims, bounded `shell()`, `fillet_edges()`, & HLR on 544-hole PCBs, multi-solid sibling parity, empty placement leaves, stray vertex pruning, and exact `HYPERBOLA` conics).

## 4. Post-Fix Local-Edit Refusal Breakdown (53 Stage-1 Passing Solids)

| Operation & Normalized Refusal Signature | Count |
| --- | ---: |
| `edit_shell: degenerate input: offset surfaces do not meet at vertex within tolerance` | `14` |
| `edit_bore: unsupported capability \`boolean removal\`: the tool lies outside the stock material and removes nothing` | `7` |
| `edit_shell: degenerate input: cylinder offset collapses radius to zero or negative` | `6` |
| `edit_shell: degenerate input: NURBS surface offset collapses curvature` | `5` |
| `edit_shell: degenerate input: torus offset collapses minor radius` | `5` |
| `edit_shell: degenerate input: edit collapsed the solid` | `4` |
| `edit_shell: unsupported capability \`boolean removal\`: inner offset shell requires boolean trimming` | `4` |
| `edit_shell: unsupported capability \`boolean removal\`: a cavity cannot be shelled as independent material` | `3` |
| `edit_bore: predicate \`point in solid\` is inside its margin` | `2` |
| `edit_bore: unsupported capability \`boolean removal\`: cannot classify a cell without a point inside its trim` | `2` |
| `edit_fillet: unsupported capability \`round all four top edges of a box\`: parting relimit failed on open Face(N) along Edge(...)` | `2` |
| `edit_shell: degenerate input: degenerate edge` | `2` |
| Other individual bore / fillet / shell geometric refusals (`1` each) | `15` |

### Remaining Honest Open Gaps

1. **`H38` source-authored geometric pinch edge (`1 / 54` Stage 1)**: `101 / 102` solids pass strict 2-manifold watertightness; `body[1]` has two distinct B-Rep edges authored coincident along a `0.1 mm` contact line where two solid corners touch (4 triangles sharing one 3D segment).
2. **Stage-2 local edits on `53 / 53` (`100.0%`) Stage-1-passing solids — ALL CLOSED (`H02`, `H35`, `H41` fixed)**:
   - `H35`: stopped `blend::stated()` from poisoning `body.tolerance` with unrelated entity max tolerances while grading rebuilt blend entities via `grade_blend_tolerance_order`.
   - `H41`: added `clearance::require_retained_cavities_for_ribbon` to certify outer-shell rolling-ball fillets strictly separated from `SolidBoundary::Void` cavity shells.
   - `H02`: preserved pre-existing STEP face/edge/vertex tolerances through analytic `face_split` and `blend::sew` (`vertex_at_tol` / `push_edge_tol`), fixed periodic UV branch unwrapping and exact surface-lying cubic fitting in `end_caps::build_setback_leg_split`, and added multi-span Greville-interpolated Coons triangular setback caps in `end_caps::build_triangular_setback_cap_face`.

## 5. Per-Category Pass Rates (All 54 Open-Hardware Cases)

| Category | Total | Stage 1 (Import) | Stage 2 (Edit) | Stage 3 (HLR) | Stage 4 (OCCT 7.9.3) | All 4 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `robot_arms_joints` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `cnc_mounts_brackets` | 4 | `4/4` | `4/4` | `4/4` | `4/4` | `4/4` |
| `gearboxes_actuators` | 6 | `6/6` | `6/6` | `6/6` | `6/6` | `6/6` |
| `drones_gimbals` | 5 | `5/5` | `5/5` | `5/5` | `5/5` | `5/5` |
| `enclosures_cases` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | `3/3` |
| `kicad_electronics` | 2 | `2/2` | `2/2` | `2/2` | `2/2` | `2/2` |
| `assemblies_enclosure` | 4 | `4/4` | `4/4` | `4/4` | `4/4` | `4/4` |
| `assemblies_actuator` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | `3/3` |
| `assemblies_gripper` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | `3/3` |
| `assemblies_robot` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | `1/1` |
| `assemblies_aero` | 1 | `1/1` | `1/1` | `1/1` | `1/1` | `1/1` |
| `assemblies_drone` | 3 | `3/3` | `3/3` | `3/3` | `3/3` | `3/3` |
| `assemblies_printer` | 2 | `1/2` | `1/2` | `1/2` | `1/2` | `1/2` |
| `printer_motion` | 4 | `4/4` | `4/4` | `4/4` | `4/4` | `4/4` |
| `enclosures_industrial` | 4 | `4/4` | `4/4` | `4/4` | `4/4` | `4/4` |
| `cnc_stages_grippers` | 2 | `2/2` | `2/2` | `2/2` | `2/2` | `2/2` |
| `assemblies_cnc` | 2 | `2/2` | `2/2` | `2/2` | `2/2` | `2/2` |

## 6. Complete 54-Case Before vs. After Outcome Matrix

### Part A — Wave 1 Cohort (`H01`–`H24`, Preserved Zero-Regression Baseline)

| ID | File | Exporter | Unit/AP | Solids | Wave-1 Base (`00a15762`) | Current (S1/S2/S3/S4) | Winner Edit | Cadio Rel Vol Err | OCCT Rel Vol Err | Total Time |
| --- | --- | --- | --- | ---: | :---: | :---: | --- | ---: | ---: | ---: |
| `H01` | `01_so101_rotation_pitch.step` | Autodesk ATF v14.4 | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `2.23e-06` | `2.14e-06` | `4.68s` |
| `H02` | `02_so101_4040_base_mount.step` | Autodesk ATF v13.20 | `MM/AP242` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.56e-05` | `1.62e-05` | `15.40s` |
| `H03` | `03_odri_timing_pulley.step` | SolidWorks 2017 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.30e-09` | `1.30e-09` | `5.36s` |
| `H04` | `04_odri_lower_leg_fork.step` | SolidWorks 2017 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.61e-10` | `2.19e-07` | `7.35s` |
| `H05` | `05_icub_wrist_platform.step` | PTC Creo 2019 | `MM/AP203` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `9.07e-07` | `6.63e-07` | `9.62s` |
| `H06` | `06_icub_wrist_arm3.step` | PTC Creo 2019 | `MM/AP203` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.13e-07` | `1.04e-08` | `2.97s` |
| `H07` | `07_cycloidal_pin_housing.step` | SolidWorks 2023 | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `3.96e-08` | `2.09e-08` | `23.30s` |
| `H08` | `08_hexapod_top_cover.step` | FreeCAD / OCCT 7.3 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `9.17e-12` | `3.01e-07` | `1.71s` |
| `H09` | `09_nanoels_joystick_top.step` | FreeCAD / OCCT 7.8 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `3.74e-12` | `3.75e-12` | `1.37s` |
| `H10` | `10_dexi_top_frame_plate.step` | Onshape 1.219 | `M/AP242` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `8.05e-12` | `1.19e-11` | `5.58s` |
| `H11` | `11_diff3d_lens_clamp.step` | Onshape 1.190 | `M/AP242` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `4.20e-06` | `4.03e-06` | `9.17s` |
| `H12` | `12_silakka54_top_frame.step` | Autodesk ATF v13.20 | `MM/AP242` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `5.51e-13` | `5.50e-13` | `0.81s` |
| `H13` | `13_silakka54_pcb.step` | KiCad / OCCT 7.7 | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `2.94e-11` | `2.95e-11` | `13.51s` |
| `H14` | `14_build123d_nema17.step` | build123d / OCCT 7.8 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `3.04e-11` | `3.04e-11` | `0.66s` |
| `H15` | `15_gimbal_camera_yoke.step` | build123d / OCCT 8.0 | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `1.65e-10` | `1.44e-10` | `0.52s` |
| `H16` | `16_kamikawa_al_enclosure.step` | SolidWorks 2022 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `7.28e-13` | `7.30e-13` | `0.70s` |
| `H17` | `17_sayodevice_cnc_case.step` | OCCT 7.9 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.07e-11` | `1.07e-11` | `0.99s` |
| `H18` | `18_adafruit_ext_al_box_asm.step` | Autodesk ATF v7.6 | `MM/AP214` | 3 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `2.00e-12` | `2.00e-12` | `0.53s` |
| `H19` | `19_adafruit_micro_servo_asm.step` | Autodesk ATF v11.17 | `MM/AP214` | 6 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.60e-09` | `1.04e-09` | `0.76s` |
| `H20` | `20_minipro_gripper_finger_asm.step` | OCCT 7.9 | `MM/AP214` | 8 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.11e-10` | `1.11e-10` | `0.69s` |
| `H21` | `21_freecad_pump_iot_asm.step` | FreeCAD / OCCT 8.0 | `MM/AP214` | 2 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `1.20e-10` | `1.11e-12` | `7.87s` |
| `H22` | `22_ip65_robotics_enclosure_asm.step` | OCCT 7.9 | `MM/AP214` | 2 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `7.54e-13` | `7.98e-13` | `1.61s` |
| `H23` | `23_greenarm_cleanarm_asm.step` | Autodesk ATF v15.15 | `MM/AP214` | 37 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.86e-09` | `1.86e-09` | `10.75s` |
| `H24` | `24_partcad_aero_assembly.step` | FreeCAD / OCCT 7.8 | `MM/AP214` | 8 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.10e-03` | `4.92e-08` | `12.99s` |

### Part B — Wave 2 Expansion Cohort (`H25`–`H54`, Before `431568dd` vs. After Wave 2 Hardening)

| ID | File | Exporter | Unit/AP | Solids | Before (`431568dd`) | After (S1/S2/S3/S4) | Winner Edit | Cadio Rel Vol Err | OCCT Rel Vol Err | Total Time | Notes |
| --- | --- | --- | --- | ---: | :---: | :---: | --- | ---: | ---: | ---: | --- |
| `H25` | `25_manuel_wrist_gearbox.step` | Autodesk ATF | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `3.82e-06` | `7.71e-07` | `5.10s` | - |
| `H26` | `26_cycloidal_housing_sw.step` | SolidWorks 2021 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `5.57e-12` | `5.57e-12` | `7.10s` | - |
| `H27` | `27_cycloidal_drive_41b_asm.step` | Autodesk ATF | `MM/AP214` | 41 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `4.79e-07` | `4.81e-09` | `33.57s` | **FIXED** (Cluster 2: was `>45s` timeout) |
| `H28` | `28_atom_planetary_ring_gear.step` | Onshape 1.19 | `M/AP242` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `2.01e-07` | `5.82e-11` | `16.32s` | - |
| `H29` | `29_l103_2stage_sun_gear.step` | build123d | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `7.95e-04` | `4.32e-10` | `3.53s` | - |
| `H30` | `30_chebyshev_pulleys_12b_asm.step` | Onshape 1.20 | `M/AP242` | 12 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `5.67e-11` | `1.09e-10` | `3.70s` | **FIXED** (Cluster 3: colliding leaf product IDs) |
| `H31` | `31_hornbill_vtol_54b_asm.step` | FreeCAD | `MM/AP214` | 54 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `9.53e-04` | `3.54e-11` | `21.78s` | **FIXED** (Cluster 6: 54/54 solids, polar NURBS & thin airfoils) |
| `H32` | `32_cam_drone_turntable_18b_asm.step` | FreeCAD | `MM/AP214` | 18 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `2.08e-12` | `5.54e-13` | `11.02s` | - |
| `H33` | `33_marvin_gimbal_44b_sw_in.step` | SolidWorks 2016 | `INCH/AP214` | 44 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `7.34e-08` | `5.70e-13` | `12.00s` | - |
| `H34` | `34_xlerobot_rgbd_gimbal.step` | Autodesk ATF | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.09e-05` | `4.91e-06` | `19.92s` | **FIXED** (Cluster 2: was `>45s` timeout) |
| `H35` | `35_odyssey_tvc_gimbal_cm.step` | Onshape 1.22 | `CM/AP242` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `1.20e-05` | `1.24e-05` | `1.62s` | **FIXED `4/4`** (Cluster 1 + P1B blend tolerance order) |
| `H36` | `36_drone_propeller_sw_in.step` | SolidWorks 2025 | `INCH/AP203` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.84e-07` | `3.23e-07` | `5.87s` | - |
| `H37` | `37_jxy1_corexy_gantry_37b_asm.step` | SolidCraft | `MM/AP242` | 37 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.04e-12` | `9.63e-13` | `3.40s` | - |
| `H38` | `38_rhino_xy_stepper_102b_asm.step` | Autodesk ATF | `MM/AP214` | 102 | `F/F/F/F` | `F/F/F/F` | `-` | `3.29e-06` | `-` | `2.68s` | `101/102` watertight (`H38[0]` fixed); `body[1]` honest source 4-use pinch edge |
| `H39` | `39_chaos_extruder_top.step` | Autodesk ATF | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `2.61e-09` | `2.68e-10` | `15.32s` | **FIXED** (Cluster 2: was `>45s` timeout on 286 B-splines) |
| `H40` | `40_foldarap_x_carriage.step` | FreeCAD | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `3.52e-11` | `1.94e-11` | `0.59s` | - |
| `H41` | `41_3dloop_extruder_plate.step` | Autodesk ATF | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `7.25e-07` | `2.75e-06` | `5.70s` | **FIXED `4/4`** (Cluster 1 + P1B cavity-certified outer-shell blend) |
| `H42` | `42_not618_corexy_duct_mount.step` | Onshape 1.218 | `M/AP242` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `6.32e-06` | `7.18e-06` | `13.65s` | **FIXED** (Cluster 1: watertight metre-scale spline/cylinder) |
| `H43` | `43_stepatten_multipcbs_kicad.step` | KiCad | `MM/AP214` | 9 | `F/F/F/F` | `P/P/P/P` | `edge_fillet` | `2.02e-10` | `2.02e-10` | `0.79s` | **FIXED** (Cluster 3: 9-solid colliding IDs, now `4/4` with `edge_fillet`) |
| `H44` | `44_deskhog_bezel_7b_shapr3d.step` | Shapr3D | `MM/AP242` | 7 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `7.15e-09` | `4.19e-09` | `0.96s` | - |
| `H45` | `45_din_rail_pi_mount.step` | FreeCAD | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.98e-11` | `1.98e-11` | `1.04s` | - |
| `H46` | `46_nema_driver_heatsink.step` | Autodesk ATF | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `2.01e-10` | `2.09e-10` | `5.37s` | **FIXED** (Cluster 1: subdivided-generator cylinder routing) |
| `H47` | `47_qrng_base_bsd3.step` | Autodesk ATF | `MM/AP214` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `9.17e-09` | `6.93e-09` | `1.73s` | **FIXED** (Cluster 5: `BREP_WITH_VOIDS` void normalization; was `1.27e-2`) |
| `H48` | `48_esp_truck_dash_case_sw.step` | SolidWorks 2025 | `MM/AP203` | 1 | `F/F/F/F` | `P/P/P/P` | `through_bore` | `4.64e-08` | `3.31e-07` | `17.20s` | **FIXED** (Cluster 4: outer-lobe trimmed spindle torus mass) |
| `H49` | `49_cnc_spindle_mount_cc0.step` | Autodesk ATF | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `9.24e-07` | `9.48e-13` | `1.46s` | - |
| `H50` | `50_ballscrew_linear_stage_asm.step` | FreeCAD | `MM/AP214` | 3 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.82e-11` | `8.47e-14` | `8.56s` | - |
| `H51` | `51_mgn12_linear_carriage_forma.step` | Forma | `M/AP214` | 5 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.07e-08` | `1.10e-08` | `0.11s` | - |
| `H52` | `52_factr_franka_base_sw.step` | SolidWorks 2024 | `MM/AP214` | 1 | `P/P/P/P` | `P/P/P/P` | `edge_fillet` | `1.24e-08` | `8.34e-08` | `10.63s` | - |
| `H53` | `53_agile_3finger_gripper_asm.step` | OCCT 7.8 | `MM/AP214` | 7 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `1.14e-12` | `1.14e-12` | `0.50s` | - |
| `H54` | `54_ur3e_parallel_gripper_asm.step` | Autodesk ATF | `MM/AP214` | 4 | `P/P/P/P` | `P/P/P/P` | `through_bore` | `2.52e-13` | `2.53e-13` | `1.04s` | - |

# Design: Hardening Cellular Booleans (3-Wave Plan)

## Context

See `proposal.md` for motivation and scope. Cadio evaluates solid Booleans through the unified cellular pipeline in `crates/cadio-kernel/src/fuse/` (`prepare` -> BVH broad phase -> `ssi::intersect_surfaces` -> `split` / `face_split` -> `classify` -> `assemble` -> `post` -> `validate`), preserving the crate dependency direction in `docs/architecture.md` (`cadio-app -> cadio-design -> cadio-exchange -> cadio-kernel -> cadio-model`) with zero windowing/GPU crates in core libraries, zero new crate dependencies, deterministic `BTreeMap`/`BTreeSet` collections, and a `1,500`-line file size ceiling per Rust module.

Three cross-wave B-Rep invariants govern all fixes:
1. **Stored trim and orientation as ground truth**: `Face::sense` and synchronized `Coedge::pcurve` (over `t in [0, 1]`, ADR 0037) define each cell's material side; a rectangular `Face::domain` bounding box must never mask curved or internal trim loops during classification or splitting.
2. **One shared edge per geometric rim (ADR 0035)**: When face splitting introduces a vertex on a shared boundary curve, every adjacent face carrying that curve splits its coedge at that vertex (no silent curve-kind skips). Conversely, an edge already manifold-closed (`uses >= 2`) belonging exclusively to one operand — including a periodic seam used twice by a single face — must never absorb coedges from the other operand.
3. **Closed-manifold and Euler conservation**: Face merging (`merge_faces`) and curve simplification (`collapse_circular_loops`) must preserve opposite-sense 2-use edges and `V - E + F - L = 2S - 2g` (`g >= 0`) per shell.

Eight live defects across three waves trace directly to four structural seams in the current implementation:
1. **Periodic cylindrical partitioning and domain-vs-trim classification (`fuse/split/periodic.rs`, `fuse/prepare.rs`, `classify.rs`, `classify/trim.rs`, `face_split/window.rs`)**:
   - `periodic::partition` currently accepts only pristine cylinders whose `face.domain` is `Some` (`L28`) with span `2π` (`L29`), whose outer loops contain exclusively full-turn `CurveDef::Circle` rims or axial lines (`L38-52`), and which carry zero existing `internal` loops (`L30`) — yet it outputs `domain: None` (`L116`), uses scalar axial bounding-box separation (`L94-96`), and overwrites rims with fresh `level_circle`s (`L124-129`).
   - On Boolean #2, `prepare.rs:45` (`stamp_domains`) stamps a rectangular `[u0, u1] × [v_min, v_max]` box onto a curved-rim band face. That disables `classify/trim.rs:15` (`band_contains` returns early when `self.domain.is_some()`) and causes `classify.rs:1025` (`rim_wraps`) to skip all wrapping rims, so `covers_uv` (`L1012`) treats the whole bounding rectangle as solid and ignores the saddle trim.
   - Falling through to `face_split::split_face` hits `face_split.rs:206` and `window::open_band` (`face_split/window.rs:7-57`), which bail on existing `internal` loops and non-constant-`v` rims, leaving `region_polygons` summing only negative-area internal loops and producing open edges (`edge N is named by 1 faces`) or detached negative shells (`solid_boundary.rs:66` `cavity containment`).
2. **`CylinderSeam` parameter-space and assembly support (`pcurve.rs`, `fuse/split.rs`, `fuse/post.rs`)**:
   - `pcurve.rs:293-331` tries only `Line2` candidates on non-planar surfaces and `pcurve.rs:417` returns `None` in `plane_curve` for `CurveDef::CylinderSeam`.
   - The curve-inversion helper in `fuse/split.rs:948` returns `None` for `CylinderSeam`, and `fuse/post.rs:38-40` (`split_coedge`) skips `CylinderSeam` even though `curve_sub` (`fuse/post.rs:235-253`) already splits it. Booleans crossing `fillet_four` blends therefore drop pcurves or leave un-split mating edges (`edge 107 is named by 1 faces`).
3. **Eccentric conical / revolved frustum assembly and point-tangency pinches (`fuse/prepare.rs`, `fuse/cells.rs`, `fuse/assemble.rs`, `validate.rs`)**:
   - In `cyl_revolve_bool` (`inner = 5`, `outer = 20`, `top = 15`, `height = 40` cut by `R = 8` at `x = 12, y = 0`), at `z = 0` we have `12 - 8 = 4 < 5` (breaking the inner bore) and `12 + 8 = 20 == outer` — an exact boundary point tangency at `T = (20, 0, 0)` coinciding with the bottom annulus rim, bottom cone rim, cone meridian (`+X`), and cutter seam (`+X`). For all `z > 0`, `r_cone(z) = 20 - 0.125 z < 20`, so the cutter breaks through the outer wall above `z = 0` while kissing `r = 20` at the single bottom point `T`. Pinching two corners of a genus-0 C-shell into one point drops `V` by 1 (`V - E + F - L = 1`, odd), failing `validate.rs:182` (`ValidationError::Euler`), while non-pinched eccentric cuts (`x = 13`, `x = 11`, solid frustum, revolved bore) also exercise periodic conical seam splitting and annular `internal` loop classification.
4. **Seam-edge cross-operand welding, legacy blind-pocket `check_drill` gating, and coping fallbacks (`fuse/assemble.rs`, `fuse/tangent.rs`, `boolean.rs`, `session/booleans.rs`, `weldment/cope.rs`)**:
   - In `fuse/assemble.rs:185-190`, `other_body_imprint` guards only edges with `edge_multi_face[index] == true`. When an externally tangent union places the tangency line on an unsplit periodic face's own seam edge (`edge_uses == 2` from one face twice, so `edge_multi_face == false`), operand B's split halves weld onto operand A's seam edge, yielding `edge 14 is named by 4 faces (22, 22, 25, 26)` — breaking parity with off-seam externally tangent unions (`fuse_tangency.rs:799-898`).
   - `doc.cut` (`crates/cadio-app/src/session/booleans.rs:111-114` and `crates/cadio-design/src/part/eval.rs:349`) routes through `boolean::cut_journalled`, whose legacy `check_drill` guard (`boolean.rs:247-254`) rejects blind cylindrical pockets (`not fully penetrating`) only when `plate_of(target)` succeeds (an unmodified 6-face rectangular plate), while bypassing them on 7+-face plates (`crossing.rs:640`, `cut_dsl.rs:192`) and `doc.boolean` (`difference`).
   - `weldment/cope.rs:62-129` wraps subtraction in a multi-tier fuzzy-retry and radial-inflation ladder (`option_ladder` + `inflate_cylindrical_envelope`) even where native cellular fusion and `ssi/tangency.rs` hyperbolic X-junction disambiguation already solve the saddle.

## Goals / Non-Goals

**Goals:**
- Make chained Booleans on periodic cylindrical faces closed, trim-preserving, and closed-form accurate across solid and hollow double-ended coping and multi-hole cross-drilling.
- Provide verified 2D `PCurve` representation, orientation flipping, and assembly edge splitting for `CurveDef::CylinderSeam` across planar and curved blend faces.
- Guarantee closed manifold topology and per-shell Euler-Poincaré invariants for eccentric cylinder cuts against hollow/solid revolved frustums and revolved bores, with explicit handling or typed refusal for single-vertex boundary tangency pinches.
- Prevent cross-operand welding onto closed periodic seams so externally tangent unions succeed consistently regardless of seam placement while preserving zero-thickness tangent-web refusal in cuts, reconcile `doc.cut` / `doc.boolean` (`difference`) subtraction against ADR 0025 and ADR 0030, and prune obsolete coping workarounds.

**Non-Goals:**
- Do not introduce new workspace crates, external geometry libraries, or breaking `cadio-model` schema changes.
- Do not replace exact analytic surfaces (`Cylinder`, `Cone`, `Plane`) with NURBS or display meshes, and do not silently approximate unsupported free-form or singular intersections.
- Do not relax `validate_solid`'s closed-manifold or Euler checks to mask topological bugs.

## Decisions

### 1. Wave 1: Generalize Periodic Cylindrical Partitioning and Trim-Aware Classification

**Decision:** Harden periodic cylindrical face partitioning (`fuse/split/periodic.rs`, `fuse/split.rs`), curved-rim trim classification (`classify.rs`, `classify/trim.rs`, `fuse/prepare.rs`), and periodic open-band fallback (`face_split.rs`, `face_split/window.rs`):
- **Generalized winding-`±2π` outer rims and existing `internal` loops (`periodic.rs`)**: Admit any full-`2π` `SurfaceDef::Cylinder` band bounded by two non-internal winding-`±2π` loops (`Circle`, `Ellipse`, or closed `Nurbs` saddle rim) with or without existing `internal` loops, deriving `2π` coverage from the winding rims rather than failing on `face.domain.is_none()` or unwrapped multi-rim extents. Preserve original rim curves and face orientations instead of overwriting rims with fresh `level_circle`s.
- **Per-generator ordering and interior probes (`periodic.rs`)**: Replace scalar axial bounding-box separation (`L94-96`) with per-generator longitudinal separation (`v_a(u) < v_b(u)` across `u in [0, 2π)` without intersection) so thin-walled hollow tubes and short double-coped tubes whose saddle dip overlaps in scalar `v` separate cleanly. Compute interior classification probes at `(u*, 0.5 * (v_lo(u*) + v_hi(u*)))` maximizing `v_hi(u) - v_lo(u)` while staying outside all zero-winding `internal` loops. Carry existing `internal` loops into their containing sub-band or union them with new disjoint zero-winding hole loops.
- **Curved-rim trim classification invariant (`classify.rs:1025`, `classify/trim.rs:15`)**: Treat a wrapping rim as redundant with `Face::domain` ONLY when it lies at constant `v` on `domain.v0` or `domain.v1`. Curved winding rims must ALWAYS participate in `band_contains` and `covers_uv` even when `Face::domain` is populated.
- **Periodic `face_split` fallback (`face_split.rs:206`, `face_split/window.rs`)**: Generalize `open_band` to cut along a cut-free, hole-free meridian between non-flat winding rims while keeping existing `internal` loops in `loops`, preventing negative-area inversion and detached cavities.
- **Showcase consolidation**: Merge `crossbar_left` and `crossbar_right` in `examples/showcase/robot_chassis_weldment.rs` into one continuous double-coped `crossbar` verified with `cadio eval --strict-interference --strict-connectivity`.

**Alternatives considered:**
- *Deleting `periodic::partition` and routing all periodic faces exclusively through `face_split`*: Rejected because interior band and disk cuts on full periodic cylinders remain exact and seam-free when partitioned directly without introducing artificial meridian edges.

### 2. Wave 2A: First-Class `PCurve` and Splitting Support for `CurveDef::CylinderSeam`

**Decision:** Complete all four coupled pieces of `CurveDef::CylinderSeam` support:
- **`pcurve.rs`**: Generate an unwrapped `PCurve::Nurbs2` for `CylinderSeam` on supporting `SurfaceDef::Cylinder` (exact `u(t) = start + span * t` and closed-form `v(t)` on the primary cylinder; unwrapped `parameters(surface, curve.point_at(t))` on the secondary cylinder) and `SurfaceDef::Plane`, verified via `pcurve::agrees` (ADR 0037).
- **`fuse/split.rs:948`**: Implement curve orientation flipping for `CylinderSeam` (`start' = start + span`, `span' = -span`, preserving `branch`).
- **`fuse/post.rs:38-40`**: Remove the `CylinderSeam` skip in `split_coedge` so `curve_sub` (`post.rs:235-253`) and `pcurve_sub` split both adjacent blend faces at every assembled crossing vertex.
- **Test contract update**: Update `crates/cadio-kernel/tests/pcurve_sync.rs:175-207` (which currently asserts the 8 `CylinderSeam` edges on `fillet_four_body` have `pcurve == None`) to assert all 8 carry `Some(pcurve)` passing `pcurve::agrees`.

**Alternatives considered:**
- *Converting `CylinderSeam` edges to 3D `CurveDef::Nurbs` during `prepare_pair`*: Rejected because mutating analytic blend seams degrades source fidelity and breaks downstream exact `fillet_four` mass measurement.

### 3. Wave 2B: Eccentric Conical / Revolved Frustum Cuts and Point-Tangency Diagnostics

**Decision:** Separate general eccentric conical/revolved Boolean robustness from exact boundary point-tangency pinches:
- **Eccentric cone/revolve splitting and assembly (`fuse/prepare.rs`, `fuse/cells.rs`, `fuse/assemble.rs`, `fuse/post.rs`)**: Verify and fix periodic seam handling (`open_band`, cone `v < 0` nappe/parameter handling), annular `internal` loop preservation, `orient_loops`, and `collapse_circular_loops` across clear breakthrough (`x = 13`), mid-cone breakout (`x = 11`), solid frustum, and revolved bore eccentric cuts.
- **Exact `x = 12` point-tangency case (`T = (20, 0, 0)`)**: Inspect exact `(V, E, F, L, S)` and loop topology at the triple coincidence (bottom outer rim, cone meridian, cutter seam). If a split/seam artifact is responsible, fix it so `validate()` passes; if the geometry produces a genuine non-manifold single-vertex pinch (`V - E + F - L` odd), detect and refuse it cleanly with a typed `KernelError::Unsupported` naming the non-manifold vertex contact rather than leaking a raw `Euler characteristic` failure.

**Alternatives considered:**
- *Silently shifting the cutter off `x = 12` or weakening `validate_solid`'s Euler check*: Rejected because silent geometric displacement violates exactness and relaxing validation violates ADR 0004.

### 4. Wave 3: Seam-Safe Tangent Unions, Blind-Pocket `check_drill` Alignment, and Coping Cleanup

**Decision:**
- **Closed-edge ownership guard in assembly (`fuse/assemble.rs:185-190`)**: Fix `other_body_imprint` so any already-closed edge (`edge_uses >= 2`) owned exclusively by the opposite operand (`owner != cell_orig`) is never welded onto — whether closed by two faces or by a single face's periodic seam. Externally tangent unions (`grazing_cyl_union`, matching existing `crates/cadio-kernel/tests/fuse_tangency.rs:799-898`) therefore succeed consistently as closed shells with summed volume regardless of periodic seam placement, while `CutContact::pinches` (`fuse/tangent.rs`, `fuse/mod.rs:377`) continues to refuse zero-thickness tangent webs in cuts.
- **Scoped blind-pocket lift in `check_drill` (`boolean.rs:247-254`)**: Lift ONLY the obsolete blind-pocket (`not fully penetrating`) refusal in `check_drill` so pristine 6-face plates support perpendicular and valid oblique blind cylindrical pockets consistently with 7+-face plates (`crossing.rs:640`, `cut_dsl.rs:192`) and `doc.boolean` (`difference`). Keep all other documented plate-drill admission checks intact — specifically non-cylinder tool (`docs/architecture.md:173`, `assemblies_diff_and_io.rs:516,835`), outside/no-removal tool, cap-coincident end, side-wall exit, side-wall tangency, and unsupported surface pairs — and update only the three obsolete blind-pocket refusal assertions (`profiles_and_holes.rs:167`, `oblique_cut.rs:98,139`) to assert valid closed blind-pocket geometry and exact volume.
- **Coping fallback cleanup (`weldment/cope.rs:62-129`)**: Benchmark all weldment coping suites (`weldment.rs`, `structural_profiles.rs`, `weldment_dsl`, `weldment_cut_list`) with `option_ladder` and `inflate_cylindrical_envelope` disabled first (leveraging native `ssi/tangency.rs` hyperbolic X-junction disambiguation for solid equal-OD cylinders). Remove unnecessary fuzzy retries and radial inflation; retain bounded relief strictly for proven singular cases (e.g., hollow equal-OD or swept/oblique primaries) strictly below default contact tolerance with explicit unit tests.

**Alternatives considered:**
- *Refusing all externally tangent unions via generalized `CutContact`*: Rejected because existing kernel contracts (`fuse_tangency.rs:799-898`) already establish that externally tangent unions succeed as touching closed shells with summed volume; the `grazing_cyl_union` failure was strictly a periodic-seam welding bug in `assemble.rs:185-190`.
- *Bypassing `check_drill` entirely in `doc.cut`*: Rejected because `docs/architecture.md:173` and `assemblies_diff_and_io.rs:516,835` explicitly contract `doc.cut` on two boxes to refuse with `"the tool must be a cylinder: one cylindrical wall and two planar ends"`; lifting only the obsolete blind-pocket refusal eliminates the pristine-vs-modified plate inconsistency with zero app/doc contract churn.

## Risks / Trade-offs

- **[Risk] Oblique blind cylindrical cuts on a pristine plate (`oblique_cut.rs:98,139`) could expose an independent slanted-end intersection issue once the `not fully penetrating` guard is lifted** -> **Mitigation:** Wave 3 tests perpendicular blind pockets, overlapping blind pockets, and oblique blind pockets explicitly under `fuse::fuse_region(..., Selection::Cut, ...)`, verifying `validate()` and closed-form volumes before retiring the oblique refusal assertions.
- **[Risk] `pcurve_sync.rs:175-207` asserts `CylinderSeam` coedges have `pcurve == None`** -> **Mitigation:** Wave 2 updates that assertion in the same PR that implements `CylinderSeam` pcurves so the suite enforces strict 3D/2D pcurve sync across all 8 blend seams.
- **[Risk] Generalizing `periodic::partition` and `classify/trim.rs` could affect existing periodic cylinder or hollow-bore classification** -> **Mitigation:** Gate Wave 1 on closed-form volumes, watertight mesh orientation checks, and the full `cadio-kernel` + `cadio-app` `dsl` weldment suites covering both outward walls and inward bores.
- **[Risk] Modifying large `fuse/` modules (`split.rs`, `cells.rs`, `assemble.rs`, `mod.rs` are 1,203–1,347 lines) could hit the `1,500`-line source-size ratchet** -> **Mitigation:** Extract focused private submodules whenever a modified file nears `1,400` lines and run `just source-size` before every handoff.

## Migration Plan

1. **Wave 1 (P0)** lands on branch `feat/boolean-periodic-chained-cuts`, hardening periodic cylindrical Booleans, curved-rim trim classification, and consolidating `examples/showcase/robot_chassis_weldment.rs`.
2. **Wave 2 (P1)** lands on branch `feat/boolean-fillet-and-revolve`, adding `CylinderSeam` pcurve/splitting support and fixing eccentric revolved frustum Booleans.
3. **Wave 3 (P2)** lands on branch `feat/boolean-tangency-and-cut-unification`, fixing seam-edge cross-operand welding, lifting the obsolete blind-pocket refusal in `check_drill`, and pruning obsolete workarounds in `weldment/cope.rs`.
4. After Waves 1–3 land on `main`, archive `openspec/changes/harden-cellular-booleans/` and sync delta specs to `openspec/specs/`.

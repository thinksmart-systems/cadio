# Design: Wave 2B — Unified Cellular Booleans, N-Body Partitioning, NURBS–NURBS Trimming, and General Blends

## Context

See `proposal.md` for motivation and scope. Wave 2B completes M3 Boolean consolidation (`#143`), upgrades multi-body and free-form NURBS cellular Booleans (`R1`), and extends rolling-ball face-to-face blends, mixed-valence vertex setbacks, and 3D RMF sweep laws (`R2`). All work preserves `docs/architecture.md` crate boundaries, pure safe Rust (`unsafe_code = "deny"`), K0 determinism (`BTreeMap`/`BTreeSet` only, sequential `Builder` IDs), `wasm32-unknown-unknown --no-default-features` compatibility, and the `1,500`-line source-size ratchet.

Observed baseline seams on `main` (`e7b8c98`) and Wave 2B Step 1 (`R5`):
- **R5 hotspot split (prerequisite/parallel)**: `classify.rs` (1,498), `interference/mod.rs` (1,491), `fuse/assemble.rs` (1,457), and `contact.rs` (1,419) are being decomposed into cohesive `< 950`-line submodule directories to provide clean headroom for Wave 2B.
- **Legacy Boolean inventory (`#143`)**:
  - `crates/cadio-kernel/src/assemble.rs` is ALREADY deleted from `main`.
  - `crates/cadio-kernel/src/zone.rs` (602 lines: `crossing_patches`, `add_patches`, `weld`) has **zero** production or test callers across the entire workspace and is ready for immediate removal.
  - `crates/cadio-kernel/src/solid_boolean.rs` (590 lines): `combine_bodies` already delegates directly to `fuse::general_fuse`; the remaining code is `merge_faces`, `merge_faces_journalled`, `boundary_error`, and `is_closed_manifold`.
  - `crates/cadio-kernel/src/boolean.rs` (1,257 lines): `union_through_rod`, `cut_through_hole_journalled`, `cut_journalled`, and `combine_cylinder` already delegate assembly to `fuse::general_fuse` / `fuse::fuse_region`, while retaining ~800 lines of plate/round-feature admission checks (`plate_of`, `read_plate`, `check_drill`, `check_cylinder`) and legacy helpers that should be streamlined into a clean, documented admission-only layer with zero duplicate geometry assembly.
- **Multi-body & NURBS SSI baseline**:
  - `crates/cadio-kernel/src/fuse/multi.rs` (822 lines) implements `general_fuse_many` via pairwise chained `general_fuse_with_options` loops.
  - `crates/cadio-kernel/src/ssi.rs` (1,043 lines) and `ssi/{fit,line,march,tangency}.rs` already trace and fit `SsiBranch { curve_3d: NurbsCurve, pcurve_a: PCurve, pcurve_b: PCurve, closed, max_error }`; `fuse/split.rs` (1,357 lines) and `face_split.rs` handle analytic and partial spline splits but lack general multi-branch UV graph trimming for NURBS–NURBS pairs.
- **Blend & Sweep baseline**:
  - `crates/cadio-kernel/src/blend/face_pair.rs` (1,189 lines) handles narrow single/triple-bridge face-to-face cases; `blend/setback.rs` (839 lines) handles uniform-radius straight-edge vertices; `blend/stitch.rs` sits at 1,404 lines (must NOT grow past 1,500).
  - `crates/cadio-kernel/src/loft.rs` (1,424 lines) defines `SweepOptions { twist_radians: f64, end_scale: f64 }` (scalar linear ramp only) and sits near the 1,500-line ceiling, so new `SweepLaw` logic MUST live in `loft/laws.rs`.

## Parallel Non-Overlapping Module Ownership

Every Wave 2B track owns disjoint modules and directories so authors can execute concurrently (once R5 hotspot modularity lands or cleanly rebases) without file collisions:

| Track | Owned New / Primary Modules | Minimal Shared Wiring Hooks (additive only) | Verification Suites |
| --- | --- | --- | --- |
| **2B-1: Legacy Boolean Retirement (`#143`)** | Delete `crates/cadio-kernel/src/zone.rs`; streamline `crates/cadio-kernel/src/boolean.rs` (into `boolean/{mod.rs,admission.rs}` if helpful) and `crates/cadio-kernel/src/solid_boolean.rs` | `cadio-kernel/src/{lib.rs,capability.rs}` | `crates/cadio-kernel/tests/{cylinder_boolean,boolean_solid,oblique_cut,profiles_and_holes,fuse_*,determinism}.rs` |
| **2B-2: Simultaneous N-Body Cellular Partition & NURBS–NURBS Trimming** | `crates/cadio-kernel/src/fuse/nbody/{mod.rs,imprint.rs,classify.rs,select.rs}`, `crates/cadio-kernel/src/ssi/nurbs_pair.rs`, `crates/cadio-kernel/src/face_split/nurbs_trim.rs` | `cadio-kernel/src/fuse/{mod.rs,multi.rs}`, `cadio-kernel/src/ssi.rs`, `cadio-kernel/src/face_split.rs`, `cadio-app/src/session/booleans.rs` | `crates/cadio-kernel/tests/{fuse_nbody.rs,nurbs_boolean.rs}` + `cadio-app` `modeling` suite |
| **2B-3: General Face-to-Face Blends, N-Edge Setbacks & 3D Sweep Laws** | `crates/cadio-kernel/src/blend/face_pair/{mod.rs,spine.rs,rails.rs,overflow.rs}`, `crates/cadio-kernel/src/blend/setback/{mod.rs,mixed_valence.rs,corner_patch.rs}`, `crates/cadio-kernel/src/loft/laws.rs`, `crates/cadio-model/src/commands/sweep_law.rs` | `cadio-kernel/src/{blend.rs,loft.rs}`, `cadio-model/src/commands/features.rs`, `cadio-design/src/part/`, `cadio-app/src/session/m4/{blend.rs,sweep_loft.rs}` | `crates/cadio-kernel/tests/{face_to_face_blend.rs,vertex_setback.rs,sweep_laws.rs}`, `just kernel-eval`, `cadio-app` `modeling`/`dsl` suites |

## Goals / Non-Goals

**Goals:**
- Complete `#143` M3 retirement with zero secondary Boolean assemblers and 100% preserved closed-form and admission-refusal contracts.
- Eliminate intermediate pairwise chaining degeneracy in `general_fuse_many` via true simultaneous N-body SSI imprinting and classification.
- Close watertight NURBS–NURBS Boolean trimming (both boundary-to-boundary cuts and internal hole loops) with synchronized `NurbsCurve` + `PCurve::Nurbs2` edges.
- Generalize `fillet_face_to_face` (analytic + NURBS, bridged/overflowing faces, strict intent diagnostics), `fillet_vertex_setback` (`N >= 3` mixed convex/concave + per-edge setbacks), and continuous `SweepLaw` twist/scale modulation on 3D RMF sweeps.

**Non-Goals:**
- Do not relax `validate()` manifold, Euler-Poincaré, or `PCurve`-3D synchronization checks to hide geometric defects.
- Do not silently shrink a strict requested blend radius to manufacture a closed solid (strictly uphold `evaluate-blend-intent`).
- Do not add external C++/FFI geometry libraries or break `wasm32-unknown-unknown` core compilation.
- Do not tackle self-intersecting 3D shell offset recovery or dirty-STEP corpus scaling in this change (tracked separately in `R2`/`R3`).

## Key Design Decisions

### 1. Track 2B-1 — Legacy 4-Path Boolean Retirement (`#143`)

- **Delete `zone.rs` cleanly**: Remove `pub mod zone;` from `cadio-kernel/src/lib.rs` and delete `crates/cadio-kernel/src/zone.rs` (confirmed zero workspace callers).
- **Consolidate `boolean.rs` & `solid_boolean.rs`**:
  - Keep public API signatures (`boolean::{Hole, Rod, union_through_rod, union_rod_with_reach, cut_through_hole, cut_through_hole_journalled, cut, cut_journalled, combine_cylinder}` and `solid_boolean::{combine_bodies, merge_faces, merge_faces_journalled}`) stable for downstream crates and tests, while ensuring every single solid Boolean routes strictly into `fuse` with zero legacy reconstruction or fallback paths.
  - Audit and deduplicate plate-recognition and admission-check helpers in `boolean.rs`, extracting into focused `< 600`-line submodules if needed, and keep documented `docs/architecture.md` admission refusals verbatim.
  - Update `capability.rs` descriptions so the capability matrix accurately reflects single-pipeline `fuse` consolidation.

### 2. Track 2B-2 — Simultaneous N-Body Cellular Partition & NURBS–NURBS Trimming

- **Simultaneous N-Body Cellular Decomposition (`fuse/nbody/`)**:
  - **Stage 1 (Broad-phase & Unified Preparation)**: Assign each input solid an operand index `k in 0..N` in canonical order, validate all `N` bodies (`BodyKind::Solid`, closed manifold, positive finite tolerance), apply optional simultaneous fuzzy alignment across connected overlap components, and build one global BVH over all `(operand_k, face_f)` AABBs.
  - **Stage 2 (All-Pairs SSI & Shared Vertex/Edge Imprinting)**: For every overlapping cross-operand face pair `(k1, f1) × (k2, f2)` (`k1 < k2`), invoke `ssi::intersect_surfaces` once. When three or more operands meet at a triple intersection point (e.g., three planes or three cylinders meeting at a vertex), intersect the imprinted curves on each shared face in UV space *before* extracting cells so all three operands share a single unified `Vertex` and split edges consistently across every incident face (eliminating chained sliver cracks and operand-order drift).
  - **Stage 3 (Per-Face Multi-Operand UV Splitting)**: Split each face `(k, f)` once against the union of all intersection curves imprinted onto it by all other operands `j != k`, producing elementary sub-faces (`cells`).
  - **Stage 4 (N-Way Classification & Selection)**: Classify every elementary cell once against all `N` operands into a deterministic `N`-bit `(in_mask, on_same_mask, on_opp_mask)` signature using `classify/` predicates:
    - `Union`: keep exterior cells (`in_mask == 0` for all other operands) plus canonical lowest-index winner on same-sense coincident overlaps.
    - `Intersection`: keep cells inside all `N - 1` other operands (plus canonical coincident same-sense boundaries).
    - `Removal` (`bodies[0] \ union(bodies[1..])`): keep stock (`k = 0`) cells outside all tools `1..N`, plus flipped tool boundary cells strictly inside `k = 0` and outside all other tools.
    - `AssembleNonManifold` (for `cellular_partition`): retain all unique split cells tagged with full `N`-operand provenance in `CellTracker`.
  - **Stage 5 (Assembly, Simplification & Composed Journal)**: Stitch selected cells via `fuse/assemble/`, apply `merge_faces_journalled` when enabled, validate (`validate()`), and emit a single deterministic `TopologyJournal` mapping every original operand entity to its split/merged/deleted descendants.
  - **Disjoint Component Shortcut**: Disjoint connected components of the AABB overlap graph still short-circuit cleanly (union merges disjoint results directly; intersection refuses immediately with empty intersection; removal ignores tools disjoint from `bodies[0]`).
- **General NURBS–NURBS SSI & UV Trimming (`ssi/nurbs_pair.rs`, `face_split/nurbs_trim.rs`)**:
  - **Recursive Patch-Subdivision Seeding (`ssi/nurbs_pair.rs`)**: Subdivide both `NurbsSurface` patches via Bezier/knot-span bounding boxes inside a dual-tree BVH traversal to find all disconnected intersection branches reliably (including closed interior loops and multi-branch intersections that coarse fixed grids miss), refining each seed via 4-variable damped Newton-Raphson on $S_1(u_1, v_1) - S_2(u_2, v_2) = 0$.
  - **Curvature-Adaptive Bidirectional Marching & Boundary Landing**: March both forward and backward from interior seeds along $T = \frac{N_1 \times N_2}{\|N_1 \times N_2\|}$ with step length governed by local curvature and model scale; when a step crosses a patch boundary ($u_i \in \{u_{\min}, u_{\max}\}$ or $v_i \in \{v_{\min}, v_{\max}\}$), solve the exact 3×3 boundary-constrained Newton system so endpoints land precisely on existing boundary edges/vertices within `tol(V)`. Detect tangency singularities ($\|N_1 \times N_2\| < \text{ang\_tol}$) and either resolve regular hyperbolic saddle crossings via second-order Hessian (`ssi/tangency.rs`) or refuse degenerate surface overlaps explicitly.
  - **Simultaneous Synchronized Fitting**: Fit `curve_3d: CurveDef::Nurbs` and paired `pcurve_a: PCurve::Nurbs2`, `pcurve_b: PCurve::Nurbs2` over a single shared chord-length knot vector, adaptively inserting knots until `max_error <= tol(E)` (or refusing with `SsiError::Fitting` if the knot budget is exceeded).
  - **General UV Planar Graph Splitting (`face_split/nurbs_trim.rs`)**: Construct the 2D arrangement of original outer/internal `PCurve` loops plus all imprinted `PCurve::Nurbs2` branches in `(u, v)` space, intersect spline edges pairwise to split at UV crossings, extract minimal CCW outer cycles and CW `Loop::internal = true` hole cycles, preserve periodic `u`/`v` wrapping where `SurfaceEval::period()` is `Some`, and verify 3D/2D `pcurve::agrees` on every emitted sub-face.

### 3. Track 2B-3 — General Face-to-Face Blends, N-Edge Setbacks & 3D Sweep Laws

- **General Rolling-Ball Face-to-Face Blend Engine (`blend/face_pair/`)**:
  - Decompose `blend/face_pair.rs` (currently 1,189 lines) into `blend/face_pair/{mod.rs,spine.rs,rails.rs,overflow.rs}` to stay comfortably below 1,500 lines.
  - **Spine Construction (`spine.rs`)**: Construct exact signed offset surfaces $O_A = \text{offset}(S_A, \pm R)$ and $O_B = \text{offset}(S_B, \pm R)$ (analytic offsets for `Plane`/`Cylinder`/`Cone`/`Sphere`/`Torus` and `SurfaceDef::Offset` / `SurfaceEval` for `Revolution`/`Nurbs`), then solve the rolling-ball center spine $c(s) = O_A \cap O_B$ using `ssi::intersect_surfaces`.
  - **Contact Rails & Rolling-Ball Surface (`rails.rs`)**: Project spine points $c(s)$ orthogonally onto $S_A$ and $S_B$ via `SurfaceEval::closest_point` to obtain contact rails $p_A(s), p_B(s)$ and exact unit contact normals $n_A(s), n_B(s)$. Construct the exact rational quadratic-in-$u$ / cubic-in-$v$ rolling-ball canal NURBS patch (or exact analytic `Cylinder`/`Torus` when both supports are analytic planes/coaxial cylinders) verifying G1 tangency along both rails and strict ball-distance $\|X(u, v) - c(v)\| = R$ within tolerance.
  - **Overflow & Intent Separation (`overflow.rs`)**: Trim both primary support faces along their contact rails, detect and consume/trim intervening bridge or chamfer faces lying strictly between $p_A(s)$ and $p_B(s)$, compute signed contact-land separation against adjacent features/ribs, and emit structured `BlendIntentReport` / `KernelError::Unsupported` whenever strict radius `R` is infeasible or contacts cross — directly honoring `evaluate-blend-intent`.
- **Mixed-Valence `N >= 3` Vertex Setback Corner Patches (`blend/setback/`)**:
  - Decompose `blend/setback.rs` (839 lines) into `blend/setback/{mod.rs,mixed_valence.rs,corner_patch.rs}`.
  - Support arbitrary valence `N >= 3` with per-edge radius `r_i` and setback `s_i` (`s_i > r_i`) and arbitrary mixed convex/concave edge signs (`sign_i in {-1, +1}`), computing exact trim curves where each edge ribbon meets its setback cross-section plane and where adjacent support faces intersect the setback boundary.
  - Construct a G1-continuous N-sided corner patch (using exact rational Coons/Gregory-style multi-patch decomposition around the corner centroid, represented as standard `SurfaceDef::Nurbs` faces with matched boundary tangents across every ribbon rim and support face boundary), stitch into the solid with synchronized `PCurve`s, and validate closed Euler characteristic.
- **Continuous 3D RMF Sweep Twist & Scale Laws (`loft/laws.rs`)**:
  - Introduce `#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)] pub enum SweepLaw` in `cadio-model` (re-exported by `cadio-kernel`):
    - `Constant(f64)`
    - `Linear { start: f64, end: f64 }`
    - `SmoothStep { start: f64, end: f64 }` (Hermite $3s^2 - 2s^3$ with zero endpoint derivatives)
    - `PiecewiseLinear { knots: Vec<(f64, f64)> }` (strictly increasing $s_0 = 0 < \dots < s_m = 1$)
    - `CubicSpline { knots: Vec<(f64, f64)> }` (natural/clamped deterministic $C^2$ cubic spline over sorted knots)
  - Extend `SweepOptions` with `twist_law: SweepLaw` and `scale_law: SweepLaw` (preserving `SweepOptions::linear(twist_radians, end_scale)` / backward-compatible defaults so zero existing callers break).
  - In `loft/laws.rs`: validate positivity of `scale_law` over $[0, 1]$ (checking analytical/sampled minima), validate closed-spine periodicity ($\sigma(0) = \sigma(1)$ and $\theta(1) - \theta(0) = 2\pi k$), sample stations adaptively where $|\theta'(s)|$, $|\sigma'(s)|$, or spine curvature $\kappa(s)$ is large, check local curvature fold-back ($\max_p (\sigma(s) \|p\|) \cdot \kappa(s) < 1 - \epsilon$), apply rotated/scaled profiles in the RMF frame `(normal, binormal)`, and skin cleanly into validated closed NURBS walls and caps.
  - Wire `doc.fillet_face_to_face`, `doc.fillet_vertex_setback`, and `doc.sweep` (`twist_law`, `scale_law`) through `cadio-model/src/commands/`, `cadio-design/src/part/`, and `cadio-app/src/session/m4/` with full `.cadio` replay and `lift_document` round-trip.

## Risks / Trade-offs

- **[Risk] Simultaneous N-body vertex imprinting on near-coincident triple intersections can produce tiny sub-tolerance edges if vertices aren't clustered consistently** -> **Mitigation:** Cluster triple-intersection vertices deterministically by sorting candidate points lexicographically and welding within `max(tol(V))` before face splitting, updating adjacent `Line`/`Nurbs` edge endpoints atomically.
- **[Risk] NURBS–NURBS UV splitting on closed periodic NURBS patches (such as a torus or wrapped loft written as NURBS) can straddle the periodic UV seam** -> **Mitigation:** Detect `SurfaceEval::period()` on both `u` and `v` before building the 2D UV graph, unwrap continuous `PCurve` branches across the period boundary, and split cleanly along the canonical seam.
- **[Risk] `loft.rs` (1,424 lines) and `blend/stitch.rs` (1,404 lines) sit right below the 1,500-line ratchet** -> **Mitigation:** Place all new sweep law evaluation and adaptive station generation in `loft/laws.rs`, and decompose `blend/face_pair/` and `blend/setback/` into directories rather than appending to `blend/stitch.rs`.
- **[Risk] Retiring `boolean.rs` helpers could accidentally alter a verbatim refusal string asserted in `docs/architecture.md` or integration tests** -> **Mitigation:** Run the full `cadio-kernel` and `cadio-app` (`modeling`, `agent`, `dsl`) suites after every step of Track 2B-1, preserving every documented admission refusal contract verbatim.

## Parallel Execution & Integration Plan

1. **Prerequisite**: Wave 2B Step 1 (`R5` hotspot split: `classify/`, `interference/`, `fuse/assemble/`, `contact/`) merges to `main` first (or Wave 2B tracks branch cleanly atop it).
2. **Track 2B-1 (`#143` retirement)** lands fast and clean on `refactor/retire-legacy-booleans`, deleting `zone.rs` and slimming `boolean.rs`/`solid_boolean.rs` with zero functional regressions.
3. **Track 2B-2 (`feat/nbody-fuse-and-nurbs-trim`)** and **Track 2B-3 (`feat/face-pair-setback-sweep-laws`)** execute in parallel on completely disjoint module trees (`fuse/nbody/`, `ssi/nurbs_pair.rs`, `face_split/nurbs_trim.rs` vs. `blend/face_pair/`, `blend/setback/`, `loft/laws.rs`).
4. Each track passes `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just wasm-check`, `just clippy`, `just test-fast`, full `cadio-kernel` integration tests, and `just kernel-eval` (for 2B-3).
5. After all three tracks merge to `main`, run full `just check` and archive `openspec/changes/deliver-wave2-unified-boolean-and-blends/`.

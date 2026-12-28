# Design: Wave 4A–4B — Class-A G2/G3 Variational Fairing, Sub-D <-> NURBS Surfacing, Mold & Castings, and Piping / Wire Routing Workbenches

## Context

See `proposal.md` for motivation and scope. Wave 4A–4B builds directly on `origin/main` (`e3da5b2`) while preserving every boundary in `docs/architecture.md`:
- Crate DAG (`scripts/rust-dependency-baseline.txt`): `cadio-model` has zero workspace deps; `cadio-kernel -> cadio-model`; `cadio-exchange -> {cadio-kernel, cadio-model}`; `cadio-viewer` has zero workspace deps; `cadio-design -> {cadio-exchange, cadio-kernel, cadio-model}`; `cadio-app` composes all five and confines windowing/GPU crates (`just arch-check`, `just ui-layering`).
- K0 determinism: `BTreeMap`/`BTreeSet` only in crate `src/` (`just deterministic-collections`), sequential `EntityId` / `Builder` allocation, bit-identical repeat evaluation.
- Pure safe Rust (`unsafe_code = "deny"`, `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`), core `wasm32-unknown-unknown --no-default-features` compatibility (`just wasm-check` on `cadio-model`, `cadio-kernel`, `cadio-design`), and the `<= 1,500`-line source-size ratchet (`just source-size`).
- Consolidated `cadio-app` integration suites (`just test-layout`: strictly the 6 domain suites `agent`, `benchmarks`, `dsl`, `gpu_display`, `modeling`, `ui_ux`).

### Observed Baseline Seams & Source-Size Hotspots (`e3da5b2`)

Every file at `>= 1,350` lines on `origin/main` (`e3da5b2`) is a protected hotspot. No Wave 4 track may push any existing or new Rust file past `1,500` lines:

| File | Current Lines (`e3da5b2`) | Relevance / Guardrail |
| --- | ---: | --- |
| `crates/cadio-app/src/session/mod.rs` | 1,499 | CRITICAL HOT (1 line headroom): do NOT add logic or multi-line handlers here; register modules via `session/builtin.rs` (270 lines) or extract a small dispatcher submodule before touching |
| `crates/cadio-model/tests/commands.rs` | 1,498 | CRITICAL HOT: add new model command tests in dedicated files `crates/cadio-model/tests/{wave4_surfacing.rs,wave4_verticals.rs}` |
| `crates/cadio-design/src/part/builders.rs` | 1,493 | CRITICAL HOT: place surfacing, mold, and routing builders in `cadio-design/src/{surfacing.rs,mold.rs,routing.rs}` |
| `crates/cadio-app/src/mcp_facade.rs` | 1,487 | HOT: auto-surface new commands via `session/builtin.rs` command registry rather than hand-coding wrappers |
| `crates/cadio-model/src/document.rs` | 1,478 | HOT: keep any additive schema wiring `<= 8` lines; place payload structs in dedicated `cadio-model/src/{subd.rs,mold.rs,routing.rs}` |
| `crates/cadio-design/src/eval.rs` | 1,449 | HOT: place DSL evaluation dispatch in `eval/{surfacing_methods.rs,verticals_methods.rs}` |
| `crates/cadio-design/src/eval/part_methods.rs` | 1,435 | HOT: do NOT append surfacing/mold/routing methods here |
| `crates/cadio-design/src/eval/calls.rs` | 1,411 | HOT: keep call-routing hooks `<= 6` lines delegating to dedicated track submodules |
| `crates/cadio-kernel/src/loft.rs` | 1,410 | HOT: reuse `sweep_along_curve` / `sweep_hollow_tube` read-only from `cadio-kernel/src/routing/` |
| `crates/cadio-app/src/session/builtin/observe.rs` | 1,406 | HOT: place `observe.surface_continuity`, `observe.draft_analysis`, and `observe.routing_bom` in track-owned `builtin/{surfacing.rs,mold_routing.rs}` |
| `crates/cadio-kernel/src/surface_eval.rs` | 1,402 | HOT: reuse `SurfaceEval` read-only from `fairing/` and `mold/` |
| `crates/cadio-kernel/src/fuse/split.rs` | 1,357 | HOT: reuse `general_fuse` / `general_fuse_many` read-only from `mold/split.rs` |
| `crates/cadio-kernel/src/nurbs_ops/surface_ops.rs` | 923 | Sibling seam for `cadio-kernel/src/fairing/` (keep `nurbs_ops` focused on basis/knot/fill primitives) |
| `crates/cadio-model/src/sketch3d.rs` | 908 | Direct upstream contract consumed by Track 4B `routing` |
| `crates/cadio-kernel/src/sketch3d_wire.rs` | 835 | Direct upstream wire-lowering contract reused by Track 4B `routing` |
| `crates/cadio-kernel/src/curvature_comb.rs` | 753 | Direct diagnostic verifier reused by Track 4A `fairing` |
| `crates/cadio-kernel/src/draft.rs` | 402 | Direct face-drafting sibling for Track 4B `mold/draft_analysis.rs` |
| `crates/cadio-app/src/session/builtin.rs` | 270 | Clean command registration entry point (`<= 10` lines per track) |

## Parallel Non-Overlapping Module Ownership

Tracks 4A and 4B (and sibling Change 2 Tracks 4C and 4D, plus active Wave 3D/3E) own strictly disjoint directories and primary source files so four workers can execute concurrently in isolated worktrees with zero primary-file collisions:

| Track | Owned New / Primary Modules (Exclusive Ownership) | Minimal Shared Wiring Hooks (Additive, `<= 10` lines each; respect 1,500-line cap) | Consolidated Test Targets |
| --- | --- | --- | --- |
| **4A: Class-A Fairing & Sub-D <-> NURBS** | `crates/cadio-model/src/{subd.rs,commands/surfacing.rs}`, `crates/cadio-kernel/src/fairing/{mod.rs,curve.rs,surface.rs,continuity.rs}`, `crates/cadio-kernel/src/subd/{mod.rs,catmull_clark.rs,to_nurbs.rs,from_nurbs.rs}`, `crates/cadio-design/src/{surfacing.rs,eval/surfacing_methods.rs,lift/surfacing.rs}`, `crates/cadio-app/src/session/{surfacing.rs,builtin/surfacing.rs}` | `cadio-model/src/{lib.rs,commands.rs}`, `cadio-kernel/src/lib.rs`, `cadio-design/src/{lib.rs,eval/calls.rs,lift.rs}`, `cadio-app/src/session/builtin.rs` | `crates/cadio-model/tests/wave4_surfacing.rs`, `crates/cadio-kernel/tests/{fairing_continuity.rs,subd_nurbs.rs}`, `crates/cadio-design/tests/surfacing_dsl.rs`, `crates/cadio-app/tests/modeling/class_a_surfacing.rs`, `crates/cadio-app/tests/dsl/class_a_surfacing.rs` |
| **4B: Mold & Castings + Piping / Wire Routing** | `crates/cadio-model/src/{mold.rs,routing.rs,commands/verticals.rs}`, `crates/cadio-kernel/src/mold/{mod.rs,draft_analysis.rs,parting.rs,shrinkage.rs,split.rs}`, `crates/cadio-kernel/src/routing/{mod.rs,pipe.rs,fittings.rs,harness.rs,verify.rs}`, `crates/cadio-design/src/{mold.rs,routing.rs,eval/verticals_methods.rs,lift/verticals.rs}`, `crates/cadio-app/src/session/{mold_routing.rs,builtin/mold_routing.rs}` | `cadio-model/src/{lib.rs,commands.rs}`, `cadio-kernel/src/lib.rs`, `cadio-design/src/{lib.rs,eval/calls.rs,lift.rs}`, `cadio-app/src/session/builtin.rs` | `crates/cadio-model/tests/wave4_verticals.rs`, `crates/cadio-kernel/tests/{mold_castings.rs,piping_routing.rs}`, `crates/cadio-design/tests/verticals_dsl.rs`, `crates/cadio-app/tests/modeling/{mold_castings.rs,piping_routing.rs}`, `crates/cadio-app/tests/dsl/verticals.rs` |

Cross-change isolation note: Sibling Change 2 Tracks **4C** (`cadio-model/src/{pmi.rs,drawing_import.rs}`, `cadio-kernel/src/pmi/*`, `cadio-exchange/src/{step/pmi_ap242.rs,drawing_import/*}`) and **4D** (`cadio-viewer/src/streaming/*`, `cadio-model/src/cam.rs`, `cadio-kernel/src/{cam/*,fea/modal/*}`, `cadio-exchange/src/gcode/*`, `cadio-app/src/session/streaming_cache.rs`) own zero primary files in Tracks 4A or 4B. Active Wave 3D (`step/{basis_curves,units}.rs`, `heal/pcurve_repair.rs`, `blend/imported_fillet.rs`) and Wave 3E (Windows host/packaging) likewise have zero primary-file overlap.

## Goals / Non-Goals

**Goals:**
- Deliver deterministic pure-Rust variational NURBS curve and surface fairing minimizing bending/thin-plate energy under `C0`/`G1`/`G2` boundary constraints and strict point-wise deviation bound `delta_max`, verified by strict energy reduction and `CurvatureComb` smoothness.
- Deliver pure-Rust `match_surface_continuity` up to `G3` curvature-derivative continuity across analytic and NURBS boundaries (`G1 <= 0.5 deg`, `G2 <= 1%` relative curvature error, `G3` curvature-derivative continuity).
- Deliver pure-Rust Catmull-Clark Sub-D <-> NURBS conversion producing exact bicubic B-spline patches on regular quads and G1-verified patches around extraordinary vertices (`valence != 4`) stitched into watertight validated `Body` solids, plus `nurbs_to_subd_cage` extraction.
- Deliver Mold & Castings (`analyze_draft_undercuts`, parting-line extraction, ruled/radiate parting surfaces, isotropic/anisotropic shrinkage, watertight core/cavity mold-block split via `general_fuse` with closed-form volume conservation).
- Deliver `Sketch3D`-based Piping & Wire Routing (`min_bend_radius` refusal, standard `Elbow`/`Tee`/`Flange` fittings, harness bundle diameter sizing, `observe.routing_bom` cut-list BOM, and clash/bend verification).

**Non-Goals:**
- Do not add external linear-algebra crates, BLAS/LAPACK bindings, C/C++ geometry kernels, or `unsafe` code.
- Do not support arbitrary non-quad / T-spline / open-non-manifold control cages in `cadio-kernel::subd` (refuse non-manifold or invalid cages explicitly by name).
- Do not implement multi-slide side-action lifters, cooling channel thermal CFD, or automated gate/runner optimization in `cadio-kernel::mold`.
- Do not build a disconnected 3D path representation for Piping/Wire Routing; reuse `Sketch3D` directly and refuse unresolved/disconnected spines.
- Do not implement P&ID or ECAD netlist schematic importers in Track 4B.

## Key Design Decisions

### 1. Track 4A — Class-A G2/G3 Variational Fairing & Sub-D <-> NURBS Surfacing

- **Variational NURBS Curve & Surface Fairing (`cadio-kernel/src/fairing/{curve.rs,surface.rs}`)**:
  - **Energy functionals**:
    - Curve bending energy: $E_{\text{bend}}(C) = \int_{t_0}^{t_1} \|C''(t)\|^2\,dt$ discretized via exact Gauss-Legendre quadrature over knot spans into a symmetric positive semi-definite Gram matrix $H_{\text{curve}}$ in control-point coordinates $P \in \mathbb{R}^{n \times 3}$ (for rational curves with positive weights $w_i > 0$, fair Euclidean positions holding weights positive or in homogeneous space with post-normalization check).
    - Surface thin-plate energy: $E_{\text{tp}}(S) = \iint_\Omega \left(\|S_{uu}\|^2 + 2\|S_{uv}\|^2 + \|S_{vv}\|^2\right)\,du\,dv$ assembled deterministically over tensor-product knot cells via Gauss quadrature into a sparse/banded SPD quadratic form $\frac{1}{2} X^T H X$.
  - **Boundary continuity locks (`FairingBoundaryConstraint::{Free, C0, G1, G2}`)**:
    - `C0`: fixes boundary control points ($P_0$, $P_{n-1}$ or surface boundary rows/columns).
    - `G1`: fixes boundary control points plus first interior ring ($P_1$, $P_{n-2}$) so boundary tangents remain invariant.
    - `G2`: fixes boundary plus first two interior rings ($P_1, P_2$ and $P_{n-2}, P_{n-3}$) so boundary tangent and curvature remain invariant (requiring sufficient control points: `n >= 2 * (order + 1) + 1`, otherwise refusing with `KernelError::Degenerate` naming the insufficient control-point count).
  - **Maximum deviation bound (`delta_max > 0`)**:
    - Minimize $\frac{1}{2} (P - P_0)^T H (P - P_0) + P_0^T H (P - P_0) + \frac{\lambda}{2} \|P - P_0\|_2^2$ with respect to free interior control points via pure-Rust deterministic Cholesky / preconditioned CG with damping/trust-region scaling and per-point radial clamping $\|P_i - P_{i,0}\| \le \delta_{\text{cp}}$ verified against dense surface/curve sample evaluation $\max_{u,v} \|S_{\text{faired}}(u,v) - S_{\text{orig}}(u,v)\| \le \delta_{\max}$.
    - If a step overshoots `delta_max` on evaluated samples, deterministic binary line-search along $(1 - \alpha) P_0 + \alpha P^*$ finds the largest $\alpha \in (0, 1]$ satisfying $\max \text{dev} \le \delta_{\max}$ and strictly $E(S_{\text{faired}}) < E(S_{\text{orig}})$.
  - **Curvature Comb Smoothness Verification**:
    - Reuses `cadio_kernel::curvature_comb` (`CurvatureCombOptions`) directly to compute pre- and post-fairing curvature total variation $TV(\kappa) = \sum_k |\kappa_{k+1} - \kappa_k|$ and peak curvature oscillation, confirming strictly lower bending/thin-plate energy and smoother comb profiles without artificial spike injection.

- **Pure-Rust G1/G2/G3 Surface Continuity Matching (`cadio-kernel/src/fairing/continuity.rs`)**:
  - Define `SurfaceContinuityOrder::{G1, G2, G3}` and `MatchSurfaceRequest { target_side: SurfaceSide, reference: MatchReference, order: SurfaceContinuityOrder, preserve_opposite: FairingBoundaryConstraint, c0_tolerance: f64 }`, where `MatchReference` accepts either a `NurbsSurface` + `SurfaceSide` or an analytic `SurfaceDef` (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) along a shared boundary curve.
  - Ensure sufficient cross-boundary degree via exact `elevate_surface_degree_{u,v}` when needed (minimum degree 2 for `G1`, 3 for `G2`, 4 for `G3`; refuses if target surface cannot be elevated or has degenerate boundary derivatives).
  - Compute exact reference boundary frames $(P(v), T_v(v), N(v), \kappa_n(v), \frac{d\kappa_n}{ds}(v))$ along Greville / dense sample stations using exact analytic formulas (`SurfaceEval` + exact third-order cross-boundary derivatives for analytic surfaces and exact rational curve/surface derivatives up to 3rd order via Leibniz/quotient rule in homogeneous coordinates for NURBS):
    - **Row 0 (`C0`)**: exact position match to reference boundary within `c0_tolerance`.
    - **Row 1 (`G1`)**: align cross-boundary derivative $S_u(0, v)$ into the reference tangent plane $N_{\text{ref}}(v) \cdot S_u(0, v) = 0$ while preserving positive outward flow length.
    - **Row 2 (`G2`)**: solve cross-boundary second derivative $S_{uu}(0, v)$ so normal curvature $\kappa_n = \frac{N \cdot S_{uu}}{\|S_u\|^2}$ matches $\kappa_{n,\text{ref}}(v)$ along the entire boundary.
    - **Row 3 (`G3`)**: solve cross-boundary third derivative $S_{uuu}(0, v)$ so the arc-length rate of change of normal curvature $\frac{d\kappa_n}{ds}$ matches the reference boundary derivative across the seam.
  - Return `SurfaceMatchReport { achieved_order, max_position_gap, max_g1_angle_deg, max_g2_rel_curvature_err, max_g3_rel_derivative_err, sample_count }`, strictly verifying:
    - `G1`: `max_g1_angle_deg <= 0.5` deg,
    - `G2`: `max_g1_angle_deg <= 0.5` deg and `max_g2_rel_curvature_err <= 0.01` (`<= 1%`, using absolute floor `1e-4` when $|\kappa_{\text{ref}}| < 10^{-4}$),
    - `G3`: `G1` + `G2` bounds plus `max_g3_rel_derivative_err <= 0.02` (`<= 2%`, using absolute floor `1e-4` when $|\frac{d\kappa}{ds}_{\text{ref}}| < 10^{-4}$).

- **Pure-Rust Catmull-Clark Sub-D <-> NURBS Conversion (`cadio-model/src/subd.rs`, `cadio-kernel/src/subd/`)**:
  - `SubdCage`: deterministic indexed `vertices: Vec<Point3>`, `quads: Vec<[usize; 4]>`, optional `creases: BTreeMap<(usize, usize), f64>` (normalized `(min, max)` edge keys, weight in `[0.0, 1.0]`).
  - Upfront topological validation refuses empty cages, out-of-range vertex indices, duplicate vertices within a quad, non-manifold edges incident to `> 2` quads, or inconsistent half-edge orientation across shared edges.
  - **Regular Quads (all 4 corners valence 4, interior)**: Directly assemble the exact 16-control-point uniform bicubic B-spline patch (`degree_u = 3, degree_v = 3`, clamped Bézier/B-spline basis conversion) from the quad's deterministic 1-ring neighborhood — mathematically identical to the exact Catmull-Clark limit surface to machine precision (`<= 1e-12`).
  - **Extraordinary Vertices (`valence != 4`)**:
    - Perform deterministic local Catmull-Clark refinement (`subd/catmull_clark.rs`, 1–2 adaptive levels so every extraordinary vertex is isolated by at least one ring of regular quads) and construct exact limit positions ($v^\infty = \frac{n-2}{n} v + \frac{1}{n^2}\sum e_i + \frac{1}{n^2}\sum f_i$) and exact limit tangent planes (discrete Fourier eigenvectors of the Catmull-Clark subdivision matrix) around each extraordinary vertex.
    - Fit bicubic Gregory/Bézier-compatible rational/polynomial B-spline corner patches matching shared boundary curves (`C0` exact shared control columns) and tangent planes along all incident seams (`G1 <= 0.5 deg` verified across every extraordinary seam!).
  - **Watertight B-Rep Stitching (`subd/to_nurbs.rs`)**:
    - Convert every patch to `SurfaceDef::Nurbs`, create shared canonical `Edge`s (single `CurveDef::Nurbs` shared by the two opposite-sense `Coedge`s on adjacent faces) with exact `PCurve` domain trims, assemble `Shell` and `Body` (`BodyKind::Solid` for closed cages, `BodyKind::Sheet` for open cages), and gate the output through `cadio_kernel::validate`!
  - **Reverse Extraction (`nurbs_to_subd_cage` in `subd/from_nurbs.rs`)**:
    - Extracts a conforming quad `SubdCage` from a NURBS/analytic B-Rep solid or quad patch network by building a deterministic shared-vertex topology across matched quad face boundaries (inverting regular bicubic patch 1-ring stencils where exact, or Greville/boundary-preserving quad control net extraction with bounded deviation report), refusing non-quad trimmed/degenerate faces outside the extraction closure explicitly by name.

### 2. Track 4B — Mold & Castings + Piping / Wire Routing Workbenches

- **Mold & Castings (`cadio-model/src/mold.rs`, `cadio-kernel/src/mold/`)**:
  - **Exact Draft-Angle & Undercut Analysis (`analyze_draft_undercuts`)**:
    - Normalizes `pull_direction` ($\hat{p}$, refusing zero/non-finite vectors) and validates `min_draft_angle_deg` (`> 0.0` and `< 89.0`, finite).
    - For every face $F$ in the closed solid `Body`, evaluates outward unit normals $\hat{n}(u,v)$ via `SurfaceEval` over a deterministic trimmed `(u,v)` lattice plus boundary edge samples:
      - Draft angle at a sample: $\alpha = \arcsin(\text{clamp}(\hat{n} \cdot \hat{p}, -1, 1))$ in degrees (so horizontal top faces have $+90^\circ$, vertical walls have $0^\circ$, bottom faces have $-90^\circ$, and drafted cavity/core walls have $|\alpha| \ge \theta_{\min}$).
      - Classifies each face into `MoldSide::{Cavity, Core, Straddling}` and `DraftClassification::{PositiveDraft, InsufficientDraft, ZeroDraft, Undercut}` (detecting true geometric undercuts where a ray along $+\hat{p}$ from a cavity-side sample or $-\hat{p}$ from a core-side sample re-enters the solid body, as well as inverted draft faces!).
      - Returns deterministic `DraftAnalysisReport` (keyed by `FaceId` in `BTreeMap` order) containing per-face `min_draft_deg`, `max_draft_deg`, `classification`, `side`, `undercut_face_ids`, and summary counts.
  - **Parting-Line Extraction (`mold/parting.rs`)**:
    - Identifies every B-Rep edge separating a `Cavity`-classified face from a `Core`-classified face, plus analytic/curved silhouette curves where $\hat{n} \cdot \hat{p} = 0$ on `Straddling` faces (such as equatorial cylinders/spheres/tori).
    - Chains oriented parting segments into closed `PartingLoop`s within `tol(V)` and refuses open, self-intersecting, or non-separable loops cleanly with a named diagnostic.
  - **Ruled / Radiate Parting Surface (`mold/parting.rs`)**:
    - Projects each `PartingLoop` segment outward along the radial vector perpendicular to $\hat{p}$ (or planar extension for planar parting loops) out to the enclosing mold-block perimeter box, constructing exact `Plane` / ruled `NurbsSurface` sheet faces stitched seamlessly along the parting loop.
  - **Isotropic & Anisotropic Shrinkage Scaling (`mold/shrinkage.rs`)**:
    - `ShrinkageSpec::Isotropic { percent: f64 }` or `ShrinkageSpec::Anisotropic { x_percent: f64, y_percent: f64, z_percent: f64 }` (scale factor $s_k = 1 + \text{percent}_k / 100.0$; refuses `s_k <= 0.0` or non-finite values).
    - Scales about a deterministic origin (body centroid or user-supplied origin): isotropic scaling preserves all analytic surfaces (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) analytically; anisotropic scaling preserves `Plane` analytically and promotes curved surfaces/curves cleanly to exact `NurbsSurface`/`NurbsCurve` (or `Ellipse` where analytic) while keeping `validate()` green and exact volume ratio $V' / V = s_x s_y s_z$ within `1e-6` relative.
  - **Watertight Core / Cavity Mold-Block Split (`mold/split.rs`)**:
    - Validates that the enclosing mold block (explicit `MoldBlockBounds` or positive clearance padding `(pad_xy, pad_z_plus, pad_z_minus)` around the shrinkage-compensated part AABB) strictly contains the entire part with positive wall clearance (refusing protrusion upfront).
    - Partitions the mold block against the parting surface and the shrinkage-compensated part using `cadio_kernel::fuse::general_fuse` / `general_fuse_many` (reusing the Wave 2B cellular partition engine — zero duplicate boolean engine!).
    - Classifies exterior cells above the parting surface (along $+\hat{p}$) as `cavity_body`, below (along $-\hat{p}$) as `core_body`, discards the interior part cell, validates both `core_body` and `cavity_body` via `cadio_kernel::validate`, and verifies closed-form volume conservation:
      $$|V_{\text{core}} + V_{\text{cavity}} + V_{\text{part\_scaled}} - V_{\text{mold\_block}}| \le 10^{-5} \cdot V_{\text{mold\_block}}$$

- **Piping / Wire Routing (`cadio-model/src/routing.rs`, `cadio-kernel/src/routing/`, `cadio-design/src/routing.rs`)**:
  - **Direct `Sketch3D` Centerline Consumption**:
    - Every `PipeRoute` and `WireHarness` references one or more solved `Sketch3D` feature IDs (using `cadio_kernel::sketch3d_wire` to lower `Line3D`, `Arc3D`, `Spline3D` segments into exact 3D curves and junction vertices). Zero parallel 3D sketch/path format is invented.
    - Supports orthogonal auto-filleting at sharp 90°/angled `Line3D` corners with requested `bend_radius_mm`, automatically checking corner leg lengths so adjacent bends never overlap (refusing overlapping bend tangents explicitly).
  - **Strict `min_bend_radius` Refusal (`routing/verify.rs`)**:
    - Computes exact minimum radius of curvature $R_{\min}$ on every `Arc3D` and dense curvature extrema on every `Spline3D` via `evaluate_curve_d2`.
    - If any segment has $R_{\min} < \text{spec.min\_bend\_radius\_mm} - 10^{-6}$, refuses with `RoutingError::BendRadiusViolation { route_id, segment_id, measured_radius_mm, min_bend_radius_mm }`.
  - **Standard Pipe Fittings (`routing/fittings.rs`)**:
    - `FittingKind::Elbow { nominal_size_mm, bend_radius_mm, angle_deg }`, `FittingKind::Tee { main_size_mm, branch_size_mm, run_length_mm, branch_length_mm }`, `FittingKind::Flange { nominal_size_mm, outer_diameter_mm, thickness_mm, bolt_count, bolt_circle_diameter_mm, bolt_hole_diameter_mm }`.
    - Generated as closed, validated B-Rep `Body` solids aligned deterministically to `Sketch3D` junction frames (`origin`, `tangent_in`, `tangent_out` / `branch_dir`), with exact fitting BOM records.
  - **Harness Bundle Diameter Calculation (`routing/harness.rs`)**:
    - Given constituent wire outer diameters $d_1, \dots, d_m$ (`> 0`, finite) and optional outer sleeve/jacket wall thickness $t_{\text{jacket}} \ge 0$, computes deterministic bundle outer diameter $D_{\text{bundle}}$ via exact closed-form optimal circle-packing factors for $m \in \{1..7\}$ ($1.0, 2.0, 2.1547, 2.4142, 2.7013, 3.0, 3.0$ for uniform wires) and deterministic greedy spiral circle-packing solver for heterogeneous diameters $d_i$ (verified strictly $\ge \sqrt{\sum d_i^2}$ and non-overlapping in 2D cross-section) plus $2 t_{\text{jacket}}$.
  - **Exact Pipe-Spool & Wire Cut-List BOM (`observe.routing_bom`) & Clash/Bend Verification (`routing/verify.rs`)**:
    - Computes exact straight-run lengths, arc bend developed lengths ($R \cdot \theta$), spline arc lengths (adaptive Gauss-Legendre integration to `1e-9` relative), fitting counts grouped by `(FittingKind, nominal_size_mm)`, per-wire cut lengths (with optional `strip_allowance_mm`), bundle diameters, and optional material mass.
    - Runs pairwise interference / clearance checks (`cadio_kernel::interference` / exact B-Rep bounds + distance) across all routed pipes, fittings, harnesses, and declared obstacle bodies alongside bend-radius checks, reporting exact clashing pairs and bend violations cleanly.
    - `observe.routing_bom` is strictly read-only (`session.revision()` and undo history unchanged).

## Risks / Trade-offs

- **[Risk] Variational fairing could drift boundary tangents/curvatures or exceed `delta_max` on high-curvature regions** -> **Mitigation:** Lock boundary control rings algebraically (`C0`/`G1`/`G2`) before solving, verify evaluated point-wise deviation over a dense `(u,v)` grid, and apply deterministic binary line-search scaling until both `max_deviation <= delta_max` and `E_faired < E_orig` hold simultaneously.
- **[Risk] Extraordinary vertices (`valence != 4`) in Catmull-Clark Sub-D conversion can leave tiny gaps or normal kinks when stitched into a B-Rep solid** -> **Mitigation:** Share canonical edge `CurveDef::Nurbs` entities across incident faces (guaranteeing topological `C0` watertightness), construct limit tangent planes from the exact subdivision eigenbasis, verify `G1 <= 0.5 deg` across every extraordinary seam in tests, and gate every output solid through `cadio_kernel::validate`.
- **[Risk] Complex non-planar parting surfaces in `mold/split.rs` could create sliver cells during `general_fuse`** -> **Mitigation:** Enforce explicit closure bounds (clean closed parting loops, positive mold-block clearance, `Tolerance::for_scale`), validate core and cavity solids individually, assert closed-form volume conservation `V_core + V_cavity + V_part == V_mold_block`, and emit typed `KernelError::Unsupported` refusals on unresolvable undercuts or degenerate parting geometry.
- **[Risk] Adding new session handlers could push `crates/cadio-app/src/session/mod.rs` (1,499 lines) over the 1,500-line ratchet** -> **Mitigation:** Keep `session/mod.rs` untouched (or extract a small routing submodule first so it shrinks below 1,450 lines), and place all Track 4A and 4B handlers in dedicated `session/{surfacing.rs,mold_routing.rs}` and `session/builtin/{surfacing.rs,mold_routing.rs}` files.

## Parallel Execution & Integration Plan

1. **Track 4A** and **Track 4B** branch independently from `origin/main` in isolated worktrees and execute concurrently with zero primary-file collisions (and concurrently with Change 2 Tracks **4C** and **4D**).
2. Each track lands with unit tests, closed-form/invariant tests, negative-control refusal tests, `command_contract_matrix` updates, and passes the full offline verification ladder (`just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just governance-test`, `just spec-check`, `just clippy`, `just test-fast`, plus targeted `modeling`, `dsl`, and `agent` suites).
3. After both tracks merge to `main`, run full `just check`, `just test-ui`, `just test-dsl`, `just test-agent`, sync delta specs to `openspec/specs/`, and archive `openspec/changes/deliver-wave4-class-a-surfacing-and-verticals/`.

# Cadio Geometric Kernel Maturity Audit & Foundation Roadmap

## Kernel Feature and Kernel Eval

Plan a geometric operation and its independent evaluation together. **Kernel
Feature** defines the supported construction, identity changes and reasons
for refusal. **Kernel Eval** defines what a reviewer can measure on the result,
which inputs challenge the claim and where the evidence stops. A new oracle
that exposes a previously invisible defect is progress even when the measured
success rate drops.

| Feature question | Evaluation that accompanies it |
| --- | --- |
| Can a round cross a narrow face? | Compare the delivered radius with the stated requirement across the transition. Separate an allowed adjustment from a strict match. |
| Can two blends share a support? | Track signed contact separation and analytical added volume through the loss of the flat. Retain infeasible requests as negative controls. |
| Can an imported part be edited? | Report import, topology, mesh, named edit and round trip separately on pinned external inputs. |

For [verified design edits](product/roadmap.md#current-priority-verified-design-edits),
start with the [NIST controls](../fixtures/exchange/README.md#nist-geometry-controls)
and compare the original and re-exported geometry in independent readers.
In parallel, extend [Blend Lab](product/blend-lab.md) from sections to the full
housing and reserve unseen families before tuning.
Use the [review checklist](agents/testing.md#kernel-eval) when extending any
capability. These are engineering milestones. Product qualification still
depends on evidence from the actual command and host being claimed.

### What a result establishes

Use these five questions for each claim. Report them separately. A simple
section can give strong mathematical evidence and say little about a new
part family. The last two questions require evidence beyond the kernel.

| Question | Evidence to collect | Gearbox study today |
| --- | --- | --- |
| E1 · Mathematical correctness | Compare the measured geometry to analytical values with units, error bounds and tolerances. Identify sampled checks. | Analytic radius, signed land, and closed-form volume checks on baseline sections, 4 gearbox housing variants (`< 1e-3 mm³`), and 4 unseen STEP stocks. |
| E2 · Robustness | Sweep both sides of topology changes, reverse operation order, check continuity and replay, and retain infeasible inputs. | Frozen `blend-lab-v2` suite (96 evaluations) checks G0/G1/G2 continuity, topology events, no-search replay equality, isolated attempt timeouts/crashes, and preserves rib-to-boss/mid-face failures in denominator (`0` false acceptances). |
| E3 · Generalization | Freeze unseen families and evaluate each operation independently of import success. | 4 frozen unseen STEP families (`unseen_stepped_pocket`, `unseen_clevis_lug`, `unseen_manifold_block`, `unseen_island_ribs`) tested independently of the 6 `dev` NIST FTC controls; see [Gearbox Blend Lab evidence](evidence/gearbox-blend-lab.md). |
| E4 · Engineering intent | Verify protected interfaces, assembly fit, process allowances and limits on the resulting part. | [Design rules](../crates/cadio-design/src/rules.rs) plus Blend Lab protected mounting-plane (`z = 0`), coaxial through-bore, min-wall, and permitted-adjustment gates; shape review tracked separately. |
| E5 · Physical prediction | Record the prediction, simulation assumptions where applicable, as-built measurements, uncertainty and residual. Separate calibration and validation parts. | Planned. Manufacturing a part alone cannot establish predictive accuracy. |

### Reproducing a result

The [section scorer](../scripts/kernel_eval.py) reports a versioned suite,
tolerances, per-case observations and outcomes. The next goal is a standalone
record that lets another engineer both rescore the observations and regenerate
them from source. Retain the following alongside the report.

- Kernel and scorer revisions, source changes including their content and
  digest, lockfile hash, toolchain, build profile and host.
- Versioned cases, input hashes, family split, selectors, design rules,
  tolerances, budget and seed. Include solver source and, when used, the Wasm
  module digest, interface version and configuration.
- Geometry representation, conversions and error bounds, including grid
  resolution and origin for field experiments.
- Raw observations, all scheduled outcomes including missing cases and
  refusals, and commands to regenerate and rescore the run.

Have a second engineer compare case identities, verdicts and measurements
within the predeclared bounds. Investigate discrepancies before citing the
result. [PicoGK's archived release](https://zenodo.org/records/25234023)
illustrates how to cite a precise software version. Once a Cadio run is
independently reproducible and its inputs are cleared for redistribution,
consider a versioned archive and `CITATION.cff` linking software and evidence.

## Historical audit

**Audit baseline:** `2026-11-20`
**Scope:** `cadio-model`, `cadio-kernel`, and `cadio-exchange` (inspected directly against source at the recorded baseline).

This document records a factual source-level audit of Cadio's geometric modeling kernel, calibrates where it stands relative to established open-source and industrial B-Rep kernels (**OCCT** and commercial solid modelers), and defines the dependency-ordered milestones (`M0`–`M5`) required to transition from narrow special-case closures to a general-purpose B-Rep kernel.

---

## Baseline Snapshot (`2026-11-20`)

### Core Geometry Stack Scale & Static Hygiene
Measured on `main` (pure safe Rust with workspace `unsafe_code = "deny"`, zero `todo!`/`unimplemented!` macros in the three core crates, and zero `#[ignore]` tests across the workspace):

| Crate | `src/` LOC | `tests/` LOC | Static `#[test]` count |
| --- | ---: | ---: | ---: |
| `cadio-model` | 4,093 | 1,200 | 59 |
| `cadio-kernel` | 17,419 | 13,246 | 324 |
| `cadio-exchange` | 2,505 | 1,235 | 41 |
| **Core total** | **24,017** | **15,681** | **424** |

*(For comparison, `cadio-app` sits at 34,612 `src/` LOC, `cadio-design` at 3,714, and `cadio-viewer` at 1,856.)*

### Provenance & Evidence Boundary
Consistent with `docs/provenance.md`, Cadio builds and executes with zero proprietary vendor SDK dependencies. Analytic reference observations live under `fixtures/kernel/observations/`; capabilities carry explicit `Evidence` levels (`ReferenceMatched`, `ComparedAndDiffers`, `InvariantOnly`). Comparisons below use public architectural characteristics of established open-source and commercial B-Rep kernels.

---

## 1. Verified Strengths (What Already Holds)

1. **K0 Determinism Contract (`crates/cadio-kernel/tests/determinism.rs`):** Fourteen distinct constructions (boxes, cylinders, slots, holed/tilted profiles, revolves, profile booleans, through-holes, rods, and four-edge fillets) are verified to produce byte-for-byte identical topology order, `EntityId` assignments, and mass properties across repeated builds via sequential `Builder` allocation and `Vec`/`BTreeMap` storage.
2. **Explicit Capability Closure & Honest Refusals (`crates/cadio-kernel/src/capability.rs`):** The closed `Capability` enum and `matrix()` separate proven behavior from unimplemented cases. Out-of-closure inputs fail with explicit, user-facing typed refusal messages (`KernelError::Unsupported`) rather than silent geometric approximations.
3. **Clean Topology-First Engineering Model (`crates/cadio-model/src/topology.rs`, `extrude.rs`, `revolve.rs`):** `Body -> Shell -> Face -> Loop -> Coedge -> Edge -> Vertex` avoids storing display meshes inside canonical B-Rep data. `Face::domain: Option<Domain>` carries parameter-space bounding boxes for faces, `extrude_on` supports multi-loop profiles of lines and arcs with holes, and `revolve` builds exact full-turn solids of planes, cylinders, and cones from straight-segment profiles.
4. **Analytic SSI & Initial NURBS Evaluator/Marcher (`intersect.rs`, `nurbs.rs`, `nurbs_intersect.rs`):**
   - `surface_intersection` solves analytic intersections for plane-plane, plane-cylinder/cone/sphere, sphere-sphere, centered sphere-cylinder, coaxial cone-cylinder/cone-cone, and parallel/perpendicular cylinder-cylinder pairs.
   - `nurbs.rs` evaluates tensor-product rational B-spline surfaces in homogeneous coordinates with exact 1st partials and `8x8` coarse-seeded Newton inversion (`invert`).
   - `nurbs_intersect::bounded_intersection` unifies `NurbsSurface` and bounded `Analytic` surfaces (plane, cylinder, cone, sphere) under the `Bounded` trait, marching to `1e-14`–`1e-16` point-on-surface residuals in closed-form validation cases (`bounded_intersect.rs`: paraboloid-plane `1.7e-14`, sphere-plane `8.9e-16`).
5. **Spatially Indexed Mesh Queries (`interference.rs`, `compare.rs`):** Projected 2D `RayGrid` indexing and a median-split BVH accelerate 128³ volume-difference sampling from ~275 s to ~9.5–12.8 s while matching brute-force cell classification identically.

---

## 2. Verified Gaps, Discrepancies, and Technical Debt (Source-Level Findings)

Direct inspection of `cadio-model`, `cadio-kernel`, and `cadio-exchange` surfaces five concrete structural limitations and discrepancies between claimed closure status and actual code behavior:

### 2.1 Variable-Radius Blend Mathematical Discrepancy & Non-Solid Scope
- **Files:** `crates/cadio-kernel/src/fillet_variable.rs`, `crates/cadio-kernel/tests/fillet_variable.rs`, `docs/roadmap.md`.
- **Finding:** `variable_blend` constructs a degree-`(1, 2)` rational ruled patch by linearly scaling a spine-orthogonal quarter-circle arc by `r(s)` along a straight right-angled edge. Contrary to the claim in `docs/roadmap.md` and `the_blend_is_the_envelope_of_its_rolling_ball` that this surface *is* the swept-sphere envelope pointwise, the test only verifies distance and normal tangency on the two boundary contact lines (`across = 0.0` and `across = 1.0`), missing interior normal alignment.
- **Mathematical gap:** A true rolling-ball canal surface satisfies $(X - c(s)) \cdot \partial X / \partial s = 0$ everywhere (its characteristic circles tilt out of the spine-normal plane in proportion to $r'(s)$). The current ruled patch instead satisfies:
  $$\frac{\partial X}{\partial s} \cdot u(\theta) = r'(s)\bigl(1 - \cos\theta - \sin\theta\bigr)$$
  which equals zero only at the two boundaries $\theta = 0, \pi/2$ and diverges in the interior (reaching $(1 - \sqrt{2})\,r'(s) \approx -0.414\,r'(s)$ at $\theta = \pi/4$). Furthermore, `VariableBlend` is an isolated surface patch struct — it neither trims adjacent faces nor returns a `Body`.

### 2.2 Fragmented 4-Path Boolean Architecture & Unresolved Curved-Boolean Limits
- **Files:** `profiles.rs`, `boolean.rs`, `solid_boolean.rs`, `assemble.rs`, `zone.rs`.
- **Finding:** Booleans are split across four isolated, shape-constrained pipelines rather than one general B-Rep boolean engine:
  1. **2D profile boolean (`profiles.rs`):** Line-only, single-loop, no-touching 2D outline combinations.
  2. **Round-feature specialization (`boolean.rs`):** `cut` and `combine_cylinder` only handle a cylindrical tool against an axis-aligned planar plate without breaking side walls.
  3. **Planar solid boolean (`solid_boolean.rs`):** Clips every polygon of `A` against *all* infinite planes of `B` without spatial broad-phase culling; classifies cells with 5 fixed-direction `f64` rays (no exact adaptive predicates or Simulation of Simplicity); welds vertices by integer grid quantization `(x / tolerance.linear).round() as i64` (vulnerable to bucket-boundary cracks); refuses coincident faces on removal/intersection and all tangent contacts; re-tessellates the entire `Body` on every pairwise merge step inside `merge_faces`; and drops `Body::sweep = None`, blocking downstream prism fillets.
  4. **Experimental curved assembly (`assemble.rs`, `zone.rs`):**
     - Supports no curved `Union`.
     - Allocates hardcoded `EntityId::new(9_000 / 9_100 / 9_500 / 9_800 + ...)` instead of using `Builder`.
     - Generates unshared edges per face and relies on post-hoc geometric welding (`weld`), which leaves seam mismatches (`docs/adr/0035-a-rim-is-one-edge-and-a-side-is-stored.md`).
     - `circle_of` (`crates/cadio-kernel/src/assemble.rs:470-492`) computes only the arithmetic mean center and mean radius without validating coplanarity or constant radius, and yields an incorrect center for open arcs.
     - The canonical **two-sphere lens intersection** fails on both representations: the NURBS-hemisphere path stalls at 12 open edges (`hemisphere_patch.rs`, where `two_hemispheres` also leaves `edges`, `vertices`, and `coedges` empty and cannot pass `validate()`), while the analytic `SurfaceDef::Sphere` path returns two untrimmed full hemispheres weighing `2.879769` against $5\pi/12 = 1.308997$ (`sphere_ball.rs`).

### 2.3 Curve, Surface, and Numerical SSI Limitations
- **Files:** `crates/cadio-model/src/curve.rs`, `crates/cadio-model/src/surface.rs`, `crates/cadio-kernel/src/nurbs.rs`, `crates/cadio-kernel/src/nurbs_intersect.rs`.
- **Model gaps:** `CurveDef` contains only `Line`, `Circle`, `Ellipse`, and the special-purpose `CylinderSeam` — there is **no `NurbsCurve`** and **no analytical/spline `PCurve`** (`Coedge::uv` is a discrete `Vec<(f64, f64)>`). `SurfaceDef` lacks `Torus`, `Revolution`, `Offset`, and procedural blend/loft surfaces; the newly added `SurfaceDef::Extrusion` is refused by `intersect.rs` and all boolean paths.
- **NURBS math gaps:** `nurbs.rs` provides homogeneous evaluation, 1st partials, and `8x8`-seeded Newton inversion, but lacks 2nd partials, curvature queries, knot insertion (Boehm), degree elevation, surface splitting, and curve/surface fitting.
- **Marcher gaps:** `nurbs_intersect.rs` seeds intersections via brute-force $O(N^4)$ comparison of two `24x24` grids (`SEEDS = 24`), marches with a scale-blind fixed world step `reach = 0.02` (up to `MARCH_LIMIT = 8192`), marches only forward from a seed instead of bidirectionally, probes past tangencies with a hardcoded `[0.2, 0.5, 1.0, 2.0]` ladder, and closes open arcs in `close_on_circles` by fitting a plane and sorting by polar angle — an assumption that fails on general non-planar 3D space intersection curves.

### 2.4 Narrow Special-Case Feature Operators
- **Fillet (`fillet.rs`, `fillet_top.rs`, `fillet_four_body.rs`):** All solid fillets either invert a `Body::sweep` back to a 2D profile or instantiate a fixed 20-vertex / 36-edge / 18-face box template. There is no arbitrary B-Rep edge-chain fillet, concave fillet, tangent propagation, vertex setback / N-sided patch blend, face-to-face blend, or chamfer.
- **Shell (`shell.rs`):** Handles only convex planar polyhedra (via $O(F^3)$ triple-plane half-space intersections) and hole-free XY-plane concave prisms (via 2D polygon inward offsetting, approximating reflex rounds as chord polylines). General 3D concave polyhedra and any curved-face offsetting/shelling are unsupported.
- **Sweep (`sweep.rs`):** Handles only single-plane polylines with fixed profile orientation (via per-segment extrusions clipped by 4 bounding-box boolean cuts, excluding arc profiles). No 3D paths, curved spines, Bishop/Frenet frames, twist/scale laws, or multi-section lofts exist.

### 2.5 Core Kernel Infrastructure, Queries, Healing, and Exchange Limits
- **Single body-wide tolerance (`tolerance.rs`):** Lacks per-vertex, per-edge, and per-face tolerant modeling needed to stitch numerical intersection curves and real-world STEP geometry cleanly.
- **Purely topological `validate.rs`:** Checks edge-use multiplicity/senses, dangling vertices, and Euler characteristic (skipped whenever a closed edge is present). It does **not** verify vertex-on-curve, curve-on-surface, loop geometric closure, PCurve-to-3D curve agreement, self-intersections, or positive volume.
- **Indexing & topology kinds:** `Body::edge` and `Body::vertex` perform $O(N)$ linear scans with no adjacency tables; Wire, Sheet, Non-manifold, and Cellular bodies are absent; there is no `TopologyJournal` tracking entity split/merge/delete history across operators.
- **Mass properties (`mass.rs`):** `centroid` and `inertia` refuse all curved bodies (`SurfaceDef::Cylinder`, `Cone`, `Sphere`, `Nurbs`, `Extrusion`); lines 288–326 contain a dead duplicate `SurfaceDef::Cylinder` match arm; whole-patch NURBS quadrature uses a single-domain 8×8 Gauss-Legendre rule without per-knot-span subdivision.
- **Engineering queries (`wall.rs`, `gap.rs`):** `min_wall` casts a single ray per face from the centroid of its largest triangle; `bodies_gap` computes $O(T_1 \times T_2)$ brute-force triangle-to-triangle distance with no spatial index; exact B-Rep extrema and exact ray-surface intersection do not exist.
- **STEP exchange (`step.rs`):** Covers 30 entity types in millimetres only, drops all `PCurve` data on import, cannot write rational NURBS surfaces or `CylinderSeam` edges, and explicitly states in `docs/architecture.md` that it is not intended for third-party industrial STEP interoperability.
- **Unstarted capabilities (0%):** Healing/repair (`K6`), 2D/3D geometric constraint solver (current sketch dimensioning pulls single points directly without a solver), HLR drawing projection, direct modeling (move/offset/replace face), feature recognition/defeaturing, and multi-core assembly scaling.

---

## 3. Benchmark Against Open-Source and Industrial B-Rep Kernels

### Overall Calibration
- **System & Product Architecture:** Cadio's determinism contract, explicit capability matrix, text-based document program, typed Rust design front end, and agent/MCP command loop are unusually disciplined and coherent.
- **Geometric Kernel Engine:** At the time of this M0–M5 baseline audit (`2026-11-20`), Cadio was an **early prototype parametric B-Rep kernel** (~17.4k lines of Rust vs. OCCT's >2M lines of C++ and multi-decade commercial B-Rep kernels).

### Six-Dimension Comparison

| Dimension | Cadio (`2026-11-20` baseline) | OCCT (Open CASCADE) | Tier-1 Commercial B-Rep Kernels |
| --- | --- | --- | --- |
| **1. Geometry representation** | 4 curve kinds (no `NurbsCurve`, no analytical `PCurve`); 6 surface kinds (no `Torus`, `Revolution`, `Offset`, procedural blend); NURBS 1st partials + coarse-seeded `invert` | Complete analytic curves/surfaces + full 2D/3D NURBS suite (knot insertion, elevation, fitting, higher derivatives) + offset/revolve/extrude + 3D curve & per-face `PCurve` dual representation | Complete analytic + NURBS + exact procedural surfaces (rolling-ball blends, offsets, sweeps) + first-class `PCurve` & G1/G2/G3 continuity |
| **2. Topology & tolerance** | Simple manifold `Body->Shell->Face->Loop->Coedge->Edge->Vertex`; single body-wide tolerance; $O(N)$ linear lookups; topology-only `validate`; no evolution journal | `TopoDS` immutable shared `TShape` + `Location`; **per-entity tolerances** (Vertex/Edge/Face); Wire/Sheet/Solid/CompSolid/Compound; full geometric+topological `BRepCheck_Analyzer` | Tolerant Modeling + general cellular/non-manifold topology + evolution journals for persistent naming |
| **3. SSI & general booleans** | 4 isolated special-case paths; planar BSP/cell clipping with grid-quantized welding; curved booleans limited to circular cuts & Steinmetz; **no curved Union**; 2-sphere lens unresolved; fixed-step planar-closing marcher | `IntPatch`/`IntWalk` analytic + adaptive numerical marching with singularity handling; **`BOPAlgo_GeneralFuse`** unified boolean pipeline supporting arbitrary curves/surfaces, coplanarity, tangency, and fuzzy tolerances | Unified exact + adaptive SSI, deep singularity/tangency/near-coincidence resolution, cellular face splitting, simplification/merge, and full journal emission |
| **4. Feature operators** | Fillets limited to prism vertical/top edges & hardcoded 4-edge box; Shell limited to convex polyhedra & XY concave prisms; Sweep limited to planar constant-frame polylines; no Chamfer/Loft/Draft | `ChFi3d` (constant/variable rolling-ball fillets, chamfers, tangent propagation, corner patches); `BRepOffsetAPI` (3D shelling, thickening, pipes, lofts, drafts) | Variable/conic/G2 rolling-ball blends & complex N-sided vertex setbacks, arbitrary free-form shelling with self-intersection trimming, Class-A surfacing, direct face editing |
| **5. Healing & exchange** | **Healing = 0%**; STEP 30-entity mm-only subset dropping PCurves and omitting rational NURBS; ASCII/binary STL | `ShapeFix`/`ShapeUpgrade`/`BRepBuilderAPI_Sewing` healing suite; mature STEP AP203/214/242 (assemblies, layers, colors, PMI), IGES, BREP, glTF | Tolerant geometric/topological healing & sewing; broad multi-CAD STEP/JT/PMI/Drawings translation |
| **6. Queries, HLR, constraints & scale** | Centroid/inertia refuse all curved bodies; triangle-sampled ray wall thickness & $O(T_1 T_2)$ gap; no HLR; no 2D/3D constraint solver; single-threaded | Exact `GProp` mass/inertia across all surfaces; `BRepExtrema` exact B-Rep distance; `HLRBRep` hidden-line projection; TBB parallelism | Exact mass/extrema/interference, production HLR, integrated 2D/3D constraint solvers, multi-threaded 10k+ assembly scale |

### Core Diagnosis: The Special-Case Ceiling
The recent history of the two-sphere lens (`openspec/changes/face-carries-its-domain/tasks.md` and `docs/adr/0035`) demonstrates that Cadio has reached the ceiling of shape-specific closures. Because `Edge` was minted per face instead of shared across faces with analytical/spline `PCurve`s, and because `Loop` lacked explicit outer-vs-hole semantics, assembly-side snapping hit an irreducible floor of 12 open edges on NURBS patches and untrimmed full hemispheres on analytic spheres.

Crossing from a "feature-demo kernel" to a **general-purpose B-Rep kernel** requires investing in shared B-Rep representation, scale-invariant numerical SSI, and one unified boolean pipeline before adding more surface-specific feature operators.

---

## 4. Phased Kernel Foundation Roadmap (`M0`–`M5`)

| Milestone | Core Objective | Primary Crates / Modules | Unblocks |
| --- | --- | --- | --- |
| **M0** | Technical debt & honest-baseline cleanup | `cadio-model`, `cadio-kernel` (`fillet_variable`, `mass`, `assemble`) | Clean baseline with zero misleading claims |
| **M1** | B-Rep bedrock: `NurbsCurve`, `PCurve`, shared edges, per-entity tolerance, geometric `validate`, `TopologyJournal` | `cadio-model`, `cadio-kernel/validate` | K1 closure & watertight curved topology |
| **M2** | Complete NURBS math + scale-invariant numerical SSI + `Torus`/`Revolution`/`Offset` | `cadio-model/surface`, `cadio-kernel/nurbs*` | K2 arbitrary surface-surface intersection |
| **M3** | Single unified General Fuse / Cellular boolean pipeline | `cadio-kernel` (replacing 4 boolean paths) | K3 general booleans & two-sphere lens closure |
| **M4** | General B-Rep local operators (Fillet, Chamfer, 3D Shell/Offset, 3D Sweep/Loft) | `cadio-kernel/fillet*`, `shell`, `sweep` | K4/K5 arbitrary post-boolean modeling |
| **M5** | Industrial STEP AP214/AP242, Healing (`K6`), exact B-Rep queries & adjacent tracks | `cadio-exchange`, `cadio-kernel` | K6 & external CAD interoperability |

### M0 — Technical Debt & Honest-Baseline Cleanup
- **Goal:** Eliminate known mathematical misstatements, dead code, hardcoded IDs, and implicit loop-ordering conventions before expanding the B-Rep model.
- **Concrete work:**
  1. Resolve `crates/cadio-kernel/src/fillet_variable.rs`: either explicitly scope and rename it as a *spine-orthogonal circular-section ruled blend* (updating `docs/roadmap.md` and tests honestly), or implement the true rolling-ball canal surface characteristic circles satisfying $(X - c(s)) \cdot c'(s) = -r(s)r'(s)$ and verify interior normal alignment across $0 < \text{across} < 1$.
  2. Clean up `crates/cadio-kernel/src/mass.rs`: remove the duplicate `SurfaceDef::Cylinder` match arm (lines 288–326), switch multi-span NURBS integration to per-knot-span Gauss-Legendre quadrature, and support centroid/inertia computation on curved bodies (via exact analytic terms where closed-form and converged adaptive quadrature otherwise).
  3. Fix or retire heuristic `circle_of` in `crates/cadio-kernel/src/assemble.rs`: reject non-coplanar or non-constant-radius point sets (or fit circles via three-point/least-squares circle fitting with residual checking), and replace hardcoded `EntityId::new(9_000+...)` allocations with deterministic `Builder` allocation.
  4. Land `Loop::internal: bool` and `Face::outer_loop()` cleanly across all builders, readers, tessellators, and mass evaluators.
- **Exit gate:** Zero known mathematical overclaims in docs/tests, zero dead arms in `mass.rs`, 100% deterministic `Builder` IDs in `assemble.rs`, and all existing plus regression tests green.

### M1 — B-Rep Representation, Tolerant Modeling & Geometric Validation Bedrock
- **Goal:** Give `cadio-model` and `cadio-kernel` the exact topological and tolerance primitives required by real B-Rep booleans and healing.
- **Concrete work:**
  1. **First-class 3D & 2D curves (`cadio-model/src/curve.rs`, `topology.rs`):** Add `CurveDef::Nurbs` (3D rational B-spline curve) and first-class `PCurve` definitions (2D line, circular arc, 2D NURBS) referenced by `Coedge` with explicit parameter intervals `[t0, t1]`, replacing discrete `Coedge::uv` point lists.
  2. **Strict ADR 0035 shared-edge topology:** Enforce a single `Edge` with two stored `Vertex` endpoints shared by adjacent faces, so two faces never sample or terminate a shared rim independently.
  3. **Entity-level tolerant modeling (`cadio-model/src/tolerance.rs`, `topology.rs`):** Store tolerances on `Vertex`, `Edge`, and `Face` enforcing the invariant $\text{tol}(V) \ge \text{tol}(E) \ge \text{tol}(F)$, initialized from body scale and updated during imprecise operations.
  4. **Indexing, body kinds, and `TopologyJournal`:** Add $O(1)$ ID lookup and entity-adjacency indices on `Body` (eliminating $O(N)$ scans in `Body::edge` / `Body::vertex`), explicit body/shell kinds (`Solid`, `Sheet`, `Wire`), and a deterministic `TopologyJournal` recording created, split, merged, and deleted entities.
  5. **Geometric + topological `validate.rs`:** Extend `validate` beyond graph topology to verify vertex-on-curve deviation $\le \text{tol}(V)$, 3D curve-on-surface deviation $\le \text{tol}(E)$, `PCurve`-vs-3D curve synchronization $\le \text{tol}(E)$, loop geometric head-to-tail continuity, non-degenerate edge lengths, and positive enclosed volume on closed solids.
- **Exit gate:** Every construction and boolean output passes full geometric + topological `validate()`; NURBS hemisphere ball fixtures construct genuine shared-edge/vertex topology and pass `validate()`; entity lookups operate in $O(1)$.

### M2 — Complete NURBS Math & Scale-Invariant Numerical SSI
- **Goal:** Make free-form geometry and surface-surface intersection robust across arbitrary scales, curvatures, and non-planar space curves.
- **Concrete work:**
  1. **Complete NURBS toolkit (`nurbs.rs`, new `nurbs_curve.rs`):** Add 2nd partial derivatives, principal/Gaussian curvature, Boehm knot insertion, degree elevation, Bezier decomposition / recursive subdivision, curve/surface splitting, and tolerance-bounded 3D `NurbsCurve` and 2D `PCurve` fitting/approximation.
  2. **Expanded `SurfaceDef` (`cadio-model/src/surface.rs`):** Add `Torus`, `Revolution`, and `Offset` surfaces, and define a unified evaluation/derivative/inversion trait shared by all analytic, swept, and NURBS surface kinds.
  3. **Production numerical SSI (`nurbs_intersect.rs`):**
     - Replace `24x24` $O(N^4)$ brute-force grid intersection with BVH-culled recursive patch subdivision seeding.
     - Replace fixed `reach = 0.02` with scale- and curvature-adaptive predictor-corrector marching in both directions from interior seeds.
     - Terminate open curves cleanly onto surface boundaries / existing edges via boundary-constrained Newton solving so endpoints land on shared vertices.
     - Replace `close_on_circles` coplanar polar sorting with 3D graph-based branch/loop assembly and local Hessian/tangent singularity analysis, outputting fitted `NurbsCurve` + paired `PCurve`s within edge tolerance.
- **Exit gate:** Scale invariance verified from $10^{-3}\text{ mm}$ to $10^{4}\text{ mm}$; non-planar 3D space intersections (unequal skew cylinders, cylinder-torus, intersecting sculpted free-form patches) produce fitted `NurbsCurve` and paired `PCurve`s within tolerance; boundary intersections terminate on shared vertices with zero gap.

### M3 — Unified General Boolean Pipeline (General Fuse / Cellular Subdivision)
- **Goal:** Consolidate `profiles.rs`, `boolean.rs`, `solid_boolean.rs`, and `assemble.rs` into a single staged B-Rep boolean engine covering Union, Removal, and Intersection across all supported surfaces.
- **Concrete work:**
  1. **Broad-phase & pairwise SSI:** AABB/BVH face-pair culling followed by analytic fast-path or M2 numerical SSI (plus adaptive exact orientation predicates for planar geometry, replacing integer-grid quantization welding).
  2. **Edge imprinting & splitting:** Split intersected edges at intersection vertices once and share those vertices across both operands.
  3. **Parameter-space face splitting:** Trim faces in UV space using paired `PCurve`s, handling both outer-boundary replacement (e.g., spherical cap cut) and internal-hole insertion (`Loop::internal = true`) uniformly.
  4. **Classification, coincident/tangent handling & merging:** Classify split cells consistently across `Union`, `Removal`, and `Intersection` (including coincident same/opposite-sense faces, tangent contacts, and multi-shell results), perform topology-driven coplanar/same-surface merging *without* full-body re-tessellation per merge, and emit a `TopologyJournal`.
  5. **Retire legacy special-case shortcuts:** Gradually route `boolean.rs` and `assemble.rs` through the unified pipeline while preserving K0 determinism and existing closed-form precision tests.
- **Exit gate:** Both the analytic-sphere and NURBS-hemisphere **two-ball lenses** close with 0 open edges, pass geometric `validate()`, and match $5\pi/12$ to within $10^{-4}$; `Union`, `Removal`, and `Intersection` work uniformly across planar, cylindrical, conical, spherical, toroidal, and NURBS solids, including multi-step chained booleans and concave solids with holes.

### M4 — General B-Rep Local Feature Operators (Fillet, Chamfer, Shell/Offset, Sweep/Loft)
- **Goal:** Replace profile-reconstruction and hardcoded-template features with genuine B-Rep topological operators that work on arbitrary solids, including post-boolean and imported bodies.
- **Concrete work:**
  1. **General Fillet & Chamfer:** Rolling-ball and spine-law blend generation along arbitrary convex/concave edge chains (straight and curved edges), tangent propagation, true variable-radius canal surface blends, face-to-face blends, 3-edge and N-edge vertex setback/corner patches, and chamfers — operating directly on B-Rep faces/edges without requiring `Body::sweep`.
  2. **General 3D Shell / Offset / Thickening:** Exact analytic offsets + B-spline `SurfaceDef::Offset` approximation, cylindrical/spherical/rolling-ball transitions at convex/reflex edges, and self-intersection trimming via M3 General Fuse (supporting curved bodies and arbitrary 3D concave polyhedra).
  3. **General 3D Sweep & Loft:** Sweeping arc-containing and multi-loop profiles along arbitrary 3D curves (`Line`, `Arc`, `NurbsCurve`) with Rotation-Minimizing (Bishop) / Frenet / guide-curve frames, twist/scale laws, and multi-section Loft/Skinning.
- **Exit gate:** Fillet an intersection rim created by a curved boolean (e.g., cylinder-plate or cylinder-cylinder edge); shell a filleted curved body; sweep a rounded profile along a 3D helical/spline spine — all passing geometric `validate()` and exact/converged mass checks.

### M5 — Industrial Interoperability, Healing, Exact Queries & Adjacent Pillars
- **Goal:** Achieve real third-party STEP exchange, self-healing for imperfect inputs (`K6`), exact engineering interrogation, and scoped expansion of adjacent CAD pillars.
- **Concrete work:**
  1. **STEP AP214/AP242 Interoperability (`cadio-exchange`):** Support rational B-spline curves and surfaces, `TOROIDAL_SURFACE`, `SURFACE_OF_REVOLUTION`, `PCURVE` round-tripping, standard complex `LENGTH_UNIT`/`NAMED_UNIT` chains, cross-unit conversion, and AP242 assembly/PMI metadata, verified against clean-provenance third-party STEP exports (e.g., FreeCAD/OCCT).
  2. **Healing & Repair (`K6`):** Implement tolerance-driven edge sewing, micro-edge/sliver-face removal, PCurve/3D curve resynchronization, and shell orientation repair — always returning explicit diagnostic reports rather than silently distorting geometry.
  3. **Exact Engineering Queries:** Implement B-Rep extrema (point/curve/surface/body minimum distance replacing $O(T_1 T_2)$ triangle scans), full curved-body centroid & inertia tensors, and BVH-accelerated multi-point minimum wall thickness.
  4. **Scoped Adjacent Tracks (non-blocking for M0–M4):** 2D/3D geometric constraint solver for parametric sketching, HLR drawing projection, direct face modeling (push/pull/replace/delete face), and multi-threaded evaluation for large assemblies.
- **Exit gate:** Round-trip complex filleted/curved STEP assemblies with external tools cleanly; heal small-gap imported shells into closed manifolds with reported tolerance inflation; pass exact B-Rep extrema and curved inertia benchmarks.

---

## 5. Engineering Guardrails

1. **No new special-case shape silos:** Do not add another hardcoded geometry template or separate boolean mini-engine when the underlying gap belongs to M1–M3 infrastructure.
2. **Preserve K0 determinism:** Every new structure (`TopologyJournal`, BVH, face splitting, edge sharing) must preserve sequential `Builder` allocation and deterministic ordering (`BTreeMap`/`Vec`, never randomized hash iteration).
3. **Public-API TDD & geometric validation:** Every new capability lands with failing-then-passing public-API tests, full geometric + topological `validate()` assertions, and honest `Capability` / `Evidence` classification.
4. **Strict crate boundaries:** `cadio-model` and `cadio-kernel` remain pure safe Rust (`unsafe_code = "deny"`) with zero dependencies on `cadio-exchange`, `cadio-viewer`, UI toolkits, cloud services, or vendor SDKs.

---

## 6. Post-S5 Progress Snapshot (`2026-12-03`, `main`)

*(Historical Section 1–4 above records the original `2026-11-20` baseline audit verbatim. The table and bullets below reflect verified repository state after Stage S0–S5.)*

| Crate | `src/` LOC (`2026-11-20`) | `src/` LOC (`2026-12-03`) | `tests/` LOC (`2026-12-03`) |
| --- | ---: | ---: | ---: |
| `cadio-model` | 4,093 | 10,789 | 5,571 |
| `cadio-kernel` | 17,419 | 84,877 | 48,724 |
| `cadio-exchange` | 2,505 | 17,817 | 8,302 |
| `cadio-viewer` | 1,856 | 2,551 | 2,029 |
| `cadio-design` | 3,714 | 25,589 | 9,771 |
| `cadio-app` | 34,612 | 91,823 | 68,199 |
| **Workspace total** | **64,199** | **233,446** | **142,596** |

### Status Against `M0`–`M5`
- **Landed / substantially delivered (`M0`–`M5` slices):**
  - **Representation & Identity (`M1`):** `CurveDef::Nurbs`, first-class `PCurve`s, `SurfaceDef::{Torus, Revolution, Offset, Extrusion}`, shared edges, `Loop::internal`, per-entity `Tolerance` (`tol(V) ≥ tol(E) ≥ tol(F)`), `BodyKind::{Solid, Sheet, Wire, NonManifold}`, `TopologyJournal`, `CellTracker`, `BRepScope`, and `.cadio` persistent `! anchor` signature seeds.
  - **NURBS & Numerical SSI (`M2`):** adaptive curvature-driven & boundary-conformed NURBS tessellation, Class-A surface tools (`nurbs_ops`), and marched `Bounded` / `nurbs_intersect` curves.
  - **Booleans & Partition (`M3` partial):** `fuse::general_fuse` + `cellular_partition` (mixed-dimension splitting, `SelectiveKeepRule::AssembleNonManifold`, two-sphere lens support) — legacy `boolean.rs` / `solid_boolean.rs` / `assemble.rs` / `zone.rs` paths remain in-tree alongside `fuse` until full deprecation.
  - **Local Operators (`M4` partial):** G1 & G2 constant/variable/chordal multi-edge blends (`blend.rs`), 4+ edge vertex setback, direct face modeling (`direct.rs`), multi-section loft, guide-curve sweep, and kinematic sweep clash analysis (`kinematics.rs`).
  - **Exchange & Healing (`M5` partial):** modular Check → Clean `HealOptions::industrial()` pipeline (`heal.rs`), industrial-grade STEP AP214/AP242 import/export with rational NURBS, `TOROIDAL_SURFACE`, `SURFACE_OF_REVOLUTION`, `PCurve`s, STL/3MF/glTF/DXF/SVG/PDF codecs, and offline `step_corpus_bench`.
- **Remaining focus (`R1`–`R3`):**
  1. Expand industrial STEP secondary-edit closure (`bored-bspline-cap.step` holed-trim fillet loop & `single_solid.step` imported-body fillet closure) and broaden the offline STEP corpus.
  2. Retire legacy `boolean.rs` / `solid_boolean.rs` / `assemble.rs` / `zone.rs` code paths into `fuse` / `cellular_partition` and generalize NURBS–NURBS boolean trimming & face-to-face blends.
  3. Stand up the P6b DSL/program LSP, deepen 2D drawing & constraint UI workflows, and revisit assembly-scale GPU picking/parallelism.

## M3 retirement sequence ([#143](https://github.com/thinksmart-systems/cadio/issues/143))

*(Completed on `main` in `#406` / `b5bb720` under `2026-12-25-deliver-wave2-unified-boolean-and-blends`: `assemble.rs` and `zone.rs` are removed, `boolean/` and `solid_boolean.rs` are thin admission/merge facades routing 100% of solid Booleans through `cadio_kernel::fuse` with zero fallback assemblers, and `#410` / `f2535f2` completed simultaneous N-body cellular partitioning and regular NURBS–NURBS trimming.)*

Retire each operation with its replacement. Check closed topology and geometric
validation independently of volume. Exercise both operand orders for intersection,
compare with closed forms and verify deterministic cell identities on repeat runs.
The stored inputs and the meaning of the requested operation must survive a
refusal. A failed cellular operation must not invoke a second assembler.

1. **Curved intersection.** Use `fuse::general_fuse` via `combine_bodies`.
   The old `assemble::intersect` is removed. Compare a ball and a through drill
   with the complement of the drilled ring. Intersect an analytic sphere and
   rational hemisphere patches in either order and enforce the lens gate above.
2. **Curved removal.** The standalone bore assembler is removed. Cellular
   removal is checked for ring volume, closure and deterministic IDs. A fully
   enclosed cutter distinguishes a void from a through hole.
3. **Cylindrical cuts.** Migrate `boolean::cut_journalled` and the cylinder
   dispatch in `solid_boolean`. Verify perpendicular and inclined sections,
   cap trims, disjoint tools, repeated cuts, lineage and application replay.
   Delete each displaced closure alongside its passing equivalence tests.
4. **Remaining dispatch.** Qualify planar subdivision, outline operations and
   union against the same cell selection and assembly rules before removing
   duplicate paths. Keep profile construction separate from solid selection.
   Record unsupported contacts explicitly. The full M3 exit gate remains open
   until the complete operation and surface matrix above passes.

---

## 7. Verified Progress Snapshot (`2026-12-25`, `main`)

*(Sections 1–4 record the original `2026-11-20` baseline audit and Section 6 records the `2026-12-03` post-S5 snapshot. The measurements and focus items below reflect verified `main` at `eec5ce0`.)*

| Crate | `src/` LOC (`2026-12-03`) | `src/` LOC (`2026-12-25`) | `tests/` LOC (`2026-12-25`) | Static `#[test]` (`2026-12-25`) |
| --- | ---: | ---: | ---: | ---: |
| `cadio-model` | 10,789 | 16,316 | 7,091 | 175 |
| `cadio-kernel` | 84,877 | 110,703 | 63,203 | 1,203 |
| `cadio-exchange` | 17,817 | 23,258 | 11,338 | 176 |
| `cadio-viewer` | 2,551 | 4,355 | 2,032 | 69 |
| `cadio-design` | 25,589 | 39,934 | 14,579 | 275 |
| `cadio-app` | 91,823 | 134,564 | 79,927 | 1,308 |
| **Workspace total** | **233,446** | **329,130** | **178,170** | **3,206** |

### Landed Kernel & Exchange Closures Since `2026-12-03`

- **Wave 4A–4D Class-A Surfacing, Verticals, Semantic MBD/PMI, 2D Drawing Import, 10k+ Streaming, Multi-Axis CAM & Conceptual Modal CAE (`2026-12-28-deliver-wave4-class-a-surfacing-and-verticals`, `2026-12-28-deliver-wave4-mbd-pmi-and-large-scale-interfaces`, `#421`, `#423`, `#425`, `#422`)**:
  - **Track 4A — Class-A G2/G3 Variational Fairing & Catmull-Clark Sub-D ↔ NURBS (`#423`, `9ab47af3`)**: Pure-Rust variational NURBS curve/surface fairing (`fairing/{curve.rs,surface.rs}`) under `C0`/`G1`/`G2` boundary locks and `delta_max`, quantitative G1/G2/G3 surface continuity matching (`fairing/continuity.rs`, `observe.surface_continuity`), and Catmull-Clark Sub-D ↔ NURBS watertight validated B-Rep solids (`subd/{catmull_clark.rs,to_nurbs.rs,from_nurbs.rs}`), wired through `cadio-design::surfacing` and `.cadio` replay.
  - **Track 4B — Mold & Castings + `Sketch3D` Piping / Wire Routing (`#421`, `839c5884`)**: Pull-direction draft/undercut analysis, parting-line/surface construction, isotropic/anisotropic shrinkage scaling, and `general_fuse` core/cavity mold-block splitting with closed-form volume conservation (`mold/{draft_analysis.rs,parting.rs,shrinkage.rs,split.rs}`); plus `Sketch3D`-driven piping and multi-conductor wire harnesses with strict `min_bend_radius` refusal, `Elbow`/`Tee`/`Flange` fittings, deterministic bundle diameter packing, `observe.routing_bom`, and clash/bend verification (`routing/{pipe.rs,fittings.rs,harness.rs,verify.rs}`).
  - **Track 4C — Semantic ISO/ASME/GB MBD/PMI, AP242 Round-Trip & 2D Drawing Import (`#422`, `2d8c1b43`)**: Live B-Rep semantic PMI validation and 2D view projection across all 8 GD&T characteristics with `MMC`/`LMC` modifiers and ordered datum frames (`pmi/{validate.rs,project.rs}`), SVG/PDF/DXF sheet PMI rendering, lossless STEP AP242 semantic PMI round-trip (`step/pmi_ap242.rs`), and DXF R12/R2010 + SVG 1.1 2D drawing import into `DrawingSheet` with explicit `DrawingImportReport` unmapped-entity provenance diagnostics (`drawing_import/{dxf_sheet.rs,svg_sheet.rs}`; `.dwg` refused upfront).
  - **Track 4D — Out-of-Core 10k+ Streaming/LOD, Multi-Axis CAM & Conceptual Modal CAE (`#425`, `b8e0c21c`)**: Pure-safe-Rust (zero `unsafe`, zero `mmap`, zero new `cadio-viewer` deps) content-addressed disk mesh caching with deterministic LRU resident RAM (`<= 25%` eager expansion on 10,000 occurrences) and `StreamingBvh` 6-plane frustum/LOD culling with bit-identical BOM/world-AABB parity (`cadio-viewer/src/streaming/`); exact B-Rep gouge-checked 2.5D/3-axis ball-end/indexed `3+2` 5-axis CAM toolpaths with closed-form scallop verification and byte-identical ISO 6983 RS-274 G-code export (`cam/`, `gcode/rs274.rs`); and pure-Rust TET4/TET10 conceptual modal CAE (`fea/modal/`, `<= 3%` Euler-Bernoulli cantilever 1st bending mode, `early_warning_only: true`, `observe.modal_estimate`).
- **Wave 3D 110-Case Dirty-STEP Corpus, Basis Curves/Units, Check → Clean Healing & Curved Imported-Body Fillets (`2026-12-26-deliver-wave3-step-corpus-and-windows`, `#420`, `5bc78aac`)**: Closed STEP `TRIMMED_CURVE` (parameter/point bounds across edges, pcurves, and revolution/extrusion generators), `COMPOSITE_CURVE`, `SURFACE_CURVE` + paired `PCURVE`s, `OFFSET_CURVE_3D`, and `CONVERSION_BASED_UNIT` length/angle scaling (`step/{basis_curves.rs,basis_curves_bounds.rs,units.rs}`, `nurbs_ops/curve_ops.rs`, `surface_eval/domain.rs`); integrated structured pre/post `HealDefectCounts` and `PCURVE` diagnosis/regeneration (`heal/pcurve_repair.rs`) into `HealOptions::industrial()`; closed secondary edge fillets on curved imported STEP fixtures (`blend/{imported_fillet.rs,end_caps.rs}`, `fixtures/exchange/bored-bspline-cap.step` preserving the Ø6 internal bore loop and `fixtures/exchange/single_solid.step`, verified to `<= 1.4e-7` relative volume against live Open CASCADE 7.9 readback); and landed a clean-provenance deterministic **110-case dirty-STEP regression corpus** across 10 defect/entity categories (`step_corpus_bench --dirty-out`, `110/110` evaluated, `0` panics, `27/27` `step_interop_corpus` with live Open CASCADE 7.9 readback).
- **Wave 3A–3C Scale, Coupled Constraints & Constrained 3D Sketch (`2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch`, `#414`, `#415`, `#416`)**: Shipped the quantified TNP survival benchmark (`cadio-kernel/src/tnp_bench.rs`, `>= 25` mutation scenarios, `silent_wrong_jumps == 0`, explicit ambiguity/deletion refusals) alongside shared `DefinitionId` GPU instancing, LOD, virtualized tree, incremental dirty-dependency rebuild cache, and 500–2,000+ mid-scale assembly benchmarks (`#414`, `a3c18bc`); added coupled multi-loop primal-dual active-set assembly solving for `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle` mates, `flexible: bool` sub-assembly pose propagation, and pure-Rust Jacobian SVD `OverConstraintReport` diagnostics (`constraint/{svd.rs,assembly3_advanced.rs}`, `kinematics/{coupled_solver.rs,flexible.rs,over_constraint.rs}`, `observe.assembly_constraints`, `#415`, `e3d4427`); and shipped pure-Rust `SketchSystem3` constrained 3D Sketch (`Line3D`/`Arc3D`/`Spline3D`, 10 3D constraints with exact 2-row collinearity Jacobians, `sketch3d_wire.rs` direct sweep/hollow-tube/spatial-weldment spine lowering, lossless `cadio-design::sketch3d` DSL lifting, six typed commands, and 3D viewport overlay, `#416`, `bf5e73a`).
- **Wave 2B Unified Booleans, Blends & Hotspot Modularity (`2026-12-25-deliver-wave2-unified-boolean-and-blends`, `#401`, `#406`, `#410`, `#411`)**: Decomposed `classify.rs`, `interference/mod.rs`, `fuse/assemble.rs`, and `contact.rs` into `< 660`-line submodules (`R5`, `#401`, `1c2893d`); completed M3 legacy Boolean retirement (`#143`, `#406`, `b5bb720` — deleted `zone.rs`, confirmed `assemble.rs` absent, streamlined `boolean/` and `solid_boolean.rs` into thin admission/merge facades routing 100% of solid Booleans through `fuse`); upgraded `fuse::multi::general_fuse_many` to simultaneous N-body cellular decomposition (`fuse/nbody/`) and added dual-BVH NURBS–NURBS SSI (`ssi/nurbs_pair/`) + general UV-space spline face trimming (`face_split/nurbs_trim.rs`, `#410`, `f2535f2`); and decomposed/generalized rolling-ball face-to-face blends (`blend/face_pair/`), mixed-valence `N >= 3` vertex setbacks (`blend/setback/`), and continuous 3D RMF `SweepLaw` twist/scale modulation (`loft/laws.rs`, `cadio-model::commands::sweep_law`, `cadio-design`, `cadio-app`, `#411`, `93599a2`).
- **3-Wave Cellular Boolean Hardening (`harden-cellular-booleans`, `#385–#387`)**: Generalized chained Booleans on periodic cylindrical bands (unifying double-coped tubular members into a single continuous solid), added `CurveDef::CylinderSeam` pcurve parameterization, partial blend-domain handling, eccentric revolved frustum cuts, non-manifold vertex-pinch refusal, seam-aligned externally tangent cylinder unions, and lifted the obsolete blind-pocket refusal in `boolean.rs` in favor of cellular removal.
- **Surfacing, Blends, HLR & Primitives (`#268–#278`, `#361`)**: Added 2D NURBS surface fitting and V-concatenation, `Torus`/`Offset`/`Nurbs` direct modeling, conic blend continuity and multi-edge overflow handling, dissimilar-profile and guide-curve lofts, general curved HLR silhouettes, curved shell hardening, axis-touching solid revolves, and hollow `torus_tube` / `sweep_hollow_tube` B-Rep primitives.
- **Fabrication, Weldments & Assembly Analysis (`#348`, `#362`, `#370`, `#371`, `#374`, `#383`)**: Shipped structural weldment operators (6 standard profiles, miter/butt trims, curved saddle coping, cut-list measurement), 3D-printing overhang/clearance & CNC machinability DFM analysis, pure-Rust closed-loop assembly kinematics, accelerated assembly connectivity/floating-body detection, and cached body mass integrals.
- **STEP & Sketch Closures (`#327`, `#332`, `#337`)**: Fixed spherical trim preservation and `bored-bspline-cap.step` boolean re-export winding (verified against independent Open CASCADE readback) and upgraded `SketchSystem2` to route coupled `doc.dimension` constraints.

### Remaining Kernel Focus (`R1`–`R5`)

*(Note: `openspec/changes/deliver-precise-kernel/` remains in-tree as the historical K0–K3 origin tracker referenced by source doc comments; ongoing kernel sequencing follows `M3`–`M5` and `R1`–`R5` below.)*

1. **R1 — N-Body Simultaneous Cellular Partition & Legacy Boolean Retirement (`M3` closure) — Landed (`#406`, `#410`, `2026-12-25-deliver-wave2-unified-boolean-and-blends`)**: Completed `#143` M3 retirement (`zone.rs` and `assemble.rs` removed; 100% of solid Booleans routed through `fuse`), upgraded `general_fuse_many` to simultaneous N-body cellular decomposition (`fuse/nbody/`), and closed regular watertight NURBS–NURBS boolean trimming (`ssi/nurbs_pair/`, `face_split/nurbs_trim.rs`). Singular tangent-surface overlap Booleans remain explicitly out of closure and refused by name.
2. **R2 — General Local Operators (`M4` remaining) — Wave 2B Slice Landed (`#411`, `2026-12-25-deliver-wave2-unified-boolean-and-blends`)**: General rolling-ball **face-to-face blends** (`blend/face_pair/`), mixed-valence `N >= 3` **vertex setbacks** (`blend/setback/`), and continuous 3D RMF sweep **twist and scale laws** (`loft/laws.rs`) have landed; remaining `R2` work is self-intersecting 3D offset recovery and ongoing independent intent evaluation in [Blend Lab](product/blend-lab.md) (`evaluate-blend-intent`).
3. **R3 — Industrial Dirty-STEP Corpus & Secondary-Edit Closure (`M5` slice) — Wave 3D & 4C Landed (`#420` `5bc78aac`, `#422` `2d8c1b43`)**: Shipped the clean-provenance **110-case dirty-STEP regression corpus** across 10 defect/entity categories (`0` panics, `27/27` `step_interop_corpus` with live Open CASCADE 7.9 readback), closed `TRIMMED_CURVE`/`COMPOSITE_CURVE`/`SURFACE_CURVE`/`OFFSET_CURVE_3D` basis curves and `CONVERSION_BASED_UNIT` scaling (`step/{basis_curves.rs,basis_curves_bounds.rs,units.rs}`), added structured pre/post `HealDefectCounts` + `PCURVE` repair (`heal/pcurve_repair.rs`), closed secondary edge fillets on `bored-bspline-cap.step` (preserving the Ø6 internal bore loop) and `single_solid.step` (`blend/imported_fillet.rs`), and landed lossless STEP AP242 semantic PMI round-tripping across all 8 GD&T characteristics + `MMC`/`LMC` + datum frames (`step/pmi_ap242.rs`, `2026-12-28-deliver-wave4-mbd-pmi-and-large-scale-interfaces`). Out-of-closure conic curves (such as `HYPERBOLA`), macroscopically open dirty shells, native DWG/RVT/IFC formats, and scaling dirty-STEP healing beyond 110 cases toward 1,000s of third-party fixtures remain explicitly refused or tracked as future Stage 3 work.
4. **R4 — Multi-Loop Assembly Solver, 3D Sketch & TNP Survival Quantification — Landed (`#414`, `#415`, `#416`, `2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch`)**: Quantified TNP survival benchmark (`tnp_bench.rs`, `>= 25` mutation scenarios, `silent_wrong_jumps == 0`, explicit ambiguity/deletion refusals), coupled multi-loop active-set `Gear`/`RackAndPinion`/`CamFollower`/`LimitDistance`/`LimitAngle` solver with `flexible: true` sub-assemblies and pure-Rust Jacobian SVD `OverConstraintReport` diagnostics (`constraint/{svd.rs,assembly3_advanced.rs}`, `kinematics/{coupled_solver.rs,flexible.rs,over_constraint.rs}`), and constrained 3D Sketch (`SketchSystem3` + `sketch3d_wire.rs` feeding sweeps, hollow tubes, and spatial weldments) have landed. Dynamic time-domain rigid-body physics/friction integration and arbitrary 3D curves constrained onto general trimmed NURBS surfaces remain explicitly out of closure and refused by name.
5. **R5 — Kernel Modularity & Source-Size Ratchet Health — Step 1 Landed (`#401`, `1c2893d`; plus `#406`, `#411`)**: Decomposed `classify.rs`, `interference/mod.rs`, `fuse/assemble.rs`, and `contact.rs` into `< 660`-line submodules (alongside `boolean/`, `blend/face_pair/`, and `blend/setback/`). Continue maintaining the `1,500`-line source-size ratchet before growing remaining near-limit files (`face_split/nurbs_trim.rs` at 1,477 lines, `loft.rs` at 1,410, `selector.rs` at 1,409, `blend/stitch.rs` at 1,404, and `surface_eval.rs` at 1,402).

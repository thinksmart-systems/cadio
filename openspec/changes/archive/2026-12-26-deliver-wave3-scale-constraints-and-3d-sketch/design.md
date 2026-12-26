# Design: Wave 3A–3C — Mid-Scale Assembly Performance, Quantified TNP Survival, Coupled Mechanical Constraints, and Constrained 3D Sketch

## Context

See `proposal.md` for motivation and scope. Wave 3A–3C builds directly on `origin/main` (`93599a2`) while preserving all `docs/architecture.md` boundaries:
- Crate DAG: `cadio-app -> {cadio-design, cadio-viewer, cadio-exchange, cadio-kernel, cadio-model}` (zero windowing/GPU crates outside `cadio-app`, verified by `just arch-check` and `just ui-layering`).
- K0 determinism: `BTreeMap`/`BTreeSet` only in crate `src/` (`just deterministic-collections`), sequential `EntityId` / `Builder` allocation, bit-identical repeat evaluation.
- Pure safe Rust (`unsafe_code = "deny"`), core `wasm32-unknown-unknown --no-default-features` compatibility (`just wasm-check` on `cadio-model`, `cadio-kernel`, `cadio-design`), and the `<= 1,500`-line source-size ratchet (`just source-size`).
- Consolidated `cadio-app` integration suites (`just test-layout`: only the 6 domain suites `agent`, `benchmarks`, `dsl`, `gpu_display`, `modeling`, `ui_ux`).

### Observed Baseline Seams & Source-Size Hotspots (`93599a2`)

| File | Current Lines | Relevance / Guardrail |
| --- | ---: | --- |
| `crates/cadio-model/src/document.rs` | 1,478 | HOT (`<= 1,500`): keep additive wiring <= 10 lines; place new schemas in dedicated files |
| `crates/cadio-app/src/shell_nsh/state.rs` | 1,457 | HOT: place virtualized tree state in `shell_nsh/state/tree_virtual.rs` |
| `crates/cadio-app/src/session/display.rs` | 1,437 | HOT: place definition mesh/LOD sharing in `session/display_instancing.rs` |
| `crates/cadio-app/src/shell_nsh/viewport.rs` | 1,411 | HOT: place instanced draw/3D sketch overlay hooks in submodules |
| `crates/cadio-kernel/src/loft.rs` | 1,410 | HOT: place 3D sketch wire-to-sweep adapter in `cadio-kernel/src/sketch3d_wire.rs` |
| `crates/cadio-kernel/src/selector.rs` | 1,409 | HOT: place TNP benchmark harness in `cadio-kernel/src/tnp_bench.rs` |
| `crates/cadio-app/src/gpu/render.rs` | 1,357 | HOT: place instanced pipeline & draw dispatch in `gpu/instanced.rs` |
| `crates/cadio-kernel/src/kinematics/closed_loop.rs` | 1,329 | HOT: place coupled multi-loop & SVD diagnostics in `kinematics/{coupled_solver.rs,over_constraint.rs,flexible.rs}` |
| `crates/cadio-kernel/src/constraint/sketch2.rs` | 1,220 | Sibling reference for `constraint/sketch3.rs` (must not grow past 1,500) |
| `crates/cadio-model/src/sketch.rs` | 1,120 | Sibling reference for `cadio-model/src/sketch3d.rs` |
| `crates/cadio-kernel/src/constraint/assembly3.rs` | 1,097 | Keep existing 8 spatial constraints intact; place gear/rack/cam/limit rows in `assembly3_advanced.rs` |
| `crates/cadio-app/src/session/brep_scope.rs` | 1,089 | Already records `RebindRecord`, `RebindMethod::{DirectIdentity, Lineage, SignatureFallback, Unresolved}`, and `CellTracker` lineage |
| `crates/cadio-viewer/src/frame.rs` | 1,071 | Place `DefinitionId`, `LodTier`, `InstancedScene`, and `InstanceRecord` in `cadio-viewer/src/instancing.rs` |
| `crates/cadio-model/src/mate.rs` | 1,011 | Keep existing `MateKind` variants intact; place new payloads/validation in `mate_advanced.rs` |

Note also that `crates/cadio-app/src/gpu/pathtrace_instancing.rs` (808 lines) already demonstrates GPU instancing patterns for Studio RT; Track 3A brings first-class shared `DefinitionId` instancing and LOD tiers to the interactive raster/picking viewport and `cadio-viewer`.

## Parallel Non-Overlapping Module Ownership

Tracks 3A, 3B, and 3C (plus sibling Change 2 Tracks 3D and 3E) own strictly disjoint directories and primary files so up to 4–5 workers can run safely in parallel on separate worktrees without merge collisions:

| Track | Owned New / Primary Modules (Exclusive Ownership) | Minimal Shared Wiring Hooks (Additive, <= 15 lines each) | Consolidated Test / Benchmark Targets |
| --- | --- | --- | --- |
| **3A: Mid-Scale Assembly & TNP Gate** | `crates/cadio-viewer/src/instancing.rs`, `crates/cadio-app/src/gpu/{instanced.rs,instanced.wgsl}`, `crates/cadio-app/src/session/{display_instancing.rs,rebuild_cache.rs}`, `crates/cadio-app/src/shell_nsh/state/tree_virtual.rs`, `crates/cadio-kernel/src/tnp_bench.rs` | `cadio-viewer/src/lib.rs`, `cadio-kernel/src/lib.rs`, `cadio-app/src/gpu/{mod.rs,render.rs}`, `cadio-app/src/session/{mod.rs,document.rs}`, `cadio-app/src/shell_nsh/state.rs` | `crates/cadio-kernel/tests/tnp_survival.rs`, `crates/cadio-app/tests/benchmarks/{mid_scale_assembly.rs,tnp_survival.rs}`, `crates/cadio-app/tests/gpu_display/instancing_lod.rs` |
| **3B: Coupled Constraints & Over-Constraint Diagnostics** | `crates/cadio-model/src/mate_advanced.rs`, `crates/cadio-kernel/src/constraint/{assembly3_advanced.rs,svd.rs}`, `crates/cadio-kernel/src/kinematics/{coupled_solver.rs,over_constraint.rs,flexible.rs}`, `crates/cadio-design/src/{assembly_advanced.rs,eval/assembly_advanced_methods.rs,lift/assembly_advanced.rs}`, `crates/cadio-app/src/session/{mate_solver/coupled.rs,builtin/assembly_constraints.rs}` | `cadio-model/src/{lib.rs,mate.rs,occurrence.rs,commands/assembly.rs}`, `cadio-kernel/src/{constraint/mod.rs,kinematics.rs}`, `cadio-design/src/{lib.rs,assembly.rs,eval/assembly_methods.rs,lift.rs}`, `cadio-app/src/session/{mate_solver.rs,builtin.rs}` | `crates/cadio-kernel/tests/coupled_kinematics.rs`, `crates/cadio-design/tests/assembly_constraints.rs`, `crates/cadio-app/tests/modeling/coupled_assembly_mates.rs`, `crates/cadio-app/tests/dsl/coupled_mates.rs` |
| **3C: Constrained 3D Sketch** | `crates/cadio-model/src/{sketch3d.rs,commands/sketch3d.rs}`, `crates/cadio-kernel/src/constraint/{sketch3.rs,sketch3_rows.rs}`, `crates/cadio-kernel/src/sketch3d_wire.rs`, `crates/cadio-design/src/{sketch3d.rs,eval/sketch3d_methods.rs,lift/sketch3d.rs}`, `crates/cadio-app/src/session/{sketch3d.rs,builtin/sketch3d.rs}`, `crates/cadio-app/src/gpu/sketch3d_overlay.rs` | `cadio-model/src/{lib.rs,commands.rs}`, `crates/cadio-kernel/src/{lib.rs,constraint/mod.rs}`, `crates/cadio-design/src/{lib.rs,eval/calls.rs,lift.rs,weldment.rs}`, `crates/cadio-app/src/session/{mod.rs,builtin.rs,m4/sweep_loft.rs}`, `crates/cadio-app/src/gpu/{mod.rs,render.rs}` | `crates/cadio-kernel/tests/sketch3d.rs`, `crates/cadio-design/tests/sketch3d_dsl.rs`, `crates/cadio-app/tests/modeling/sketch3d.rs`, `crates/cadio-app/tests/dsl/sketch3d.rs`, `crates/cadio-app/tests/agent/command_contract_matrix/` |

Cross-change isolation note: Tracks 3D (`cadio-exchange/src/step/*`, `cadio-kernel/src/heal/*`, `cadio-kernel/src/blend/*`) and 3E (`cadio-app/Cargo.toml`, `cadio-app/src/agent/transport.rs`, `cadio-app/src/shell_nsh/windows.rs`, `scripts/package-windows.py`, `scripts/install.ps1`, `.github/workflows/`) touch zero primary files owned by Tracks 3A, 3B, or 3C.

## Goals / Non-Goals

**Goals:**
- Verify 500–2,000+ occurrence assemblies with shared `DefinitionId` GPU instancing, screen-size LOD bucketing, virtualized tree windowing, incremental dirty-dependency rebuild caching, and exact BOM/bounds/clash parity.
- Quantify TNP survival across systematic upstream topology mutations with explicit survival gates and zero silent reference jumps.
- Solve coupled multi-loop mechanisms with `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, `LimitAngle`, flexible sub-assemblies, and Jacobian SVD `OverConstraintReport` diagnostics.
- Deliver first-class constrained 3D Sketch (`Line3D`, `Arc3D`, `Spline3D`) solved by pure-Rust `SketchSystem3` and consumed directly by sweeps, hollow tubes, and spatial weldments with full `.cadio`, Rust DSL, `lift_document`, and typed command parity.

**Non-Goals:**
- Do not build out-of-core disk streaming or 10k–100k+ external database caching (Stage 3).
- Do not add dynamic rigid-body physics/inertia time integration or friction contact simulation.
- Do not claim arbitrary 3D curves constrained onto general trimmed NURBS faces in `Sketch3D` (3D planes `OnPlane` and analytic/NURBS `Spline3D` space curves are in scope; general surface-geodesic sketch constraints refuse explicitly).
- Do not relax `BRepScope` ambiguity refusal or `validate()` invariants to inflate TNP survival scores.

## Key Design Decisions

### 1. Track 3A — Mid-Scale Assembly Benchmark Tier & Quantified TNP Survival Gate

- **Shared `DefinitionId` Mesh Instancing & Screen-Size LOD (`cadio-viewer::instancing`, `cadio-app/src/gpu/instanced.rs`)**:
  - Define a host-neutral `DefinitionId(String)` (the canonical definition feature ID) and `LodTier::{Coarse, Medium, Fine}` in `cadio-viewer/src/instancing.rs`.
  - Split display preparation into:
    1. **Definition Mesh Bank**: Keyed by `(DefinitionId, LodTier)` in a deterministic `BTreeMap`, holding local-space face vertices, edge vertices, face/edge owner IDs, and local AABB. Each unique part definition is tessellated once per active LOD tier, regardless of whether 1 or 2,000 occurrences instantiate it.
    2. **Instance Table (`InstanceRecord`)**: Compact GPU-ready per-occurrence struct (`model_mat: [[f32; 4]; 4]`, `normal_mat: [[f32; 4]; 3]`, `occurrence_id: u32`, `emphasis_flags: u32`, `color_tint: [f32; 4]`) uploaded as a storage/instance buffer (`instanced.wgsl`).
  - **Screen-Size LOD Selection**: For each occurrence's transformed local AABB projected through `CameraState` and `Viewport`, compute screen-space pixel diameter $d_{\text{px}}$:
    - $d_{\text{px}} < 24\text{ px} \implies \text{LodTier::Coarse}$ (16 chords/circle)
    - $24\text{ px} \le d_{\text{px}} < 120\text{ px} \implies \text{LodTier::Medium}$ (48 chords/circle)
    - $d_{\text{px}} \ge 120\text{ px} \implies \text{LodTier::Fine}$ (projection-driven chords, matching existing close-up curve smoothness)
  - Preserve per-pixel GPU identity picking: the ID pass writes `(occurrence_id, local_face_owner)` so picking any of 2,000 instanced fasteners identifies the exact occurrence and face identically to non-instanced rendering.
  - **Quantitative GPU Memory Reduction Gate**: On a 1,000-occurrence assembly reusing `<= 25` unique definitions, shared instanced vertex buffer bytes MUST be `<= 15%` (`>= 6.5x` reduction) of uninstanced per-occurrence vertex expansion, while world bounding boxes, face ID picks, and BOM counts remain identical.

- **Virtualized Assembly Tree State (`cadio-app/src/shell_nsh/state/tree_virtual.rs`)**:
  - Store the assembly hierarchy in a flat deterministic pre-order index (`Vec<TreeNodeMeta>`) with cached `expanded: BTreeSet<String>` and subtree visible-row counts (`visible_subtree_len: usize`).
  - Provide `visible_window(scroll_row: usize, viewport_rows: usize) -> Vec<VisibleTreeRow>` operating in $O(\text{viewport\_rows} + \log N)$ (or bounded indexed slice over flattened visible row offsets updated incrementally on expand/collapse) so a 2,000-occurrence assembly tree renders at most `viewport_rows + overscan` rows per frame instead of allocating 2,000 UI nodes.

- **Incremental Dirty-Dependency Rebuild Cache (`cadio-app/src/session/rebuild_cache.rs`)**:
  - Maintain a deterministic dependency DAG (`BTreeMap<NodeKey, BTreeSet<NodeKey>>`) linking `! param` names -> feature/definition IDs -> child occurrences & mate groups -> derived BOM / world bounds / display entries.
  - Key each cached `Body` evaluation by a deterministic `EvalKey` hash (kernel version + feature command JSON + bound parameter values + upstream consumed body keys).
  - On `doc.set_params` or single-definition edit: compute the transitive dirty closure via deterministic BFS, re-evaluate strictly those dirty nodes, and reuse unchanged definition `Body` values and local display meshes verbatim.
  - Expose `RebuildStats { evaluated_definitions, cached_definitions, evaluated_occurrences, cached_occurrences, rebuild_ms }` for instrumentation and tests.
  - **Invariant**: Every cached rebuild MUST produce exact bit-identical `observe.bom`, world AABB bounds, and clash/interference verdicts as a cold full-document replay. Any cache key corruption or missing upstream dependency falls back safely to full evaluation (`Build Cache` definition in `CONTEXT.md`).

- **500–2,000+ Occurrence Mid-Scale Assembly Benchmark Suite (`crates/cadio-app/tests/benchmarks/mid_scale_assembly.rs`)**:
  - Deterministic parametric assembly generator (e.g., modular industrial conveyor / rack frame with fasteners, brackets, rails, rollers, and sensor sub-assemblies) evaluated at **500 occurrences** (CI gate tier) and **2,000 occurrences** (scale verification tier), measuring:
    - Cold build time,
    - Single-parameter incremental edit speedup (`>= 3.0x` fewer definitions evaluated and measurably faster wall-clock rebuild when mutating 1 of `>= 15` definitions),
    - Instanced vs. uninstanced GPU vertex memory ratio (`<= 0.15`),
    - Virtualized tree window row count (`<= viewport_rows + 8` for 2,000 rows),
    - Exact parity of `observe.bom`, world bounds, and pairwise interference counts between incremental and clean-replay evaluations.

- **Quantified TNP Survival Benchmark (`cadio-kernel/src/tnp_bench.rs` + `crates/cadio-app/tests/benchmarks/tnp_survival.rs`)**:
  - Define a deterministic suite of **>= 25 parameterized B-Rep mutation scenarios** spanning five mutation families:
    1. **Upstream face splits** (imprinting a groove/slot/rib across a referenced face),
    2. **Coplanar face merges** (removing a step or uniting a flush boss),
    3. **Hole insertions** (drilling through or blind holes intersecting or adjacent to referenced faces/edges),
    4. **Parameter resizes** (scaling plate thickness, pocket depth, boss radius, and fillet radii without changing topology kind),
    5. **Boolean cuts & chained edits** (cutting a corner notch or intersecting bore after downstream fillets/sketches/anchors were bound).
  - Include explicit **negative-control ambiguity cases** (e.g., splitting a referenced face symmetrically into two geometrically equidistant twin faces with identical area/normal/centroid-offset, or deleting a referenced face completely via a full-width cut).
  - Measure per-family and overall `TnpSurvivalReport { total_cases, survived_exact, survived_lineage, survived_signature, refused_ambiguous, refused_deleted, silent_wrong_jumps }`.
  - **Hard Gates**:
    - `silent_wrong_jumps == 0` (ZERO tolerance for silently binding to the wrong face/edge).
    - Positive-case survival rate `>= 90%` across the benchmark suite (`100%` on parameter resizes and non-destructive hole insertions).
    - Negative-control deletion/symmetry cases MUST return explicit `RebindMethod::Unresolved` / `CommandError::Refused` diagnostics naming the lost/ambiguous entity.

### 2. Track 3B — Coupled Multi-Loop, Gear/Cam/Contact Assembly Constraints & Over-Constraint Diagnostics

- **Additive Neutral Schema (`cadio-model/src/mate_advanced.rs`)**:
  - Extend `MateKind` (preserving every existing variant verbatim) with:
    - `Gear { ratio: f64, reverse: bool }` (couples rotation angle $\theta_b - \theta_{b0} = s \cdot \text{ratio} \cdot (\theta_a - \theta_{a0})$ about paired anchor normals, where $s = -1$ for external meshing when `reverse: true` and $+1$ for internal/belt pairing; refuses `ratio == 0.0` or non-finite).
    - `RackAndPinion { pitch_radius: f64, reverse: bool }` (couples linear slide $\Delta d_{\text{rack}} = s \cdot r_p \cdot \Delta \theta_{\text{pinion}}$ along the rack anchor normal vs. pinion rotation about its anchor normal; refuses `pitch_radius <= 0.0`).
    - `CamFollower { profile: CamProfile, follower_radius: f64, contact_sense: f64 }` where `CamProfile` is a closed 2D planar curve loop (analytic `Circle`, `Ellipse`, `Profile` line/arc loop, or closed `NurbsCurve` in the cam body's local anchor plane); enforces signed point-to-profile distance equals `follower_radius` with normal tangency.
    - `LimitDistance { min: f64, max: f64 }` (inequality contact constraint $d_{\min} \le (p_b - p_a)\cdot n_a \le d_{\max}$; refuses `min > max` or non-finite).
    - `LimitAngle { min_deg: f64, max_deg: f64 }` (inequality angular bound $\theta_{\min} \le \theta(a, b) \le \theta_{\max}$ about shared axis; refuses `min_deg > max_deg` or out-of-range angles).
  - Add `#[serde(default)] pub flexible: bool` on occurrence / sub-assembly specs (`cadio-model/src/occurrence.rs`) so sub-assemblies default to rigid (`false`, 100% backward-compatible) and when `flexible: true` expose their internal unconstrained sub-assembly mates to the parent coupled assembly solver.

- **Coupled Multi-Loop Nonlinear Solver & Active-Set Bounds (`cadio-kernel/src/kinematics/coupled_solver.rs`, `constraint/assembly3_advanced.rs`)**:
  - Formulate all rigid bodies (including promoted internal bodies of `flexible: true` sub-assemblies) in a single coupled state vector on $\text{SE}(3)^M$ (`AssemblyState`) with 6 local tangent variables $(\delta t_i, \delta \omega_i) \in \mathbb{R}^6$ per free body.
  - Append exact analytical (and verified central-difference cross-checked) Jacobian rows for `Gear`, `RackAndPinion`, and `CamFollower` (solving closest point on `CamProfile` via Newton projection with exact curve tangent/normal derivatives).
  - Handle inequality bounds (`LimitDistance`, `LimitAngle`) via a deterministic **primal-dual active-set** outer loop around the damped Levenberg-Marquardt inner solver:
    - Inactive bounds ($d_{\min} < d < d_{\max}$) contribute zero rows and preserve mechanism DOF.
    - Violated bounds ($d < d_{\min}$ or $d > d_{\max}$) activate as equality rows clamping the boundary; dual multiplier signs ($\lambda$) release bounds cleanly when motion pulls back inside the feasible range.
  - Convergence tolerance `<= 1e-9` mm/rad; deterministic iteration cap with explicit `ConvergenceFailed` / `Inconsistent` status on unsatisfiable loops.

- **Pure-Rust Jacobian SVD Rank/Nullspace & `OverConstraintReport` (`cadio-kernel/src/constraint/svd.rs`, `kinematics/over_constraint.rs`)**:
  - Implement deterministic pure-Rust Jacobi/Golub-Kahan thin SVD ($J = U \Sigma V^T$) in `cadio-kernel/src/constraint/svd.rs` (zero external BLAS/LAPACK deps, `wasm32`-clean, deterministic pivot ordering).
  - Compute numerical rank $r = |\{i : \sigma_i > \tau \cdot \sigma_{\max}\}|$ ($\tau = 10^{-8} \max(m, n)$), remaining mechanism DOF $= n_{\text{free}} - r$, and nullspace basis $V_{\text{null}}$.
  - Map every Jacobian row back to its originating `mate_id: String`:
    - **Redundant mates**: row lies in the span of earlier independent rows **and** residual $\|r_k\| \le \text{tol}$ at the converged pose (consistent over-constraint).
    - **Conflicting mates**: residual $\|r\| > \text{tol}$ at minimum-norm solution; isolate the minimal unsatisfiable conflict set by inspecting left singular vectors $u_j$ corresponding to near-zero singular values ($\sigma_j \le \tau \sigma_{\max}$) whose projection onto residual $|u_j^T r|$ is nonzero, returning exact `conflicting_mate_ids: Vec<String>` with per-mate residual magnitudes.
  - Return structured `OverConstraintReport { status, total_dof, jacobian_rank, singular_values_summary, redundant_mates: Vec<MateDiagnostic>, conflicting_mates: Vec<MateDiagnostic>, active_limits: Vec<ActiveLimitDiagnostic>, part_dofs }` through both `cadio-kernel` and read-only `observe.assembly_constraints`.

### 3. Track 3C — Constrained 3D Sketch (`cadio-model` + `cadio-kernel` + `cadio-design` + `cadio-app`)

- **Neutral 3D Sketch Model (`cadio-model/src/sketch3d.rs`)**:
  - `Sketch3D`: holds `points: BTreeMap<Sketch3DPointId, Point3>`, `entities: BTreeMap<Sketch3DEntityId, Sketch3DEntity>`, `constraints: Vec<Sketch3DConstraint>`, and last-solved diagnostic metadata.
  - `Sketch3DEntity`:
    - `Line3D { start: Sketch3DPointId, end: Sketch3DPointId }`
    - `Arc3D { start: Sketch3DPointId, mid: Sketch3DPointId, end: Sketch3DPointId }` (three non-collinear 3D points uniquely defining a circular arc plane, center, radius, and sweep angle without quaternion ambiguity; collinear endpoints refuse cleanly)
    - `Spline3D { control_points: Vec<Sketch3DPointId>, degree: usize, closed: bool }` (evaluates to exact `CurveDef::Nurbs` with clamped uniform/chord-length knot vector).
  - `Sketch3DConstraint` (all 10 required constraint kinds):
    - `Fixed { point, target: Point3 }`
    - `Coincident { a: Sketch3DPointId, b: Sketch3DPointId }`
    - `AlongAxis { line: Sketch3DEntityId, axis: Axis3D }` (`X`, `Y`, `Z`, or arbitrary unit direction `Vector3`)
    - `Distance { a: Sketch3DPointId, b: Sketch3DPointId, value: f64 }`
    - `Parallel { a: Sketch3DEntityId, b: Sketch3DEntityId }`
    - `Perpendicular { a: Sketch3DEntityId, b: Sketch3DEntityId }`
    - `Tangent { a: Sketch3DEntityId, b: Sketch3DEntityId, at: Sketch3DPointId }` (works across `Line3D`–`Arc3D`, `Arc3D`–`Arc3D`, and `Line3D`/`Arc3D`–`Spline3D` endpoint tangents)
    - `EqualLength { a: Sketch3DEntityId, b: Sketch3DEntityId }`
    - `OnPlane { point: Sketch3DPointId, plane: Plane }`
    - `Angle { a: Sketch3DEntityId, b: Sketch3DEntityId, degrees: f64 }`

- **Pure-Rust `SketchSystem3` Solver (`cadio-kernel/src/constraint/{sketch3.rs,sketch3_rows.rs}`)**:
  - State vector: $3 P$ Euclidean coordinates for $P$ 3D points (so `Line3D`, 3-point `Arc3D`, and `Spline3D` control points share one uniform differentiable parameterization without redundant angle state variables).
  - Residual & analytical Jacobian rows in `sketch3_rows.rs`:
    - `Fixed`: 3 rows ($p - p_{\text{target}} = 0$).
    - `Coincident`: 3 rows ($p_a - p_b = 0$).
    - `AlongAxis`: 2 rows (projections of $d = p_2 - p_1$ onto two orthonormal vectors $u, v \perp \hat{a}$).
    - `Distance`: 1 row ($\|p_b - p_a\| - L = 0$, refusing $L \le 0$).
    - `Parallel`: 2 rows (projections of $\hat{d}_a \times \hat{d}_b$ onto an orthonormal basis of $\hat{d}_a^\perp$, avoiding the 3-row rank-2 false over-constraint trap of naive cross products!).
    - `Perpendicular`: 1 row ($d_a \cdot d_b = 0$).
    - `Tangent`: 2 rows (collinearity of unit endpoint tangent vectors at the shared join point $t_a \times t_b$ projected onto 2 independent axes).
    - `EqualLength`: 1 row ($\text{len}(a) - \text{len}(b) = 0$ for lines and circular arcs).
    - `OnPlane`: 1 row ($(p - o_{\text{plane}}) \cdot \hat{n}_{\text{plane}} = 0$).
    - `Angle`: 1 row ($\hat{d}_a \cdot \hat{d}_b - \cos\theta = 0$ for $\theta \in (0^\circ, 180^\circ)$).
  - Solve via shared damped Levenberg-Marquardt (`constraint/solver.rs`) and classify rank, remaining DOF, redundant constraint indices, and conflicting constraint indices via QR/SVD rank diagnostics (`SolveReport`).

- **Direct Sweep Spine & Weldment Frame Consumption (`cadio-kernel/src/sketch3d_wire.rs`)**:
  - Lower any solved, connected `Sketch3D` entity chain into a deterministic ordered `Vec<CurveDef>` / composite 3D `NurbsCurve` spine (checking endpoint continuity within `tol(V)` and refusing disconnected or zero-length chains with `KernelError::Degenerate`).
  - Feed `Sketch3D` directly into:
    - `doc.sweep` (`spine_sketch_3d: Some(id)`) -> `cadio_kernel::loft::sweep_along_curve`,
    - `sweep_hollow_tube` (spatial coolant/hydraulic tubing with bends),
    - `cadio-kernel::weldment` / `Weldment::build` (multi-segment 3D structural space frames with miter/butt/cope trims at spatial nodes).
  - Expose commands (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, read-only `observe.sketch_3d`) in `cadio-app/src/session/{sketch3d.rs,builtin/sketch3d.rs}`, `cadio-design/src/{sketch3d.rs,eval/sketch3d_methods.rs,lift/sketch3d.rs}`, and 3D wireframe/constraint-glyph rendering in `cadio-app/src/gpu/sketch3d_overlay.rs`.

## Risks / Trade-offs

- **[Risk] GPU instanced picking IDs could drift from CPU/non-instanced occurrence selection** -> **Mitigation:** Pack the exact visible `occurrence_index` and `local_face_owner` into the same `R32Uint`/`RG32Uint` identity attachment layout used by `gpu/render.rs`, and gate with a headless GPU pick parity test across instanced occurrences.
- **[Risk] Incremental rebuild cache could serve stale bodies when a `! param` drives an expression indirectly or across a sub-assembly link** -> **Mitigation:** Include transitive parameter symbols and linked file content digests in `EvalKey`, and enforce a full-replay parity assertion in every incremental benchmark test.
- **[Risk] Naive 3-row cross-product residuals for 3D `Parallel` or `Tangent` cause false rank-deficiency / spurious `OverConstrained` reports** -> **Mitigation:** Project 3D collinearity conditions onto a local 2D orthonormal frame perpendicular to the reference direction so every collinearity constraint contributes strictly 2 independent Jacobian rows (exact algebraic DOF count).
- **[Risk] Active-set cycling on tightly opposing `LimitDistance`/`LimitAngle` mates** -> **Mitigation:** Use deterministic Bland-style tie-breaking by sorted mate ID and cap active-set iterations with explicit `ConstraintStatus::Inconsistent` refusal naming the colliding limit mates.
- **[Risk] Growing hot files (`document.rs` 1,478, `state.rs` 1,457, `display.rs` 1,437, `loft.rs` 1,410, `selector.rs` 1,409) past `1,500` lines** -> **Mitigation:** Every track places new implementations in dedicated submodules per the ownership table above and runs `just source-size` on every commit.

## Parallel Execution & Integration Plan

1. **Track 3A**, **Track 3B**, and **Track 3C** branch independently from `main` in isolated worktrees and can proceed concurrently with zero primary-file collisions (and concurrently with Change 2 Tracks **3D** and **3E**).
2. Each track lands with unit tests, negative-control refusal tests, benchmark/parity checks, and passes the full static and build gate (`just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just spec-check`, `just clippy`, `just test-fast`, plus targeted `benchmarks`/`modeling`/`dsl`/`gpu_display`/`agent` suites).
3. After all three tracks merge to `main`, run full `just check`, `just test-ui`, `just test-dsl`, `just test-agent`, and archive `openspec/changes/deliver-wave3-scale-constraints-and-3d-sketch/`.

# Design: Wave 2A — Engineering Workbenches, Fabrication Deliverables, and Viewport Surface Diagnostics

## Context

See `proposal.md` for motivation and scope. Wave 2A extends Cadio's verified baseline across four orthogonal engineering workbenches while strictly preserving `docs/architecture.md` crate layering (`cadio-app -> {cadio-design, cadio-viewer, cadio-exchange, cadio-kernel, cadio-model}`, zero windowing/GPU crates outside `cadio-app`, pure safe Rust `unsafe_code = "deny"`, `BTreeMap`/`BTreeSet` K0 determinism, `wasm32-unknown-unknown --no-default-features` compatibility for `cadio-model`/`cadio-kernel`/`cadio-design`, and `<= 1,500` lines per `.rs` file).

Observed baseline seams that Wave 2A builds on directly:
- `crates/cadio-design/src/stdlib.rs` (390 lines) provides basic prototype helpers (`hex_bolt`, `socket_head_cap_screw`, `washer`, `ball_bearing`, `t_slot_extrusion`, `snap_cantilever`) built only from simple extrusions and revolves, without ISO metric tables, hex nuts, true helical threads, or involute gears.
- `crates/cadio-model/src/drawing.rs` (914 lines), `crates/cadio-kernel/src/hlr/sheet.rs` (1,097 lines), `crates/cadio-exchange/src/{svg,pdf,dxf}/`, and `crates/cadio-app/src/{session/drawing.rs,shell_nsh/drawing.rs}` already resolve and render orthographic, isometric, section, detail, and auxiliary views with associative dimensions and AWS/ISO weld symbols.
- `crates/cadio-kernel/src/surface_eval.rs` (1,402 lines) ALREADY implements `SurfaceEval::curvature(u, v) -> SurfaceCurvature { gaussian, mean, principal: [f64; 2] }`, and `crates/cadio-kernel/src/nurbs_ops/` provides `evaluate_curve_d2`.
- `crates/cadio-app/src/session/stress_overlay.rs` (94 lines) and `crates/cadio-app/src/gpu/stress_heatmap.rs` (142 lines) establish the exact architectural pattern for display-only viewport diagnostic overlays that key off `(generation, document_revision)` without mutating document revision or undo state.
- Hot files nearing the `1,500`-line ratchet in Wave 2A's neighborhood: `crates/cadio-kernel/src/surface_eval.rs` (1,402), `crates/cadio-app/src/session/builtin/view.rs` (1,416), `crates/cadio-app/src/session/display.rs` (1,431). All Wave 2A logic MUST land in new dedicated submodules rather than growing those files.

## Parallel Non-Overlapping Module Ownership

To allow four Wave 2A authors to execute concurrently on separate branches/worktrees without file collisions, each track owns distinct modules and directories:

| Track | Owned New / Primary Modules | Minimal Shared Registration Hooks (additive only) | Consolidated `cadio-app/tests/` Target |
| --- | --- | --- | --- |
| **2A-1: Standard Parts & Features** | `crates/cadio-kernel/src/thread/{mod.rs,profile.rs,helix.rs}`, `crates/cadio-kernel/src/gear/{mod.rs,involute.rs,helical.rs}`, `crates/cadio-design/src/standard/{mod.rs,fasteners.rs,threads.rs,gears.rs,bearings.rs,extrusions.rs}`, `crates/cadio-design/src/eval/standard_methods.rs` | `cadio-kernel/src/lib.rs`, `cadio-design/src/lib.rs`, `cadio-design/src/eval/calls.rs` | `tests/dsl/standard_parts.rs` |
| **2A-2: Sheet Metal MVP** | `crates/cadio-model/src/sheet_metal.rs`, `crates/cadio-model/src/commands/sheet_metal.rs`, `crates/cadio-kernel/src/sheet_metal/{mod.rs,flange.rs,relief.rs,unfold.rs,bend_table.rs}`, `crates/cadio-design/src/sheet_metal.rs`, `crates/cadio-exchange/src/dxf/flat_pattern.rs`, `crates/cadio-app/src/session/sheet_metal.rs`, `crates/cadio-app/src/session/builtin/sheet_metal.rs` | `cadio-model/src/{lib.rs,commands.rs}`, `cadio-kernel/src/lib.rs`, `cadio-exchange/src/dxf.rs`, `cadio-design/src/{lib.rs,export.rs}`, `cadio-app/src/session/{mod.rs,builtin.rs}` | `tests/modeling/sheet_metal.rs` |
| **2A-3: BOM Balloons & Break Views** | `crates/cadio-model/src/drawing_polish.rs` (or `drawing/{mod.rs,balloon.rs,break_view.rs}`), `crates/cadio-kernel/src/hlr/break_view.rs`, `crates/cadio-kernel/src/hlr/balloon.rs`, `crates/cadio-exchange/src/{svg,pdf,dxf}/drawing_polish.rs`, `crates/cadio-app/src/session/drawing_polish.rs` | `cadio-model/src/{drawing.rs,commands/drawing.rs}`, `cadio-kernel/src/hlr/{mod.rs,sheet.rs}`, `cadio-app/src/{session/drawing.rs,shell_nsh/drawing.rs}` | `tests/modeling/drawing_polish.rs`, `tests/ui_ux/drawing_polish.rs` |
| **2A-4: Surface Quality Diagnostics** | `crates/cadio-kernel/src/curvature_comb.rs`, `crates/cadio-app/src/session/surface_diagnostics.rs`, `crates/cadio-app/src/session/builtin/view_diagnostics.rs`, `crates/cadio-app/src/gpu/{zebra.rs,zebra.wgsl,curvature_comb.rs}`, `crates/cadio-app/src/shell_nsh/viewport/surface_diagnostics.rs` | `cadio-kernel/src/lib.rs`, `cadio-app/src/session/{mod.rs,builtin.rs}`, `cadio-app/src/gpu/{mod.rs,render.rs}`, `cadio-app/src/shell_nsh/viewport.rs` | `tests/gpu_display/surface_diagnostics.rs`, `tests/ui_ux/surface_diagnostics.rs` |

## Goals / Non-Goals

**Goals:**
- Deliver exact, closed-form-verified, K0-deterministic pure-Rust geometry and exchange outputs across all four Wave 2A tracks.
- Keep `cadio-design::standard` and `cadio-kernel::sheet_metal` 100% plugin-free and `wasm32-unknown-unknown` compatible.
- Keep viewport Zebra and Curvature Comb diagnostics strictly display-only (zero mutation of document revision, undo stack, or `.cadio` text) and grounded in exact `SurfaceEval` derivatives.

**Non-Goals:**
- Do not introduce a dynamic Wasm/native custom-feature plugin host or arbitrary third-party scripting runtime.
- Do not claim hems, jogs, lofted sheet metal bends, forming tools, or non-developable surface unfolding in the Sheet Metal MVP.
- Do not introduce proprietary DWG read/write or full GD&T PMI import.
- Do not estimate curvature combs by finite-differencing display meshes.

## Key Design Decisions

### 1. Track 2A-1 — Built-In Standard Parts (`cadio-design::standard` + `cadio-kernel::{thread,gear}`)

- **True Helical Thread Construction (`cadio_kernel::thread`)**:
  - Parameterize ISO 68-1 metric triangular thread profile (`60°` flank angle, fundamental triangle height $H = \frac{\sqrt{3}}{2} P$, crest flat $P/8$, root flat $P/4$, external minor diameter $d_1 = d - 2 \cdot \frac{5}{8} H$) with configurable `nominal_diameter_mm`, `pitch_mm`, `length_mm`, `handedness` (`Right`/`Left`), `lead_in_turns`, and `lead_out_turns`.
  - Construct the helical thread solid cleanly via exact NURBS helical sweep / rational multi-turn helical ribbon skinning over a cylindrical core with tapered lead-in/lead-out runout ramps (preventing degenerate zero-thickness knife edges where the thread terminates against the shank), yielding a single closed manifold solid passing `validate()` and watertight meshing.
  - Keep `ThreadMode::Cosmetic` explicitly separated: emits an exact cylindrical shank at nominal/pitch diameter carrying structured thread metadata (`M8×1.25`, length, class) so large fastener assemblies stay fast while allowing opt-in `ThreadMode::TrueHelical` for 3D-printed threads and close-up inspection.
- **Exact Involute Spur & Helical Gears (`cadio_kernel::gear`)**:
  - Compute exact pitch radius $r = m z / 2$, base radius $r_b = r \cos \alpha$, addendum radius $r_a = r + m(1 + x)$, dedendum radius $r_d = r - m(1.25 - x)$, and backlash-adjusted angular half-tooth width at the pitch circle $\psi_p = \frac{\pi}{2 z} + \frac{2 x \tan \alpha}{z} - \frac{j}{m z}$.
  - Fit each involute flank $r(\phi) = r_b (\cos\phi + \phi\sin\phi, \sin\phi - \phi\cos\phi)$ to a tolerance-bounded rational `CurveDef::Nurbs` (or smooth `Profile` arc/spline chain) joined to circular/trochoidal root fillets and addendum arcs, validating non-undercutting and positive tip width before extruding (spur gear) or sweeping with exact linear helical twist $\theta(z) = \frac{2 z \tan\beta}{m z_{\text{teeth}}}$ along $+Z$ (helical gear), followed by exact bore + optional DIN 6885 keyway cutout.
- **Typed `cadio-design::standard` Facade & `stdlib` Compatibility**:
  - Provide ISO 261/262 coarse/fine lookup tables (`IsoMetricSize::{M2, M2_5, M3, M4, M5, M6, M8, M10, M12, M16, M20, M24}` + custom dimensions) for ISO 4014/4017 hex bolts, ISO 4762 SHCS, ISO 4032 hex nuts, ISO 7089 washers, ISO 15 bearings (`608`, `6000`–`6208`, etc.), and `2020`/`3030`/`4040` aluminum T-slot profiles.
  - Keep existing `cadio-design::stdlib` functions delegating or intact so zero existing examples/tests break.
  - Register builders in `crates/cadio-design/src/eval/standard_methods.rs` so `eval_rust_dsl` evaluates `standard::hex_bolt(...)`, `standard::spur_gear(...)`, etc. natively.

### 2. Track 2A-2 — Sheet Metal MVP (`cadio-kernel::sheet_metal` + `cadio-exchange::dxf::flat_pattern`)

- **Parametric Sheet Metal Representation (`cadio-model::sheet_metal`)**:
  - Represent a sheet metal body as a closed manifold B-Rep `Body` accompanied by a deterministic `SheetMetalModel` metadata record stored alongside the document feature: constant `thickness_mm`, default `k_factor` (`0.0 < K <= 1.0`, default `0.40`), default `inside_radius_mm`, and an ordered tree of planar flange nodes connected by cylindrical bend edges (`BendSpec { id, parent_flange, edge_selector, angle_deg, inside_radius_mm, flange_length_mm, k_factor, direction: BendDirection::{Up, Down}, relief: Option<CornerReliefSpec> }`).
  - Why a dual B-Rep + flange-bend graph rather than blind reverse-recognition on arbitrary B-Rep solids: preserving explicit flange/bend lineage guarantees exact neutral-axis unfolding, deterministic bend IDs, accurate bend-table readback, and honest refusal (`KernelError::Unsupported`) when non-developable or unsupported edits destroy sheet-metal invariants.
- **Exact Bend Allowance / Deduction & Corner Reliefs**:
  - For bend angle $\theta = |\text{angle\_deg}| \in (0^\circ, 180^\circ)$, inside radius $R_i \ge 0$, thickness $t > 0$, and neutral-axis factor $K \in (0, 1]$:
    - Outside setback: $OSSB = (R_i + t) \tan(\theta / 2)$
    - Bend allowance: $BA = \frac{\pi}{180} \theta (R_i + K t)$
    - Bend deduction: $BD = 2 \cdot OSSB - BA$
  - Construct the folded 3D solid cleanly with exact planar flange faces and exact cylindrical inner (`R_i`) and outer (`R_i + t`) bend fillets (plus `Rectangular`, `Obround`, or `Tear` corner relief slots where adjacent flanges meet or where a partial-width flange tabs into a base edge), verifying `validate()` and self-intersection checks in both 3D folded and 2D unfolded states.
- **Exact 2D Flat-Pattern Unfolding & Layered DXF R12 Export**:
  - Traverse the flange tree from the fixed base flange in deterministic `BTreeMap` order; unfold each child flange into the base flange plane by rotating $-\theta$ about the bend axis and translating orthogonally across the neutral-axis bend zone of width $BA$, emitting:
    - Closed outer perimeter contour (`OUTER_CUT`)
    - Interior holes and corner relief cutouts (`RELIEF_CUT` / `OUTER_CUT` closed loops)
    - Bend centerlines positioned at the midpoint of each unfolded bend allowance zone (`BEND_UP` vs. `BEND_DOWN`)
    - Bend callout text (`UP 90.0° R3.0` / `DOWN 90.0° R3.0`) on `DIMENSIONS`.
  - Write 7-bit ASCII DXF R12 (`AC1009`) via `crates/cadio-exchange/src/dxf/flat_pattern.rs` reusing `dxf/writer.rs` primitives and validating that the flat contour is closed and self-intersection-free before touching disk.

### 3. Track 2A-3 — Workshop Drawing Polish: BOM Balloons & Break Views

- **Neutral Drawing Schema Extensions (`cadio-model::drawing`)**:
  - Add `BreakOrientation::{Horizontal, Vertical}`, `BreakStyle::{Zigzag, SCurve}`, and `BreakInterval { start_mm: f64, end_mm: f64, gap_mm: f64, style: BreakStyle }` as an optional `breaks: Vec<BreakInterval>` field (`#[serde(default)]` for 100% backward compatibility with saved `.cadio` drawings!) on `DrawingViewSpec::Orthographic`. Validate `start_mm < end_mm`, `gap_mm > 0.0`, non-overlapping sorted intervals, and non-empty surviving span on both ends.
  - Add `AnnotationGeometry::BomBalloon { anchor_mm: [f64; 2], center_mm: [f64; 2], radius_mm: f64, item_number: u32, occurrence_id: String, definition_id: String }` (with `#[serde(default)]` / explicit variant support across `map_points`, `linetype`, and `validate`).
- **Orthographic Break-View Shortening (`cadio-kernel::hlr::break_view`)**:
  - Operate directly on resolved orthographic `DrawingProjection` segments before sheet placement:
    - For each sorted break interval $[a_i, b_i]$ with gap $g_i$ along the break axis (`x` for `Horizontal`, `y` for `Vertical`), clip every `ProjectedSegment` (`Line`, `Arc`, `Circle`) cleanly against the half-spaces $\le a_i$ and $\ge b_i$, discarding interior spans $(a_i, b_i)$.
    - Shift coordinates past $b_i$ by $-\sum_{k \le i} ((b_k - a_k) - g_k)$.
    - Generate deterministic `Zigzag` (ISO 128 long-break polyline with central triangular jog) or `SCurve` (tubular/shaft S-wave break strokes) curves spanning the local cross-axis silhouette bounds at both sides of every gap, tagged with `LinetypeSemantic::Callout`.
    - Remap associative annotation endpoint coordinates through the exact same piecewise coordinate shift **after** measuring the true unshortened 3D B-Rep dimension value, guaranteeing that a broken `600 mm` shaft draws at `248 mm` on paper while still labeling `"600.00"`.
- **Associative BOM Balloon Anchoring & Collision-Free Layout (`cadio-kernel::hlr::balloon`)**:
  - Consume the canonical `observe.bom` item mapping (`definition_id -> 1-based item_number`) and the view's visible `ProjectedSegment` list (tagged with `source_body` / occurrence identity).
  - Select each occurrence's anchor deterministically as the interior midpoint of its longest visible silhouette/edge segment furthest from neighboring occurrence boundaries (refusing with `DrawingError` if zero visible segments belong to the occurrence).
  - Place balloon circles around the view's bounding perimeter (top/right/bottom/left rails ordered by angle from view centroid) using a deterministic 1D non-overlapping slot solver enforcing `center_dist >= 2 * radius + min_margin` and untangling crossed leaders by angular ordering (`BTreeMap` / deterministic sort only).
- **Unified Rendering Across Interactive UI & Exchange**:
  - Extend `svg/resolved_sheet.rs`, `pdf/resolved_sheet.rs`, and `dxf/writer.rs` (via dedicated `drawing_polish.rs` helpers) so SVG, Vector PDF, DXF, and the native 2D drawing workbench (`shell_nsh/drawing.rs`, which renders `svg_resolved_sheet`) produce identical balloons, leaders, break lines, and unshortened dimensions.

### 4. Track 2A-4 — Viewport Surface Quality Diagnostics (`Zebra` + `Curvature Comb`)

- **Exact Kernel Curvature Comb Sampler (`cadio-kernel::curvature_comb`)**:
  - Evaluate B-Rep edges analytically (exact `1/R` for `CurveDef::Circle`, analytic curvature for `CurveDef::Ellipse`, zero for `CurveDef::Line`) and via `evaluate_curve_d2` (`kappa = ||c' x c''|| / ||c'||^3`) for `CurveDef::Nurbs`, orienting quills along the principal normal.
  - Evaluate B-Rep faces on deterministic `(u, v)` isoparametric curves inside `Face::domain` (clipped to face loops via `classify/trim`) calling `SurfaceEval::curvature(u, v)` directly for `CurvatureMetric::{Gaussian, Mean, PrincipalMax, PrincipalMin}`, orienting quills along the face's outward `SurfaceSample::normal` (accounting for `Face::sense`).
  - Skip/tag isolated parametric singularities (`||du x dv|| <= eps`) cleanly so `NaN`/`Inf` never reaches GPU buffers.
- **Display-Only Session State (`cadio-app/src/session/surface_diagnostics.rs`)**:
  - Mirror `StressHeatmapOverlay` exactly: hold `ZebraConfig { enabled: bool, stripe_count: u32, orientation_deg: f32, axis: ZebraAxis }` and `CurvatureCombConfig` + revision-keyed `CurvatureCombOverlay` inside `ViewState`, exposing `view.zebra` and `view.curvature_comb` commands in `session/builtin/view_diagnostics.rs`. Neither command touches `Document`, `revision`, or `History`.
- **Real-Time `wgpu` Passes (`cadio-app/src/gpu/{zebra.rs,zebra.wgsl,curvature_comb.rs}`)**:
  - **Zebra shader (`zebra.wgsl`)**: Fragment shader shares the main scene vertex layout, depth buffer, and section-plane uniform; computes view vector $V = \text{normalize}(\text{eye} - P)$, unit surface normal $N$, reflection vector $R = \text{reflect}(-V, N)$, projects $R$ onto the rotated reference plane defined by `axis` (`view` camera space or world X/Y/Z) and `orientation_deg`, and evaluates smooth anti-aliased stripes using `fwidth`-filtered $\cos(\text{stripe\_count} \cdot \phi)$ (smooth high-contrast black/white bands with subtle specular readability so G0 breaks show jumps, G1 joins show kinks, and G2 joins flow smoothly).
  - **Curvature comb overlay (`curvature_comb.rs`)**: Line-list `wgpu` pass sharing the scene depth buffer (with slight negative depth bias, matching `stress_heatmap.rs`) rendering comb quills and envelope polylines using theme tokens (`crate::theme` — keeping `just ui-tokens` 100% green!).

## Risks / Trade-offs

- **[Risk] True helical thread B-Rep face count could bloat tessellation or rebuild time on multi-bolt assemblies** -> **Mitigation:** Default `cadio-design::standard` fasteners to configurable `ThreadMode` with lightweight `ThreadMode::Cosmetic` available alongside exact `ThreadMode::TrueHelical`, and keep helical spline degree/span counts minimal and tolerance-bounded.
- **[Risk] Sheet metal flat-pattern self-intersection on complex multi-flange brackets** -> **Mitigation:** Run explicit 2D polygon-segment intersection detection on the unfolded flat contour before returning `Ok`; refuse overlapping flat patterns with `KernelError::Unsupported` naming the colliding flange IDs.
- **[Risk] Adding `breaks` and `BomBalloon` to `cadio-model::drawing` could break deserialization of existing `.cadio` sheets** -> **Mitigation:** Use `#[serde(default)]` on additive fields and keep existing enum variants untouched; add backward-compatibility round-trip tests.
- **[Risk] Growing `cadio-app/src/shell_nsh/viewport.rs` or `session/builtin/view.rs` past `1,500` lines** -> **Mitigation:** Place all Zebra/Curvature Comb state, commands, shaders, and viewport wiring in dedicated new submodules (`session/surface_diagnostics.rs`, `session/builtin/view_diagnostics.rs`, `gpu/zebra.rs`, `gpu/curvature_comb.rs`, `shell_nsh/viewport/surface_diagnostics.rs`) with only 3–5 line hookups in existing entry files.

## Parallel Execution & Integration Plan

1. All four Wave 2A tracks (**2A-1**, **2A-2**, **2A-3**, **2A-4**) can branch directly from `main` and execute in parallel in isolated worktrees using the non-overlapping module ownership table above.
2. Each track lands its own public-API unit/integration tests, negative controls, and docs in its PR and passes `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just clippy`, and targeted crate/domain test suites.
3. Once all four tracks merge to `main`, run full `just check`, `just test-ui`, `just test-dsl`, `just test-agent`, and archive `openspec/changes/deliver-wave2-engineering-workbenches/`.

# Product roadmap

The [vision](vision.md) starts with reliable, open-source 3D CAD. A person and
an agent should be able to change an existing design together, understand the
change, verify it, undo it and deliver the result to another engineer.

## Current priority: verified design edits

Finish any related work in flight, then choose the first unmet criterion below
that no one is covering. Reproduce it on the current revision and pair the
smallest fix with a regression test. The dates are planning targets. The
[product ladder](../roadmap.md#product-ladder) describes dependencies, the
[gearbox study](#research-priorities) guides parallel research and the competitive
stages below describe longer-term coverage.

### Week 1 — Eliminate false passes

1. **Check STEP geometry first.** Reproduce FTC 08 on the current revision
   using the [pinned NIST controls](../../fixtures/exchange/README.md#nist-geometry-controls).
   Positive rescaling of `AXIS2_PLACEMENT_3D` direction ratios must preserve
   the frame, dimensions, volume and exportability. Preserve explicit `VECTOR`
   magnitudes. Reject zero or non-finite directions. For FTC 06, isolate the
   reader disagreement by measuring the original and the re-export in Cadio,
   SolidCraft and OCCT. Record versions, units, tolerances and the first
   divergent stage. Keep external readers out of the runtime.
2. **Check downstream edits.** Change the source height in
   [the enclosure](../../examples/benchmarks/enclosure_shell.cadio). Compare
   the live shell, a clean replay and a reopened document for dimensions,
   volume and persistent references. Exercise direct and bound parameter edits.
   An unsupported edit must explain its refusal and leave the design intact.
3. **Check assembly intent and delivery.** For all three [benchmarks](../../examples/benchmarks)
   and seven [gallery designs](../../examples/gallery), declare the modeling
   stage, simplifications, required contacts, clearances, allowed interference
   and export scope. Separate display layout from engineering placement.
   Read back the expected parts or assembly, including counts and placements.

Require a valid control for each supported case and **zero false passes** on
wrong placement, a floating lid, forbidden overlap, stale geometry and missing
exported bodies. Report the affected entity, expected and measured values or
why a check is unverified. Allow drafts. Only claim a verified delivery when
every required check passes, including independent readback.

### Week 2 — Demonstrate one enclosure edit

Use a dimensioned PCB, USB opening, mounting posts and fasteners. Record one
continuous 90-second run in the native desktop at normal speed.

1. Select a face and highlight its occurrence, configuration and driving
   parameter. Increase the enclosure height from 30 to 38 mm while preserving
   the base plane, wall thickness, four mounting holes and USB position.
2. Let a user or screen assistant such as Skydive operate accessible native
   controls. Hand off to Alan through typed CLI or MCP commands in the same
   document. Share selection and revision. Interrupt the proposal with a
   user edit, reject the stale patch and replan. Keep the candidate separate
   until the user approves it.
3. Show the interference with the lid at its old height. Lift it 2 mm above
   its seat and show the failed fit even though part volumes are unchanged.
   Seat it correctly and verify post alignment, contact and port clearance.
4. Review the diff, apply once and demonstrate single-step undo. Replay the
   approved change, check drawing dimensions and the computed BOM, then open
   the STEP assembly in another reader. Publish editable source, checks, raw
   recording, attempt count and human corrections. Identify scripted steps
   and which input channels, including voice, were actually exercised.

### Weeks 3–4 — Compare repeatable outcomes

Freeze 30 tasks before tuning, ten each for new parts, edits to existing
designs and local edits to imported STEP. Reserve unseen variants in each
group. Compare Cadio and SolidCraft with the same inputs, prompts, context,
model, budget and time limit. Score GUI, typed commands and mixed use separately.
Keep [offline replay](../../scripts/agent-bench/README.md) separate from live
trials, which require explicit opt-in and a spending limit.

Report first-attempt and within-three success over all scheduled tasks.
Require the specified dimensions, references, fits and clearances to survive
rebuild and reopen. Independently check the delivered geometry. Retain timeouts,
refusals and missing checks in the denominator. Report correct refusals, false
passes, human interventions and median and p95 elapsed time separately.

### Month 2 — Validate a robot joint

Change shaft diameter or bolt spacing across motor, reducer, flange and bracket
variants. Reuse versioned Rust features. Verify references, hole and shaft fits,
travel, clearance, interference, drawings and BOM across configurations.
Assemble one physical joint and turn discrepancies into regression cases before
attempting a whole robot. Prioritize downloadable examples, inspection without
installation and reproducible failures over a dedicated voice model or a
rendered showcase.

## Research priorities

Use one gearbox housing to test how much of a design method a person and an
agent can share, verify and reuse.

| Priority | Work | First decision on the gearbox |
| --- | --- | --- |
| P0 | Kernel | Which precise constructions preserve the bore, mounting plane and downstream references as ribs approach contact? |
| P0 | Kernel Eval | Can an independent check detect a wrong radius or crossed contacts even when the body validates? Can another engineer reproduce the verdict? |
| P1 | Computational Geometry | Does a solver written for this housing meet more briefs than a fixed sequence or bounded search under the same budget? |
| P1 | Computational Engineering | Can a versioned method generate a second housing from changed requirements and predict a measurable property within a declared error? |

Kernel and Kernel Eval have equal priority. Review the supported operation,
its limits and its [independent evidence](../kernel-roadmap.md#kernel-feature-and-kernel-eval)
together. A counterexample that narrows a claim is a useful deliverable.

## Gearbox milestones

1. **Reproduce two failure modes.** Today `just kernel-eval` scores a narrow
   bar and a two-rib section. Keep strict radius errors separate from contact
   order violations. Next, give a second engineer a [reproducible run](../kernel-roadmap.md#reproducing-a-result)
   and check that they can recover the same case outcomes.
2. **Build the housing.** Freeze the [two design briefs](blend-lab.md#build-the-gearbox-in-stages),
   reference sections, protected interfaces, budget and unseen families before
   tuning. Compare fixed construction, bounded search and a joint Rust solver.
   Count all scheduled cases, including refusals. Require the accepted patch to
   replay with its references intact and check STEP exchange separately.
3. **Decide what to generalize.** Keep the solver beside the design until a
   rule transfers to unseen families. Compare native Rust and Wasm outside the
   product before considering a plugin host. Only try a [local field](blend-lab.md#when-to-test-a-field)
   if the precise approach leaves a documented gap. Each experiment can stop
   independently without blocking CAD delivery.
4. **Test a design method.** Change the shaft spacing and installation envelope.
   Require a new housing or an explained infeasibility. Check fit, clearances,
   minimum walls and process allowances. Predict finished mass from volume and
   material density before weighing the finished, bare housing. Freeze the
   allowed error, units and measurement conditions first. Review residuals,
   version any calibration change and test it on a reserved variant. Without
   a physical measurement the mass prediction remains unverified.

Only the two section experiments and separate [NIST exchange controls](../../fixtures/exchange/README.md#nist-geometry-controls)
are in place for this study. Track implementation in the [Blend Lab tasks](../../openspec/changes/evaluate-blend-intent/tasks.md).
The competitive stages below give product benchmarks for individual workflows.
Their scores do not establish the research milestones above.

## Agent-assisted conceptual CAE

Can an agent propose a lighter robot arm link while preserving its
mounting interfaces and showing where stiffness gets worse? Start with
external tools so the design can still replay without a mesher or solver.

1. **Check a cantilever first.** Compare two 240 mm aluminum beams with
   equal mass and rectangular sections of 20 × 6 mm and 15 × 8 mm. Export
   STEP, generate a volume mesh and fix one end for linear static and
   modal analysis. Check tip deflection under a stated load and the first
   bending frequency in each direction against beam theory. Set tolerances
   before running, refine the mesh and match modes by shape across variants.
2. **Replay the study after an edit.** Version the design revision, units,
   material, loads, supports, simplifications, mesh settings and solver
   version together. Have an engineer review which features can be removed.
   After a rebuild, verify that loads and supports still resolve to the
   intended faces. Withhold comparisons if a reference is ambiguous, a
   result is stale or a quantity fails to converge.
3. **Compare robot arm links.** Hold the mounting interfaces and payload
   fixed. Let the agent vary the section and present a reviewable design
   patch with mass, deflection and mode shapes for each candidate. Show
   trade-offs in both bending directions and retain failed runs. Use the
   comparison to choose a prototype. A claim about reduced arm jitter
   requires a model of the joints, backlash and controller, plus measurements
   of the assembled arm under the same excitation.

## 1. Positioning & Verified Baseline

The CAD baseline supports the [mission](vision.md#mission) through a deterministic, inspectable and diffable engineering model.

### Architectural Differentiators Already Built

1. **Deterministic pure-Rust B-Rep & NURBS kernel (`cadio-kernel` + `cadio-model`, Kernel Waves 11–12)**: Topology-first `Body → Shell → Face → Loop → Coedge → Edge → Vertex` representation keeping analytic surfaces (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`, `Revolution`, `Extrusion`) analytic alongside `NurbsSurface`, `NurbsCurve`, and `PCurve` values, with per-entity tolerances (`tol(V) ≥ tol(E) ≥ tol(F)`), `TopologyJournal` evolution, and byte-identical deterministic rebuilds. Kernel Waves 11–12 deliver extrude-to-limit (`next`, `through_all`, `up_to`, `ExtrudeThinWall`), exact 2D HLR splitting with `SurfaceEval` ray-surface occlusion, tangency SSI disambiguation, fuzzy tolerance, `general_fuse` / `general_fuse_many`, industrial blends (overflow parting, `N ≥ 4` G1 corners, variable-radius rolling-ball canal fillets, chordal/tritangent fillets, asymmetric chamfers), fillet-preserving topology edits, and Class-A NURBS multi-patch G1/G2 concatenation, N-sided fill, guide sweep, and tangent loft.
2. **Single-truth live Rust DSL, M4/M5 parametric workbench & redesigned desktop shell (`cadio-design` + `cadio-app`, Waves 15–26)**: One `# cadio-document 2` `Document Program` with first-class parameters and bindings (`! param`, `! bind`) drives the native 3D `wgpu` viewport, an in-pane multi-line L1/L2/L3 `cadio-design` Rust DSL editor with Strict AST Ownership (`Inspector | Rust DSL | Program`), live numeric scrubbing, 3D Patch Diff review, and rule-gated multi-SKU configurations (`! config`). Waves 23–26 ship end-to-end wiring for construction datums, edge-chain fillets & chamfers, variable fillets, draft, 3D RMF sweeps & lofts, `general_fuse` booleans, M5 direct modeling (`move_face`, `offset_face`, `delete_face`), feature recognition & defeaturing, tolerance-driven healing (`doc.heal`), closed-loop SO(3) assembly solver (`doc.drag_dof`), interactive 2D drawing view (`ui.drawing_view`), 2D sketch closure (`sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, `sketch.project_edge`, `sketch.solve`), and the Wave 26 ribbon redesign with 64×64 multi-tone semantic CAD icons.
3. **Associative assemblies, exact HLR drawings, and pure-Rust exchange (`cadio-exchange` + `cadio-app`, Waves 17–25 & Kernel Wave 12)**: Associative geometric assembly mates (`coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, `slider`) with tree + closed-loop SO(3) solving, 3D pick-to-mate, and interactive DOF preview; exact kernel HLR orthographic and section views with 45° hatching, centerlines, auto-dimensions, and title blocks (`hlr`); and zero-vendor-runtime interchange across STL, 3MF, DXF R12, SVG 1.1 (2D profile import + sheet export), glTF 2.0 (`.glb`/`.gltf`), Vector PDF 1.4 drawing sheets, and STEP AP214/AP242 (including ISO 10303-42 `[u][v]` rational `B_SPLINE_SURFACE` import/export, `PCURVE`s, torus/revolution/extrusion surfaces, CAx-IF colors, assemblies, cross-unit scaling, and post-import sewing diagnostics).
4. **Agent-native engineering surface & Phases 0–3 systematic verification (`cadio-app`)**: Closed-schema typed commands (`264` tools) exposed identically across desktop gestures, headless CLI (`cadio run`), Unix socket (`cadio agent`), and MCP (`cadio mcp`), paired with machine-checkable design rules (`MinWall`, `Mass`, `Fit`, interference checks, rule-gated exports). Verified by the Phases 0–3 systematic testing suite across 6 consolidated `cadio-app` integration suites (`ui_ux`, `gpu_display`, `agent`, `dsl`, `modeling`, `benchmarks`) covering the 264-command contract matrix, 4-channel equivalence, desktop co-edit safety, real GPUI pointer click parity, `trybuild` compile-fail DSL guards, surface display matrix, and eight mechanical assembly benchmarks (`~251k` Rust LOC, `1,887` `#[test]` cases).

### Honest Baseline Limits

- **Explicit operator closures**: Per [kernel-roadmap.md](../kernel-roadmap.md) and each module's refusal contracts, `general_fuse` / `blend` / `fillet_variable` / `draft` / `direct` / `recognition` / `heal` operate strictly within their documented analytic and tolerance closures and emit structured `KernelError::Unsupported` refusals outside them (for example, unsplit seam-doubled bands or unsupported mixed non-analytic intersections).
- **Remaining Stage 1–3 horizon**: Industrial-scale dirty-STEP healing across thousands of real-world fixtures, full ISO/ASME/GB GD&T/MBD/PMI drafting annotations, vertical manufacturing workbenches (sheet metal, molds, weldments, CAM), and 10k–100k+ part out-of-core large-assembly streaming remain staged work.

### Stage 1 Graduation Scorecard (verified)

The five Stage 1 OpenSpec changes `wave35-stage1-step-interop` (`cadio-exchange` + `cadio-kernel`), `wave36-stage1-kernel-closure` (`cadio-kernel` + `cadio-app`), `wave37-external-subassemblies` (`cadio-model` + `cadio-app`), `wave38-production-drawings` (`cadio-model` + `cadio-kernel` + `cadio-exchange`) and `wave39-stage1-graduation` are validated by `just spec-check` with 0 errors, and each closure is measured by one end-to-end benchmark in [`docs/benchmarks.md`](../benchmarks.md):

| Stage 1 closure | Verified capability | Boundary that remains |
| --- | --- | --- |
| Exchange (`wave35`) | STEP AP214 `AUTOMOTIVE_DESIGN` export/import round-trip of a bored plate with conserved face/shell topology and volume | Industrial dirty-STEP healing across thousands of real-world fixtures |
| Kernel (`wave36`) | Curved/mixed `doc.boolean` cut and multi-body union, `seed_edge` + `tangent_chain` fillet, curved `doc.shell` with a positive wall, all as valid closed manifolds | Operators keep their documented analytic and tolerance closures and refuse outside them |
| Sub-assemblies (`wave37`) | `doc.link_component` + `doc.reload_links` with BOM rows naming `source_path`, editable leaf files, and undoable reloads | Out-of-core 10k–100k+ part assembly streaming and LOD instancing |
| Drawings (`wave38`) | `doc.create_drawing_sheet` with orthographic/section/detail/auxiliary views, toleranced datum dimensions re-measured from live B-Rep, resolved DXF/SVG/Vector-PDF sheets, and a `ui.drawing_view` that draws them | Full ISO/ASME/GB GD&T/MBD/PMI annotation sets and importing an existing drawing |
| Sketch closure (`wave39`) | `sketch.extend` / `sketch.fillet` / `sketch.chamfer`, the live snap cue and DOF/constraint state, closing into a valid solid | Trim/offset/mirror are shipped for loops, but no associative sketch projection of an arbitrarily rebuilt upstream face is guaranteed |

`crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` holds all eight benchmarks (three saved `examples/benchmarks/*.cadio` documents plus five Stage 1 graduation parts authored in memory), and every one asserts on real geometry, BOM rows, or written files inside an isolated `TempDir`.

## 2. Competitive Landscape Matrix

| Dimension | Cadio Baseline | Open-Source CAD (FreeCAD / CadQuery / OpenSCAD) | Modern CAD (Shapr3D / Onshape) | Industrial Heavyweights (SolidWorks / CATIA / NX) |
| --- | --- | --- | --- | --- |
| **B-Rep Kernel** | Deterministic pure Rust (`cadio-kernel`: analytic + NURBS + `PCurve`; `solid_boolean` / `general_fuse` / `general_fuse_many`, industrial `blend`, `heal`, `recognition`, `wall`, curved `mass` / exact `gap`) | OCCT (broad operators; heavy legacy TNP/tolerance debt) | Mature commercial B-Rep core | Industrial commercial B-Rep kernels (decades of long-tail robustness) |
| **Modeling Features** | Shipped (Waves 15–26): Box, Cylinder, Slot, Profile (lines + arcs), Revolve, Extrude-to-limit, Edge-chain Fillet & Chamfer, Variable/Chordal/Tritangent Fillet, Shell, Boolean/`general_fuse`, Hole, Mirror, Patterns, Datums, Draft, 3D RMF Sweep, Loft, Direct Face Modeling, Defeature, Configs | Full parametric solids, patterns, sweeps, lofts, sheet metal, surfacing | Full parametric + direct push-pull modeling (Shapr3D) | Complete solids, Class-A surfacing, sheet metal, molds, weldments, routing |
| **2D Sketch & Constraints** | Shipped (Waves 15–25, `wave39`): lines, arcs, splines, 3D edge projection, linear/circular sketch patterns, named parameters & expressions, `SketchSystem2` constraint solver, corner `sketch.extend` / `sketch.fillet` / `sketch.chamfer` with a live snap cue and DOF state | Full Sketcher (arcs, splines, external geometry, formulas) | Auto-inferred constraints + expressions | Complete 2D/3D sketches + equations + design tables |
| **Assembly** | Shipped (Waves 17–25/37): associative geometric mates (tree + closed-loop SO(3) solver, 3D pick-to-mate, DOF drag), patterns, BOM, Fit & interference, read-only cross-file `doc.link_component` sub-assemblies with `doc.reload_links` | Constraint-based assemblies | Full Mates, kinematics, multi-part studios | 10k–100k+ part large assemblies, LOD/lightweight mode, motion simulation |
| **2D Drawings** | Shipped (Waves 18/22/25/38): exact `hlr` ortho + section views (45° hatch, centerlines, auto-dimensions), interactive 2D drawing view, title blocks, a formal `DrawingSheet` model with detail/auxiliary views and toleranced datum dimensions, DXF R12 / SVG / Vector PDF 1.4 resolved-sheet export (GD&T/PMI pending) | TechDraw (ortho/section views, annotations, DXF/PDF) | Full 2D drawings + GD&T + DWG/DXF | Complete ISO/ASME/GB drafting + MBD/PMI |
| **Data Exchange** | Shipped (Waves 18/21/22/35 & Kernel Wave 12): STEP AP214/AP242 (ISO 10303-42 `[u][v]` rational NURBS, `PCURVE`, torus/revolution, CAx-IF colors, assemblies, opposite-sense `EDGE_CURVE` normalization, non-planar multi-bound classification, diagnostics), STL, 3MF, DXF R12, SVG, glTF 2.0, PDF | STEP AP203/214/242, IGES, STL, 3MF, DXF, SVG, glTF | STEP, IGES, X_T, 3MF, DXF, DWG, USDZ | Broad native/neutral translators + dirty geometry healing |
| **Code & AI Workflow** | **Native** (live AST-preserving L1/L2/L3 Rust DSL editor, `! param` + `! config`, literal scrub, 3D Patch Diff, socket + MCP, rule-gated exports) | Split workflow (macros or headless scripts without live 3D UX) | FeatureScript extensions (Onshape); script-light (Shapr3D) | Legacy C#/VBA/C++ APIs; not document-program native |
| **UX & Runtime** | Native Shell 0.9.0 with an embedded wgpu viewport; fast, single-binary Rust (Wave 26 ribbon & multi-tone CAD icons, live Rust DSL editor, pick-to-mate, interactive Drawing view) | Fragmented Qt + Python + OCCT UI | Fluid modern viewport (Shapr3D) / zero-install web (Onshape) | Mature desktop UI; heavy footprint |

## 3. Stage 1 — Surpass Open-Source CAD (FreeCAD / CadQuery / OpenSCAD-Class Tools)

To win as the daily-driver open-source mechanical & hardware CAD tool, Cadio must combine its already-superior code/AI/UX architecture with complete everyday modeling, drafting, and fabrication outputs.

### Track 1A — Kernel Generalization Closure (`cadio-kernel`, `M1`–`M4` in [kernel-roadmap.md](../kernel-roadmap.md))
- **General 3D Booleans**: Unified cellular subdivision / General Fuse across analytic + NURBS surfaces with robust tangency and coplanarity handling.
- **General Local Operations**: Arbitrary selected-edge Fillet & Chamfer (concave/convex/curved intersections, tangent chain propagation), generalized Shell/Offset, and thin-wall robustness.
- **Everyday Parametric Features**: Linear/circular Pattern, Mirror, Sweep along path, multi-section Loft, partial-turn Revolve, Draft, and user-defined Datum Planes / Axes.
- **TNP-Resistant Topological Identity**: Semantic domain-carrying faces/edges (`face-carries-its-domain`) so downstream fillets, chamfers, and face-hosted sketches survive upstream edits without jumping references.

### Track 1B — Complete 2D Constrained Sketching
- Extend the 2D solver & document schema beyond polygons to **arcs, circles, slots, and splines**.
- Add **3D edge/face projection** into sketches as associative reference geometry.
- Introduce **named parameters & mathematical formulas** shared consistently across sketch dimensions, feature parameters, and `cadio-design` Rust variables.
- Complete daily sketching tools: **Trim, Extend, Offset, Mirror, and Sketch Pattern** (shipped `wave39`: `sketch.extend` / `sketch.fillet` / `sketch.chamfer` with a live snap cue and DOF state).

### Track 1C — Geometric Assembly Mates & Sub-Assemblies
- Upgrade occurrences from coordinate placement alone to **associative geometric mates** between topology references (`coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, `slider`).
- Enable **interactive DOF dragging** to verify mechanism range of motion and support **multi-file / reusable sub-assemblies** (shipped `wave37`: read-only cross-file links with undoable `doc.reload_links`).

### Track 1D — HLR Engineering Drawings & Fabrication Output
- Build exact **Hidden Line Removal (HLR)** projection inside `cadio-kernel` derived strictly from verified B-Rep models (`vision.md` gating).
- Provide a unified Drawing sheet model (`cadio-model` / `cadio-viewer`) with **orthographic, isometric, section, and detail views**, dimensions, tolerances, and title blocks.
- Ship reliable **DXF, SVG, and PDF** export for laser cutting, waterjet, CNC 2.5D, and shop fabrication prints.

### Track 1E — Practical Exchange Interoperability (`cadio-exchange`)
- Full **STEP AP214/AP242** bidirectional support (hierarchical assemblies, part/face names & colors, NURBS surfaces, post-import topology sewing diagnostics).
- Add **3MF** (unit-safe modern 3D printing default), **DXF / SVG** (2D profile import + sheet export), and **glTF / OBJ** (visual interchange & simulation).

### Track 1F — True Bidirectional Rust DSL Live Workbench
- Upgrade the `Rust DSL` tab in the Unified Right Inspector Dock into an **in-pane live editor** with fast incremental rebuilds.
- Implement **AST-preserving write-back** so 3D gizmo drags or Inspector adjustments update the corresponding variable, formula literal, or function argument in user-authored Rust code while preserving loops, comments, helper functions, and structure.

## 4. Stage 2 — Compete with Modern CAD (Shapr3D / Onshape)

Once Stage 1 closes everyday modeling and fabrication gaps, competition shifts to modeling fluidity, rendering craft, extensibility, and team collaboration:

1. **Direct / Synchronous Push-Pull Modeling**: Face move/offset/replace operations with local blend regeneration alongside parametric history.
2. **Real-Time Viewport Craft**: PBR material library, IBL studio lighting, SSAO, soft ground/contact shadows, crisp silhouette & crease anti-aliasing, and zero-friction implicit sketch inference constraints.
3. **Custom Feature Plugin Ecosystem (Cadio's FeatureScript Equivalent)**: Safely sandboxed or compiled Rust parametric feature modules (threads, involute gears, aluminum extrusions, snap-fits, fasteners) that expose typed parameter schemas straight into the Ribbon and Inspector.
4. **Configurations & Variant Tables**: Drive multiple dimensional SKUs from one design source (`NEMA-17`, `NEMA-23`, custom clearances) with per-variant BOM and rule verification.
5. **Git-Native Collaboration & 3-Way Semantic CAD Merge**: Leverage Cadio's deterministic `Document Program` + `Rust DSL` + 3D Patch Diff for conflict-aware topological branching, PR visual diffs, and review annotations without mandatory cloud lock-in.
6. **Optional Long-Term Cross-Platform Reach**: Explore WASM + WebGPU portability for browser review/lightweight editing while preserving native desktop performance as primary.

## 5. Stage 3 — Industrial Heavyweight Horizon (SolidWorks / CATIA / NX)

Closing the gap to Tier-1 industrial suites requires multi-year accumulation across mathematical depth, dirty-data resilience, vertical processes, and massive scale:

1. **Industrial Long-Tail B-Rep Robustness & Healing**: Sliver-face removal, small-edge collapse, multi-face blend junctions, self-intersecting offset recovery, and automated dirty-STEP sewing verified against thousands of real-world industrial fixtures.
2. **Class-A Free-Form Surfacing**:
   - Capabilities: G2/G3 curvature-continuous sweeps and matches, variational surface fairing, Coons/Gordon and N-sided patches, curvature combs and zebra-stripe reflection diagnostics, and Sub-D ↔ NURBS workflows.
   - **Independent Engineering Boundary ([provenance.md](../provenance.md))**: Operator taxonomy and architectural separation (fairing vs. topological match vs. healing vs. surface interrogation) follow standard CAGD literature, and outputs are validated against closed-form mathematics and geometric invariants. Cadio is built purely in Rust atop `M1`–`M4` B-Rep and NURBS foundations (`M2`) without proprietary vendor runtimes.
3. **Deep Vertical Manufacturing Workbenches**: Sheet Metal (bend deductions, K-factor, relief cuts, flat-pattern DXF), Mold & Castings (draft analysis, parting lines/surfaces, core/cavity split, shrinkage), Structural Weldments, Piping/Wire Routing, and full semantic **GD&T / MBD / PMI**.
4. **Large-Assembly Scale & Downstream Integration**: Out-of-core assembly streaming and LOD instancing for 10,000–100,000+ components, plus open interfaces to [FEA](#agent-assisted-conceptual-cae) and CFD simulation, multi-axis CAM toolpaths, and industrial standard-parts catalogs.

## 6. Execution Guardrails

- **No capability claims without evidence** ([vision.md](vision.md), [kernel-roadmap.md](../kernel-roadmap.md)): Every promoted operator requires deterministic construction proofs, mathematical invariant/closed-form tests, and explicit structured refusals outside its closure.
- **Keep core independent** ([architecture.md](../architecture.md)): Format adapters live in `cadio-exchange`, geometric algorithms in `cadio-kernel`, presentation in `cadio-viewer`, authored Rust DSL/rules in `cadio-design`, and host UX in `cadio-app`.
- **Gate observable contracts with OpenSpec**: Cross-crate behavior and desktop workflows require an OpenSpec delta validated with `just spec-check`.

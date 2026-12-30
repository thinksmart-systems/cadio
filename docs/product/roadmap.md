# Product roadmap

The [vision](vision.md) starts with reliable, open-source 3D CAD. A person and
an agent should be able to change an existing design together, understand the
change, verify it, undo it and deliver the result to another engineer.

## Current priority: verified design edits

The initial verified-edits sprint has recorded evidence. Finish benchmark requalification, physical hardware measurement for Month 2 and the [Gearbox Blend Lab](#research-priorities) study alongside the active OpenSpecs and Stage 1–3 gap closures below. Reproduce any unmet criterion on the current revision and pair the smallest fix with a regression test. The [product ladder](../roadmap.md#product-ladder) describes dependencies, the [gearbox study](#research-priorities) guides parallel research and the competitive stages below describe longer-term coverage.

- **Verified-edits milestone status (`2026-12-25`, `main`)**:
  - **Week 1 (False passes & NIST controls)**: Landed — STEP direction-ratio rescaling and zero/non-finite rejection validated (`2026-12-21-validate-step-direction-ratios`), assembly intent & readback checks wired.
  - **Week 2 (PCB enclosure co-edit)**: Landed for mounted NSH + Agent Unix socket + OCCT STEP readback (`docs/evidence/week2-pcb-enclosure.md`). Remaining: unscripted desktop video/voice demo if needed externally.
  - **Weeks 3–4 (30-task frozen benchmark)**: [Offline scoring](../evidence/agent-bench-30.md), [historical v1 30×3 run](../evidence/agent-bench-30-live-compare.md), and [v4-verifier 30×3 live comparison](../evidence/agent-bench-30-live-compare-v4.md) (`2026-12-29`, `f521f6f8`, independent OCCT readback: Cadio `27/30` Pass@1/Pass@3 + `2` expected drafts vs SolidCraft `14/30`, `24/24` nominal reopen & STEP readback, `0` vs `13` timeouts, `$0.24` vs `$0.64`; `se_10` setup-cylinder mismatch retained honestly as `3` false-pass trials) are recorded.
  - **Month 2 (Parameterized robot joint)**: Landed for automated multi-configuration rebuild, OCCT STEP readback, BOM, associative A3 SVG, and Studio RT / 2-pass transmission renders (`docs/evidence/month2-robot-joint.md`). Remaining: physical machining/assembly and CMM correlation.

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

The offline housing evaluation, frozen `blend-lab-v2` strategy suite, external unseen STEP transfers, and standalone Rust vs. Wasm study are recorded in the [Gearbox Blend Lab evidence report](../evidence/gearbox-blend-lab.md) and archived [Blend Lab tasks](../../openspec/changes/archive/2026-12-31-evaluate-blend-intent/tasks.md), alongside the separate [NIST exchange controls](../../fixtures/exchange/README.md#nist-geometry-controls). Physical machining/weighing validation for Milestone 4 remains open.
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

## 1. Positioning & Verified Baseline (`2026-12-29`, `main`)

The CAD baseline supports the [mission](vision.md#mission) through a deterministic, inspectable and diffable engineering model.

### Honest Two-Axis Calibration (`2026-12-29`, `main`)

Passing our own OpenSpec suites and controlled benchmarks (**Axis A: Spec & Controlled-Benchmark Coverage**) is **not** the same as replacing mature tools across arbitrary real-world engineering workloads (**Axis B: Real-World Production Substitution Readiness**). Track both axes separately so v1 feature breadth is never mistaken for multi-decade industrial depth:

| Competitive Stage | Axis A · Controlled Spec & Benchmark Coverage | Axis B · Real-World Production Substitution Readiness | Primary Gaps Between Axis A and Axis B |
| --- | :---: | :---: | --- |
| **Stage 1 · Surpass Open-Source** (FreeCAD / CadQuery / OpenSCAD) | **~95%+** (5 Stage 1 OpenSpecs & 8 mechanical benchmarks pass; AI/code/UX/determinism already ahead) | **~65%–75%** (strong in AI/code-driven precision parts & verified STEP interop: 50-case [wild-step](../evidence/wild-step-baseline.md) `50/50` S1/S3/S4 / `45/50` all-4 + 24-case real-world [open-hardware-step](../evidence/open-hardware-step-baseline.md) `24/24` S1/S3/S4 / `23/24` all-4 with `0` healing — `74/74 = 100%` Stage 1/3/4 across 9 CAD exporters after `HYPERBOLA` conic closure; **not** yet a drop-in replacement for FreeCAD across arbitrary daily work) | 1. **Wild-model kernel tail**: 74-case STEP coverage now verified at `74/74` (`100%`) Stage 1/3/4 across 9 CAD exporters (`45/50` + `23/24` all-4), leaving non-plate `cut_through_hole` general boolean removal and pre-filleted parting-relimit/torus-shell limits (`H02`, `W16`–`W17`, `W20`, `W30`, `W33`) vs. OCCT's >2M LOC C++ long-tail.<br>2. **Pure-mouse GUI mileage**: most verification is DSL/MCP/automated; unscripted human mouse-only sketching, 50-edit rework, and multi-sheet drafting need sustained dogfooding.<br>3. **Ecosystem breadth**: FreeCAD's Addon Manager (dozens of CNC post-processors, CalculiX/OpenFOAM FEM bridges, BIM/Arch, KiCadStepUp, mature SheetMetal/Fasteners) is far deeper than v1 workbenches. |
| **Stage 2 · Match Modern CAD** (Shapr3D / Onshape) | **~92%** (Focus/Pro direct gizmos, Studio RT `#470`, diagnostic & 3D capture overlays `#480`, 500–2k+ assemblies, 3D sketch, 30×3 live Agent-Bench `90.0%` vs `46.7%` `#482`, unified `.rs`/`.wasm` Custom Feature Packages `#499`, full `nsh-platform-web` WebAssembly workbench `#493`/`#498` shrunk to `23.97 MiB` raw / `6.33 MiB` br-11) | **~55%–65%** (leads in agent-native co-editing; lags in third-party plugin ecosystem breadth, published CDN browser hosting, and hardware-proven polish) | 1. **Third-party plugin ecosystem & live browser CDN publishing**: in-app `.rs`/`.wasm` custom-feature host (`2026-12-30-deliver-custom-feature-packages`), `/app/` WebAssembly production pipeline (`2026-12-30-deliver-cadio-web-nsh`, `docs/evidence/web-app-wasm-bundle.md`), and automated rolling `web-app` release CI (`.github/workflows/release-web-app.yml`) have landed; live `main` browser CDN smoke and growing community packages remain ongoing.<br>2. **Release & hardware proof**: Windows Authenticode signing, multi-GPU D3D12/Vulkan & MacBook Studio RT physical benchmarks, richer implicit 2D sketch constraint inference, and physical Month 2 machining/CMM correlation. |
| **Stage 3 · Industrial Heavyweights** (SolidWorks / CATIA / NX) | **~50%–55%** (clean-room v1 modules landed across Wave 4A–4D + visual eval P1 fixes `#478`–`#480`) | **~15%–25%** (verified v1 architectural skeletons, **not** multi-decade industrial depth) | 1. **Advanced Sheet Metal** (hems, jogs, lofted bends, forming tools).<br>2. **Simultaneous continuous 5-axis gouge-free CAM** & machine-specific post-processors.<br>3. **Nonlinear / thermal / CFD / multi-part contact FEA** (current FEA is single-part early-warning linear static & modal only).<br>4. **100k+ distributed assembly streaming**, dynamic rigid-body/friction simulation, 3D curves on arbitrary trimmed NURBS surfaces, multi-patch global G3 fairing networks.<br>5. **Deliberate omission**: native proprietary DWG/RVT/IFC remain out of scope (open DXF/SVG/STEP/3MF only). |

Next credibility test before claiming real-world Stage 1 substitution: expand from the verified **74-case STEP benchmark** (`50` deterministic + `24` real-world open-hardware across 9 exporters, `74/74` S1/S3/S4) to general non-plate boolean removal and pre-filleted blend/shell closure, and run **mouse-only Focus UI dogfooding** on real mechanical assemblies, turning every refusal and UX paper-cut into regression cases.

### Architectural Differentiators Already Built

1. **Deterministic pure-Rust B-Rep & NURBS kernel (`cadio-kernel` + `cadio-model`)**: Topology-first `Body → Shell → Face → Loop → Coedge → Edge → Vertex` representation keeping analytic surfaces (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`, `Revolution`, `Extrusion`) analytic alongside `NurbsSurface`, `NurbsCurve`, and `PCurve` values, with per-entity tolerances (`tol(V) ≥ tol(E) ≥ tol(F)`), `TopologyJournal` evolution, cached body mass integrals, and byte-identical deterministic rebuilds. Shipped closures include extrude-to-limit (`next`, `through_all`, `up_to`, `ExtrudeThinWall`), exact 2D HLR splitting with curved silhouettes and `SurfaceEval` ray-surface occlusion, tangency SSI disambiguation, fuzzy tolerance, `general_fuse` / `general_fuse_many`, 3-wave cellular Boolean hardening (`harden-cellular-booleans`: periodic curved-face chained Booleans, `CurveDef::CylinderSeam` pcurves, eccentric revolved frustum cuts, non-manifold vertex-pinch refusals, seam-aligned tangent unions, blind cut pockets), industrial blends (overflow parting, `N ≥ 4` G1 corners, variable-radius rolling-ball canal fillets, chordal/tritangent fillets, conic continuity, asymmetric chamfers), fillet-preserving topology edits, hollow torus/swept tube primitives, and Class-A NURBS multi-patch G1/G2 concatenation, N-sided fill, guide sweep, and dissimilar-profile loft.
2. **Single-truth live Rust DSL, parametric workbench, Focus Mode & Studio rendering (`cadio-design` + `cadio-app`)**: One `# cadio-document 2` `Document Program` with first-class parameters and bindings (`! param`, `! bind`) drives the native `wgpu` 3D viewport (Native Shell `0.10.1` on macOS Apple Silicon, Linux x86-64, and Windows x86-64), an in-pane multi-line L1/L2/L3 `cadio-design` Rust DSL editor with Strict AST Ownership, `cadio lsp`, live numeric scrubbing, and rule-gated multi-SKU configurations (`! config`). Desktop UX ships progressive `Focus | Pro` workspace modes, on-canvas face push/pull and edge fillet/chamfer drag gizmos with AST write-back, direct 3D viewport `Revolute`/`Slider` mechanism dragging, ranged `#[param(range)]` live sliders, a Canvas-Native Agent Bar with 3D Ghost Preview for proposed patches, and a top-bar visual `Share` popover (360° Turntable / Motion Sweep / Section Cutaway GIFs + Studio RT PNG). Rendering includes dual-mode `wgpu` Studio RT progressive path tracing with embedded Apache-2.0 pure-WGSL OIDN UNetSmall neural denoising, OpenPBR dielectric/transmission transport (`glass`, `clear_acrylic`, etc.), and 120 FPS interactive 2-pass screen-space transmission.
3. **Associative assemblies, drawings, fabrication DFM, structural weldments & pure-Rust exchange (`cadio-exchange` + `cadio-app`)**: Associative geometric assembly mates (`coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, `slider`) with tree + pure-Rust closed-loop SO(3) solving, 3D pick-to-mate, assembly connectivity/floating-body linting, and kinematic sweep clash audits; exact kernel HLR orthographic, section, detail, and auxiliary views with 45° hatching, centerlines, toleranced datum dimensions, AWS A2.4 / ISO 2553 weld symbols, and title blocks (`hlr`); fabrication readiness with 3D-printing overhang/clearance & CNC machinability DFM rules (`observe.lint`, `--strict-dfm`), Z-sweep print preview with overhang face highlighting, and an initial **Structural Weldments** workbench (6 standard structural profiles, miter/butt trims, curved saddle coping, `Weldment::build` DSL, `observe.cut_list`, `examples/showcase/robot_chassis_weldment.rs`); and zero-vendor-runtime interchange across STL, unit-safe DEFLATE 3MF with materials/colors (`--export-3mf`), DXF R12, SVG 1.1 (2D profile import with provenance report + sheet export), glTF 2.0, Vector PDF 1.4 sheets, and STEP AP214/AP242 (rational `B_SPLINE_SURFACE`, `PCURVE`s, torus/revolution/extrusion, CAx-IF colors, assemblies, cross-unit scaling, and Check → Clean healing diagnostics).
4. **Agent-native engineering surface & systematic verification (`cadio-app`)**: Closed-schema typed commands (`324` registered tools verified 1-to-1 by `command_contract_matrix`) exposed identically across desktop gestures, headless CLI (`cadio run`, `cadio eval`), Unix socket (`cadio agent`), and MCP (`cadio mcp`), paired with machine-checkable design rules (`MinWall`, `Mass`, `Fit`, DFM rules, interference checks, rule-gated exports). Verified across 6 consolidated `cadio-app` integration suites (`ui_ux`, `gpu_display`, `agent`, `dsl`, `modeling`, `benchmarks`), independent Open CASCADE STEP readback CI, and multi-body mechanical showcases (`radial_5_aircraft_engine.rs`, `v_twin_engine_4stroke.rs`, `robot_chassis_weldment.rs`) — **`329,130` `src/` LOC**, **`178,170` `tests/` LOC**, and **`3,206` `#[test]`** cases workspace-wide (`cadio-kernel` at `110,703` `src/` LOC).

### Honest Baseline Limits

- **Explicit kernel operator closures**: Per [kernel-roadmap.md](../kernel-roadmap.md) and each module's refusal contracts, `general_fuse` / `general_fuse_many` / `blend` / `fillet_variable` / `draft` / `direct` / `recognition` / `heal` / `fairing` / `subd` / `mold` / `routing` / `pmi` / `cam` / `fea::modal` operate strictly within their documented analytic, NURBS, and tolerance closures and emit structured `KernelError::Unsupported` (or domain-typed) refusals outside them. Wave 2B (`2026-12-25-deliver-wave2-unified-boolean-and-blends`, `#401`, `#406`, `#410`, `#411`) completed M3 legacy Boolean retirement (`#143`), simultaneous **N-body cellular partitioning**, regular watertight **NURBS–NURBS boolean trimming**, general rolling-ball **face-to-face blends**, mixed-valence `N >= 3` vertex setbacks, and continuous 3D RMF sweep twist/scale laws; Wave 3D (`2026-12-26-deliver-wave3-step-corpus-and-windows`, `#420`, `5bc78aac`) closed curved imported-STEP secondary edge fillets (`bored-bspline-cap.step` holed trim & `single_solid.step`, verified via live OCCT 7.9 readback), Check → Clean `PCURVE` repair, STEP basis-curve/unit closures, and a 110-case clean-provenance dirty-STEP regression corpus; and Wave 4 (`2026-12-28-deliver-wave4-class-a-surfacing-and-verticals` + `2026-12-28-deliver-wave4-mbd-pmi-and-large-scale-interfaces`, `#421`, `#423`, `#425`, `#422`) landed pure-Rust G2/G3 variational NURBS fairing & surface continuity matching, Catmull-Clark Sub-D ↔ NURBS watertight solids, Mold & Castings core/cavity splitting, `Sketch3D`-based Piping/Wire Routing, semantic ISO/ASME/GB MBD/PMI with STEP AP242 round-trip and DXF/SVG 2D drawing import, 2.5D/3-axis/indexed `3+2` 5-axis CAM with RS-274 G-code, and pure-Rust TET4/TET10 conceptual modal CAE (`early_warning_only: true`). Self-intersecting 3D shell offset recovery, singular tangent-surface overlap Booleans, bore-invading or macroscopically open dirty-STEP topologies, simultaneous continuous 5-axis CAM, and nonlinear/multi-physics FEA/CFD remain explicitly out of closure and refused by name.
- **Platform & scale gaps**: Native desktop builds and v1 distribution cover **macOS (Apple Silicon), Linux (x86-64), and Windows (x86-64)** (`#417`, `71d26bc3`, `2026-12-26-deliver-wave3-step-corpus-and-windows`: `nsh-platform-windows = "=0.10.1"` host, pure-safe-Rust `127.0.0.1` loopback IPC, zero-interpreter PowerShell + ZIP installer verified under 9 interpreter traps with rollback, and `windows-latest` 12/12 CI qualification; Authenticode signing and physical-monitor D3D12/Vulkan smoke remain release-signing/hardware steps, and embedded `alan-app-sdk` remains Unix-only upstream). Wave 3A (`#414`, `2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch`) verified the **500–2,000+ occurrence** mid-scale assembly tier, and Wave 4D (`#425`, `b8e0c21c`, `2026-12-28-deliver-wave4-mbd-pmi-and-large-scale-interfaces`) extended scale to **10,000+ occurrences** via pure-safe-Rust (zero `unsafe`, zero `mmap`) content-addressed on-disk mesh streaming, bounded LRU resident RAM (`<= 25%` eager expansion), and hierarchical `StreamingBvh` 6-plane frustum/LOD culling with bit-identical BOM and world-AABB parity — leaving 100k+ distributed multi-host streaming as the remaining extreme-scale tier.
- **Remaining Stage 1–3 product horizon**: Advanced **Sheet Metal** beyond MVP (hems, jogs, lofted bends, forming tools), native proprietary interchange formats (**DWG / RVT / IFC**, explicitly out of scope / refused upfront), 3D curves constrained onto arbitrary trimmed NURBS surfaces, dynamic rigid-body physics/friction simulation, scaling dirty-STEP healing beyond the 110-case clean-provenance regression corpus toward 1,000s of third-party fixtures, full multi-physics CFD/thermal/nonlinear & multi-part FEA (beyond single-part early-warning static/modal estimates), simultaneous continuous 5-axis gouge-free CAM & machine-specific post-processors, and 100k+ distributed assembly streaming remain staged work.

### Stage 1 Graduation Scorecard (verified)

The five Stage 1 OpenSpec changes `wave35-stage1-step-interop` (`cadio-exchange` + `cadio-kernel`), `wave36-stage1-kernel-closure` (`cadio-kernel` + `cadio-app`), `wave37-external-subassemblies` (`cadio-model` + `cadio-app`), `wave38-production-drawings` (`cadio-model` + `cadio-kernel` + `cadio-exchange`) and `wave39-stage1-graduation` are validated by `just spec-check` with 0 errors, and each closure is measured by one end-to-end benchmark in [`docs/benchmarks.md`](../benchmarks.md):

| Stage 1 closure | Verified capability | Boundary that remains |
| --- | --- | --- |
| Exchange (`wave35` + `#369/#380`, `#420`, `#422`) | STEP AP214/AP242 round-trip (`TRIMMED_CURVE`/`COMPOSITE_CURVE`/`SURFACE_CURVE`/`OFFSET_CURVE_3D`, `CONVERSION_BASED_UNIT`, structured Check → Clean `PCURVE` repair, 110-case clean-provenance dirty-STEP corpus with 0 panics, 27/27 live OCCT 7.9 readback, and lossless AP242 semantic PMI round-trip across all 8 GD&T characteristics + `MMC`/`LMC` + datum frames), unit-safe DEFLATE 3MF with materials, SVG/DXF profile & 2D drawing sheet import (with explicit unmapped-entity provenance diagnostics) | Scaling dirty-STEP healing beyond 110 cases toward 1,000s of third-party fixtures; native DWG/RVT/IFC remain out of scope (DXF/SVG-first) |
| Kernel (`wave36` + `#385–#387`, `#406`, `#410`, `#411`, `#420`) | Single-pipeline `fuse` Booleans (`#143` retired), simultaneous N-body cellular partition, watertight NURBS–NURBS trimming, periodic curved-face chained Booleans, blind cut pockets, seam-aligned tangent unions, `seed_edge` + `tangent_chain` & general rolling-ball face-to-face blends, mixed-valence `N >= 3` vertex setbacks, curved imported-STEP secondary edge fillets (`bored-bspline-cap.step` holed trim & `single_solid.step`), continuous 3D RMF sweep laws, curved `doc.shell` | Self-intersecting 3D shell offset recovery, singular tangent-surface overlap Booleans, and bore-invading or macroscopically open dirty-STEP edits (explicitly refused) |
| Sub-assemblies (`wave37` + `#414`, `#415`, `#425`) | `doc.link_component` + `doc.reload_links` with BOM rows naming `source_path`, editable leaf files, undoable reloads, verified 500–2,000+ mid-scale assembly instancing/LOD/virtual-tree/incremental-rebuild tier, coupled `Gear`/`RackAndPinion`/`CamFollower`/`LimitDistance`/`LimitAngle` + `flexible: true` sub-assembly solving, and **10,000+ out-of-core assembly streaming** (`<= 25%` eager RAM, BVH frustum/LOD culling, bit-identical BOM/world-AABB parity) | 100k+ distributed assembly streaming and dynamic time-domain physics/friction simulation |
| Drawings (`wave38` + `#377`, `#408`, `#422`) | `doc.create_drawing_sheet` with orthographic/section/detail/auxiliary/break views, associative BOM balloons, toleranced datum dimensions re-measured from live B-Rep, AWS A2.4 / ISO 2553 weld symbols, semantic ISO/ASME/GB MBD/PMI validation & 2D view projection, resolved DXF/SVG/Vector-PDF sheets, and DXF R12/R2010 + SVG 1.1 2D drawing import with unmapped-entity diagnostics | Full multi-sheet GD&T tolerance-stackup automation and native DWG import (explicitly refused) |
| Sketch closure (`wave39` + `#337/#379`, `#414`, `#416`) | `sketch.extend` / `sketch.fillet` / `sketch.chamfer`, `SketchSystem2` coupled constraints, Focus Sketch on Face, live snap cue and DOF state, constrained 3D Sketch (`SketchSystem3` + `sketch3d_wire` + 6 typed commands), and quantified TNP survival gate (`tnp_bench`, zero silent jumps) | 3D curves constrained on arbitrary trimmed NURBS surfaces and guaranteed associative sketch projection across arbitrary upstream face splits |

`crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` holds all eight benchmarks (three saved `examples/benchmarks/*.cadio` documents plus five Stage 1 graduation parts authored in memory), and every one asserts on real geometry, BOM rows, or written files inside an isolated `TempDir`.

## 2. Competitive Landscape Matrix

| Dimension | Cadio Baseline (`2026-12-25`) | Open-Source CAD (FreeCAD / CadQuery / OpenSCAD) | Modern CAD (Shapr3D / Onshape) | Industrial Heavyweights (SolidWorks / CATIA / NX) |
| --- | --- | --- | --- | --- |
| **B-Rep Kernel** | Deterministic pure Rust (`cadio-kernel`, `110.7k` LOC baseline): analytic + NURBS + `PCurve`; unified `fuse` (`#143` retired), simultaneous N-body cellular partition, watertight NURBS–NURBS trimming, 3-wave cellular boolean hardening, general rolling-ball face-to-face & mixed-valence setback `blend`, `heal`, `recognition`, `wall`, curved `mass` / exact `gap` | OCCT (broad operators; heavy legacy TNP/tolerance debt) | Mature commercial B-Rep core | Industrial commercial B-Rep kernels (decades of long-tail robustness) |
| **Modeling Features** | Parametric solids, Revolve, Extrude-to-limit, Edge-chain/Variable/Chordal/Tritangent/Face-to-Face Fillet, Mixed-Valence `N >= 3` Vertex Setbacks & Chamfer, Shell, Unified N-Body Boolean/`general_fuse`, Hole, Mirror, Patterns, Datums, Draft, 3D RMF Sweep (with continuous twist/scale `SweepLaw`), Dissimilar Loft, Hollow Tubes, Direct Face Modeling, Defeature, Configs, DFM Lint, **Class-A G2/G3 Variational Fairing, Surface Matching & Catmull-Clark Sub-D ↔ NURBS** (`#423`), **Structural Weldments**, **Built-In Standard Parts**, **Sheet Metal MVP**, **Mold & Castings** (draft/undercut, parting, shrinkage, core/cavity split), **Piping / Wire Routing** (`#421`), **2.5D/3-Axis/Indexed 5-Axis CAM** & **Conceptual Modal CAE** (`#425`) (advanced Sheet Metal hems/jogs, continuous 5-axis CAM & nonlinear/multi-physics CAE pending) | Full parametric solids, patterns, sweeps, lofts, sheet metal, surfacing | Full parametric + direct push-pull modeling (Shapr3D) | Complete solids, Class-A surfacing, sheet metal, molds, weldments, routing |
| **2D / 3D Sketch** | 2D Sketcher (`SketchSystem2` coupled constraints, arcs, splines, 3D edge projection, patterns, `extend`/`fillet`/`chamfer`, Focus Sketch on Face) + **Constrained 3D Sketch** (`SketchSystem3`: `Line3D`/`Arc3D`/`Spline3D`, 10 3D constraints, direct sweep/tube/weldment/routing spine wiring, `#416`, `#421`; 3D curves on arbitrary NURBS surfaces pending) | Full 2D Sketcher (arcs, splines, external geometry, formulas) | Auto-inferred constraints + expressions | Complete 2D/3D sketches + equations + design tables |
| **Assembly** | Associative mates (tree + coupled multi-loop active-set solver with `Gear`/`RackAndPinion`/`CamFollower`/`LimitDistance`/`LimitAngle`, `flexible: true` sub-assemblies, pure-Rust Jacobian SVD `OverConstraintReport`, 3D pick-to-mate, direct viewport joint drag, `#415`), patterns, BOM, Fit/interference/connectivity lint, cross-file `doc.link_component`, verified **500–2,000+ mid-scale tier** (`#414`), and **10,000+ out-of-core streaming/LRU disk cache & BVH frustum/LOD culling** (`<= 25%` eager RAM, exact BOM/bounds parity, `#425`; **100k+ distributed streaming pending**) | Constraint-based assemblies | Full Mates, kinematics, multi-part studios | 10k–100k+ part large assemblies, LOD/lightweight mode, motion simulation |
| **2D Drawings** | Exact `hlr` ortho/section/detail/auxiliary/break views (45° hatch, centerlines, toleranced datum dims, associative BOM balloons, AWS A2.4 / ISO 2553 weld symbols, Cut Lists), **semantic ISO/ASME/GB MBD/PMI** validation & view projection (8 GD&T characteristics, `MMC`/`LMC`), interactive 2D drawing view, DXF R12/R2010 + SVG 1.1 **2D drawing import** with unmapped-entity provenance diagnostics, DXF/SVG/Vector PDF 1.4 export (`#422`; native DWG refused) | TechDraw (ortho/section views, annotations, DXF/PDF) | Full 2D drawings + GD&T + DWG/DXF | Complete ISO/ASME/GB drafting + MBD/PMI |
| **Data Exchange** | STEP AP214/AP242 (rational NURBS, `PCURVE`, torus/revolution, `TRIMMED_CURVE`/`COMPOSITE_CURVE`/`SURFACE_CURVE`/`OFFSET_CURVE_3D`, `CONVERSION_BASED_UNIT`, CAx-IF colors, assemblies, **lossless AP242 semantic PMI round-trip**, Check → Clean `PCURVE` repair, 110-case dirty-STEP corpus & 27/27 live OCCT 7.9 readback, `#420`, `#422`), STL, DEFLATE 3MF with materials, DXF R12/R2010 & SVG 1.1 (profile + 2D drawing import & sheet export), glTF 2.0, PDF, **ISO 6983 RS-274 G-code** (`#425`) (**DWG/RVT/IFC out of scope; 1,000s-fixture dirty-STEP corpus pending**) | STEP AP203/214/242, IGES, STL, 3MF, DXF, SVG, glTF | STEP, IGES, X_T, 3MF, DXF, DWG, USDZ | Broad native/neutral translators + dirty geometry healing |
| **Code & AI Workflow** | **Native** (live AST-preserving L1/L2/L3 Rust DSL editor, `cadio lsp`, `! param` + `! config`, `#[param(range)]` sliders, Canvas-Native Agent Bar + 3D Ghost Preview, 324 typed commands over socket + MCP, rule/DFM-gated exports) | Split workflow (macros or headless scripts without live 3D UX) | FeatureScript extensions (Onshape); script-light (Shapr3D) | Legacy C#/VBA/C++ APIs; not document-program native |
| **UX, Rendering & Platforms** | Native Shell 0.10.1 + `wgpu` on **macOS (Apple Silicon), Linux (x86-64) & Windows (x86-64)** (`#417`: `nsh-platform-windows` host, pure-safe-Rust loopback IPC, v1 ZIP/PowerShell zero-interpreter installer, `windows-latest` CI; `Focus | Pro` modes, on-canvas push/pull & edge gizmos, Studio RT with built-in WGSL OIDN denoiser & OpenPBR glass/acrylic transmission, 120 FPS interactive transmission, Share GIF/RT popover; `wasm32` core preview `#396`; **Authenticode signing & full interactive browser app pending**) | Fragmented Qt + Python + OCCT UI (Win/Mac/Linux) | Fluid modern viewport (Shapr3D, Win/Mac/iPad) / zero-install web (Onshape) | Mature Windows/Linux desktop UI; heavy footprint |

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

Once Stage 1 closes everyday modeling and fabrication gaps, competition shifts to modeling fluidity, rendering craft, mid-scale assembly reliability, platform reach, extensibility, and human–agent collaboration:

1. **Direct / Synchronous Push-Pull Modeling & Co-Editing**: On-canvas face push/pull, edge fillet/chamfer drag with AST write-back, `Focus | Pro` workspace modes, Canvas-Native Agent Bar with 3D Ghost Preview, direct 3D viewport joint dragging, occurrence-level GPU ID-buffer picking + viewport **Pin-to-Agent** spatial annotations, and atomic multi-view `observe.review_sheet` have shipped (`2026-12-25-deliver-agent-native-direct-ux`, `2026-12-25-deliver-interactive-coediting-loop`, `#356–#360`, `#372–#383`, `#394–#395`). Remaining in this pillar: local blend regeneration after arbitrary direct face replacements.
2. **Real-Time Viewport Craft & Surface Diagnostics**: PBR presets, HDRI studio lighting, soft ground shadows, embedded pure-WGSL OIDN neural denoiser, OpenPBR dielectric/transmission transport (`glass`/`clear_acrylic`), 120 FPS 2-pass screen-space transmission (`#257–#319`), and display-only real-time `wgpu` **Zebra reflection stripes** + exact `SurfaceEval` **Curvature Comb** diagnostics (`view.zebra`, `view.curvature_comb`, `2026-12-25-deliver-wave2-engineering-workbenches`, `#405`) have shipped. Remaining: richer implicit sketch constraint inference.
3. **Built-In Standard-Parts Library & Custom Feature Ecosystem (Cadio's FeatureScript Equivalent)**: The curated, deterministic `cadio-design::standard` **Standard Parts & Engineering Features** library — ISO metric fasteners, exact `cadio_kernel::thread` helical threads (and cosmetic mode), `cadio_kernel::gear` involute spur/helical gears, rolling bearings, and `2020`/`3030`/`4040` aluminum T-slot extrusions — shipped (`2026-12-25-deliver-wave2-engineering-workbenches`, `#407`), and **Custom Feature Packages** ([`2026-12-30-deliver-custom-feature-packages`](../../openspec/changes/archive/2026-12-30-deliver-custom-feature-packages/proposal.md), `#499`) ship first-class open-source `.rs` DSL feature packages (`cadio.dsl/mounting_gusset`) plus an optional zero-import sandboxed `.wasm` compute backend (`wasmi`, `cadio.wasm/finned_heatsink`) sharing one unified `CustomFeatureSchema`, `doc.register_custom_feature`, Focus Create one-click insert, Adaptive Context Rail `Edit Feature`, and Focus Inspector live parameter editing with bounds validation and undo/redo.
4. **Sheet Metal MVP & Workshop Drawing Polish**: Both the **Sheet Metal MVP** (`doc.sheet_base_flange`, `doc.sheet_edge_flange` with K-factor / bend allowance / bend deduction, `doc.sheet_corner_relief`, `observe.sheet_metal`, `cadio-design::sheet_metal`, and layered flat-pattern DXF R12 export via `doc.export_flat_pattern_dxf`, `#403`) and workshop drafting polish (**associative assembly BOM callout balloons** synchronized with `observe.bom` and **orthographic Break Views** preserving true unshortened B-Rep dimensions across the 2D workbench and SVG/PDF/DXF, `#408`) have shipped (`2026-12-25-deliver-wave2-engineering-workbenches`). Remaining: detail/section styling refinement and Stage 3 progressive sheet metal / GD&T expansion. Keep DXF R12/R2010 as the primary 2D exchange target; proprietary DWG remains explicitly out of scope unless backed by an open, clean-provenance specification.
5. **Mid-Scale Assembly Benchmark Tier (500–2,000+ Components), Coupled Constraints, 3D Sketch & TNP Survival Gate**: Shipped (`2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch`, `#414`, `#415`, `#416`):
   - **500–2,000+ mid-scale assembly tier & quantified TNP survival gate (`#414`)**: Shared `DefinitionId` GPU mesh instancing (`<= 15%` vertex bytes on 1,000 occurrences of `<= 25` definitions), screen-size `LodTier::{Coarse, Medium, Fine}` bucketing with exact `(occurrence_id, face_owner)` GPU picking, virtualized assembly tree (`tree_virtual.rs`), incremental dirty-dependency rebuild cache (`rebuild_cache.rs`, bit-identical BOM/bounds/clash parity), 500/2,000-occurrence benchmarks (`mid_scale_assembly.rs`), and the `>= 25`-scenario quantified TNP survival gate (`tnp_bench.rs`, `silent_wrong_jumps == 0`, explicit ambiguity/deletion refusals).
   - **Coupled multi-loop mechanical constraints & SVD diagnostics (`#415`)**: Pure-Rust primal-dual active-set coupled solver for `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle` mates, `flexible: bool` sub-assembly pose propagation, Jacobian SVD `OverConstraintReport` (`observe.assembly_constraints`), and lossless `cadio-design` DSL lifting.
   - **Constrained 3D Sketch (`#416`)**: `Sketch3D` (`Line3D`, `Arc3D`, `Spline3D`, 10 3D constraints), pure-Rust `SketchSystem3` solver with 2-row collinearity Jacobians, direct sweep/hollow-tube/spatial-weldment spine wiring (`sketch3d_wire.rs`), lossless `cadio-design::sketch3d` DSL lifting, six typed commands (`doc.create_sketch_3d`, `sketch3d.add_*`, `sketch3d.constrain`, `observe.sketch_3d`), and GPU 3D wireframe overlay. Remaining: Stage 3 out-of-core 10k–100k+ streaming, dynamic rigid-body physics/friction integration, and 3D curves constrained onto arbitrary trimmed NURBS surfaces.
6. **Configurations, Git-Native Collaboration & Early-Warning CAE**: Multi-SKU `! config` variants, the `cadio merge-driver` foundation, and early-warning single-part linear-elastic static FEA + viewport stress heatmap (`observe.stress_estimate`, `2026-12-25-deliver-simulation-and-web-preview`, `#397`) have shipped; deepen conflict-aware 3-way semantic CAD diff/merge review annotations without cloud lock-in and extend CAE toward multi-part / modal conceptual studies.
7. **Platform Reach — Windows Native Desktop & Optional `wasm32` Browser Showcase**:
   - **Windows native desktop & distribution — Shipped (`2026-12-26-deliver-wave3-step-corpus-and-windows`, `#417`, `71d26bc3`)**: Native Windows desktop host (`shell_nsh/windows.rs`, `nsh-platform-windows = "=0.10.1"`), pure-safe-Rust `127.0.0.1` loopback TCP + bearer-token local IPC (`agent/transport.rs`), v1 distribution (`tools/cadio-installer/src/windows.rs`, `scripts/package-windows.py`, `scripts/install.ps1` verified under 9 failing interpreter traps with failure-injection rollback), and `windows-latest` CI qualification (12/12 CI checks PASS). Remaining: Authenticode release signing and physical-monitor D3D12/Vulkan smoke (embedded `alan-app-sdk` remains Unix-only upstream).
   - **Full `wasm32` Browser Workbench — Shipped (`2026-12-30-deliver-cadio-web-nsh`, `#493`, `#498`)**: Pure-Rust core crates (`cadio-model`, `cadio-kernel`, `cadio-design`) compile cleanly to `wasm32-unknown-unknown` (`just wasm-check`, `#396`), and `cadio-app` (`--features nsh-web`) now compiles the full Focus UI + `wgpu` 3D viewport on `nsh-platform-web = "=0.11.0"` (`just web-check`, `just web-build`) with `[profile.wasm-release]` shrinking `cadio_app.wasm` from `69.97 MiB` raw (`18.74 MiB` gzip) to `23.97 MiB` raw (`8.87 MiB` gzip, `7.22 MiB` brotli-9, `6.33 MiB` brotli-11 — within Cloudflare's `25 MiB` static asset cap) alongside Worker-first `/app/` COOP/COEP + streaming release-CDN delivery and automated rolling `web-app` release publishing via `.github/workflows/release-web-app.yml` ([`docs/evidence/web-app-wasm-bundle.md`](../evidence/web-app-wasm-bundle.md)), preserving native desktop performance as primary.

## 5. Stage 3 — Industrial Heavyweight Horizon (SolidWorks / CATIA / NX)

Closing the gap to Tier-1 industrial suites requires multi-year accumulation across mathematical depth, dirty-data resilience, vertical processes, and massive scale (within the deliberate boundaries in [vision.md](vision.md#deliberate-omissions): no hosted PDM replacement, no cloud-only geometry, no vendor CAD runtimes):

1. **Industrial Long-Tail B-Rep Robustness & Dirty-STEP Healing**: Legacy boolean path retirement (`#143`, `#406`), **simultaneous N-body cellular partitioning** and regular watertight **NURBS–NURBS boolean trimming** (`#410`), and general rolling-ball **face-to-face blends**, mixed-valence `N >= 3` vertex setbacks, and continuous 3D RMF **sweep twist/scale laws** (`#411`) have shipped (`2026-12-25-deliver-wave2-unified-boolean-and-blends`), and Wave 3D (`2026-12-26-deliver-wave3-step-corpus-and-windows`, `#420`, `5bc78aac`) landed the clean-provenance **110-case dirty-STEP regression corpus** across 10 defect/entity categories (`0` panics, `27/27` live OCCT 7.9 readback), STEP basis-curve/unit closures (`TRIMMED_CURVE`/`COMPOSITE_CURVE`/`SURFACE_CURVE`/`OFFSET_CURVE_3D`, `CONVERSION_BASED_UNIT`), structured Check → Clean `PCURVE` repair (`heal/pcurve_repair.rs`), and curved imported-STEP secondary edge fillets (`bored-bspline-cap.step` & `single_solid.step`). Remaining in this pillar: self-intersecting 3D shell offset recovery, singular tangent-surface overlap Booleans, and scaling automated dirty-STEP sewing/healing beyond 110 cases toward 1,000s of real-world third-party fixtures.
2. **Class-A Free-Form Surfacing — Wave 4A Landed (`2026-12-28-deliver-wave4-class-a-surfacing-and-verticals`, `#423`, `9ab47af3`)**:
   - Capabilities: Pure-Rust variational NURBS curve/surface fairing (`C0`/`G1`/`G2` boundary locks + `delta_max` + Curvature Comb smoothness), quantitative G1/G2/G3 surface continuity matching across analytic and NURBS joins (`match_surface_continuity`, `observe.surface_continuity`), Catmull-Clark Sub-D ↔ NURBS watertight validated B-Rep solids (`subd_to_nurbs_body`, `nurbs_to_subd_cage`), Coons/Gordon and N-sided patches, and real-time viewport Zebra stripes + `SurfaceEval` Curvature Combs (`#405`). Remaining: multi-patch simultaneous global G3 fairing networks and arbitrary non-quad T-spline workflows.
   - **Independent Engineering Boundary ([provenance.md](../provenance.md))**: Operator taxonomy and architectural separation (fairing vs. topological match vs. healing vs. surface interrogation) follow standard CAGD literature, and outputs are validated against closed-form mathematics and geometric invariants. Cadio is built purely in Rust atop `M1`–`M4` B-Rep and NURBS foundations (`M2`) without proprietary vendor runtimes.
3. **Deep Vertical Manufacturing Workbenches — Wave 4B & 4C Landed (`#421` `839c5884`, `#422` `2d8c1b43`)**: **Mold & Castings** (exact pull-direction draft/undercut analysis, parting lines/surfaces, isotropic/anisotropic shrinkage, `general_fuse` core/cavity split with closed-form volume conservation), **`Sketch3D`-based Piping / Wire Routing** (`min_bend_radius` refusal, `Elbow`/`Tee`/`Flange` fittings, bundle diameter packing, `observe.routing_bom`, clash/bend verification), and **semantic ISO/ASME/GB MBD/PMI** (all 8 GD&T characteristics, `MMC`/`LMC`, live B-Rep validation, SVG/PDF/DXF sheet projection, lossless STEP AP242 round-trip) plus **2D Drawing Import** (DXF R12/R2010 + SVG 1.1 into `DrawingSheet` with unmapped-entity provenance diagnostics; `.dwg` refused upfront) have shipped alongside **Sheet Metal MVP** (`#403`) and **Structural Weldments** (`#362`). Remaining: advanced **Sheet Metal** beyond MVP (hems, jogs, lofted bends, forming tools), expanded multi-member weldment gussets/end-caps, and native DWG/RVT/IFC (explicitly out of scope).
4. **Large-Assembly Scale & Downstream Integration — Wave 4D Landed (`#425` `b8e0c21c`)**: Pure-safe-Rust (zero `unsafe`, zero `mmap`) **10,000+ out-of-core assembly streaming** with content-addressed disk caching, bounded LRU resident RAM (`<= 25%` eager expansion), and hierarchical `StreamingBvh` 6-plane frustum/LOD culling with bit-identical BOM/world-AABB parity, neutral **2.5D / 3-axis ball-end / indexed `3+2` 5-axis CAM** toolpaths with exact B-Rep gouge & closed-form scallop checks plus deterministic ISO 6983 RS-274 G-code export, and pure-Rust **TET4/TET10 conceptual modal CAE** (`<= 3%` Euler-Bernoulli cantilever 1st bending mode, `early_warning_only: true`, `observe.modal_estimate`) have shipped. Remaining: **100k+ distributed assembly streaming**, full multi-physics CFD / thermal / nonlinear & multi-part FEA, simultaneous continuous 5-axis gouge-free CAM & machine-specific post-processors, and industrial standard-parts catalog federation.

## 6. OpenSpec Coverage Map (`2026-12-31`)

Every cross-crate capability gap maps either to an active OpenSpec change or to a scoped next-wave candidate:

| Status | Track / Gap | Spec / Reference |
| --- | --- | --- |
| **Recently archived** | Fabrication DFM, 3MF DEFLATE & 2D import; Structural Weldments; 3-Wave Cellular Boolean Hardening; Agent-Native Direct UX (`Focus \| Pro`, Ghost Preview, Direct Gizmos, Share); Interactive Co-Editing Loop (`#394`–`#395`); Early-Warning Static FEA, Direct Viewport Joint Drag & Core `wasm32` Preview (`#396`–`#397`); Wave 2A Engineering Workbenches (`#403`, `#405`, `#407`, `#408`); Wave 2B Unified Booleans & Blends (`#401`, `#406`, `#410`, `#411`); Wave 3A–3C Scale, Constraints & 3D Sketch (`#414`, `#415`, `#416`); Wave 3D–3E Dirty-STEP Corpus & Windows Native Desktop (`#417`, `#420`); **Wave 4A–4B Class-A Surfacing & Verticals** (variational NURBS curve/surface fairing, G1/G2/G3 continuity matching, Catmull-Clark Sub-D ↔ NURBS `#423` `9ab47af3`; Mold & Castings core/cavity split and `Sketch3D`-based Piping/Wire Routing `#421` `839c5884`); **Wave 4C–4D MBD/PMI, 2D Drawing Import & Large-Scale Interfaces** (semantic ISO/ASME/GB MBD/PMI, STEP AP242 round-trip & DXF/SVG 2D drawing import `#422` `2d8c1b43`; pure-safe-Rust 10k+ out-of-core assembly streaming/LOD, 2.5D/3-axis/indexed 5-axis CAM + RS-274 G-code & pure-Rust TET4/TET10 conceptual modal CAE `#425` `b8e0c21c`); **Real-Time Interactive Studio RT** (Wave 2 screen-space motion vectors, SVGF denoising & zero-raster-fallback orbit `#393` `779bb792`; Wave 3 two-level TLAS/BLAS hardware instancing, 3-pass ReSTIR DI & macOS native interop assessment `#399` `6be14817`; CPU software adapters/section planes keep rasterizer interaction and single-device zero-copy Metal ray-query awaits upstream `nsh-engine` opt-in); **Agent Benchmark Scorecards Binding** (`#459`–`#465`, `#476`–`#477`, live v4 30×3 scorecard in [agent-bench-30-live-compare-v4.md](../evidence/agent-bench-30-live-compare-v4.md)); **Verified Cylindrical Wall Measurements** (`#497`); **Full Cadio WebAssembly Workbench (`nsh-platform-web`)** (`#493`, `#498`, [web-app-wasm-bundle.md](../evidence/web-app-wasm-bundle.md)); **Unified Custom Feature Packages (`.rs` DSL + sandboxed `wasmi` `.wasm`)** (`#499`); **Flush Drill-End Classification** (`#475`); **Bounded Circular Tangency Clipping** (`#504`); **Exact STEP `HYPERBOLA` Conic Closure** (`#507`, `74/74` Stage 1/3/4 across `wild-step` + `open-hardware-step`); **Gearbox Blend Lab & Blend Intent Evaluation** (`#208`, `#471`, [gearbox-blend-lab.md](../evidence/gearbox-blend-lab.md)) | `openspec/changes/archive/2026-12-{25,26,28,29,30,31}-*` ([wave 2A](../../openspec/changes/archive/2026-12-25-deliver-wave2-engineering-workbenches/proposal.md), [wave 2B](../../openspec/changes/archive/2026-12-25-deliver-wave2-unified-boolean-and-blends/proposal.md), [wave 3A–3C](../../openspec/changes/archive/2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch/proposal.md), [wave 3D–3E](../../openspec/changes/archive/2026-12-26-deliver-wave3-step-corpus-and-windows/proposal.md), [wave 4A–4B surfacing & verticals](../../openspec/changes/archive/2026-12-28-deliver-wave4-class-a-surfacing-and-verticals/proposal.md), [wave 4C–4D MBD/PMI & large-scale interfaces](../../openspec/changes/archive/2026-12-28-deliver-wave4-mbd-pmi-and-large-scale-interfaces/proposal.md), [real-time Studio RT](../../openspec/changes/archive/2026-12-28-deliver-realtime-studio-rt/proposal.md), [benchmark scorecards](../../openspec/changes/archive/2026-12-29-bind-agent-benchmark-scorecards/proposal.md), [web-nsh](../../openspec/changes/archive/2026-12-30-deliver-cadio-web-nsh/proposal.md), [custom-feature-packages](../../openspec/changes/archive/2026-12-30-deliver-custom-feature-packages/proposal.md), [allow-flush-drill-ends](../../openspec/changes/archive/2026-12-31-allow-flush-drill-ends/proposal.md), [clip-circular-tangency](../../openspec/changes/archive/2026-12-31-clip-circular-tangency/proposal.md), [support-step-hyperbola-conic](../../openspec/changes/archive/2026-12-31-support-step-hyperbola-conic/proposal.md), [evaluate-blend-intent](../../openspec/changes/archive/2026-12-31-evaluate-blend-intent/proposal.md)) |
| **Active (historical origin)** | Original K0–K3 precise kernel origin spec (superseded for M1–M5 planning by [kernel-roadmap.md](../kernel-roadmap.md); retained for source doc links and open evidence items) | [`deliver-precise-kernel`](../../openspec/changes/deliver-precise-kernel/tasks.md) |
| **Next-wave candidates (not yet drafted)** | Gearbox Blend Lab Phase 2 (physical housing/mass validation & remaining rib-to-boss/split-circle/island-rib kernel closures); Advanced Sheet Metal beyond MVP (hems, jogs, lofted bends, forming tools); full multi-physics CFD / thermal / nonlinear & multi-part FEA; simultaneous continuous 5-axis gouge-free CAM & machine-specific post-processors; 100k+ distributed assembly streaming; dynamic rigid-body physics/friction simulation; native DWG/RVT/IFC remain explicitly out of scope | [gearbox-blend-lab.md](../evidence/gearbox-blend-lab.md) · [kernel-roadmap.md](../kernel-roadmap.md#7-verified-progress-snapshot-2026-12-25-main) · Stages 2–3 above |

## 7. Execution Guardrails

- **No capability claims without evidence** ([vision.md](vision.md), [kernel-roadmap.md](../kernel-roadmap.md)): Every promoted operator requires deterministic construction proofs, mathematical invariant/closed-form tests, and explicit structured refusals outside its closure.
- **Keep core independent** ([architecture.md](../architecture.md)): Format adapters live in `cadio-exchange`, geometric algorithms in `cadio-kernel`, presentation in `cadio-viewer`, authored Rust DSL/rules in `cadio-design`, and host UX in `cadio-app`.
- **Gate observable contracts with OpenSpec**: Cross-crate behavior and desktop workflows require an OpenSpec delta validated with `just spec-check`.

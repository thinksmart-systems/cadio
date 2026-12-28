# Proposal: Wave 4A–4B — Class-A G2/G3 Variational Fairing, Sub-D <-> NURBS Surfacing, Mold & Castings, and Piping / Wire Routing Workbenches

## Why

Cadio's verified baseline (`origin/main`, `e3da5b2`) delivers deterministic pure-Rust B-Rep and NURBS foundations, real-time Zebra reflection stripes and exact `SurfaceEval` Curvature Combs (`#405`), unified cellular Booleans (`general_fuse` / `general_fuse_many`, `#406`, `#410`), industrial blends (`#411`), Sheet Metal MVP (`#403`), Structural Weldments, and constrained 3D Sketch (`SketchSystem3`, `sketch3d_wire`, `#416`). Advancing into Stage 3 industrial surfacing and vertical manufacturing exposes two cross-crate capability gaps:

1. **Class-A Free-Form Surfacing & Sub-D Interop (Track 4A)**: Cadio currently supports multi-patch G1/G2 NURBS concatenation (`nurbs_ops::concatenate_surfaces_u`), N-sided fill, and display-only curvature/zebra diagnostics, but lacks variational curve/surface fairing under deviation and boundary continuity constraints, boundary surface matching up to **G2/G3 curvature-derivative continuity** across analytic and NURBS edges, and bidirectional **Catmull-Clark Sub-D <-> NURBS** conversion stitched into watertight validated B-Rep solids.
2. **Deep Vertical Manufacturing Workbenches — Mold & Castings + Piping / Wire Routing (Track 4B)**:
   - **Mold & Castings**: `cadio-kernel::draft` tilts selected planar/cylindrical faces directly, but engineers lack exact pull-direction draft-angle and undercut analysis (`analyze_draft_undercuts`), parting-line extraction, ruled/radiate parting surface construction, isotropic/anisotropic shrinkage compensation, and watertight core/cavity mold-block splitting via `general_fuse` with closed-form volume conservation.
   - **Piping / Wire Routing**: Wave 3C landed constrained 3D sketches (`Sketch3D`), but engineers still need a dedicated 3D pipe and wire-harness routing workbench layered directly onto `Sketch3D` with strict `min_bend_radius` refusal, standard elbow/tee/flange fittings, multi-wire bundle diameter calculation, exact pipe-spool and wire cut-list BOMs (`observe.routing_bom`), and clash/bend verification.

## What Changes

This change delivers two parallelizable, strictly non-overlapping Wave 4 tracks across `cadio-model`, `cadio-kernel`, `cadio-design`, and `cadio-app`:

- **Track 4A — Class-A G2/G3 Variational Fairing & Sub-D <-> NURBS Surfacing (`cadio-model` + `cadio-kernel` + `cadio-design` + `cadio-app`)**:
  - Implement pure-Rust variational NURBS curve and surface fairing (`cadio-kernel::fairing`) minimizing bending energy (curves) and thin-plate energy (surfaces) subject to `C0`/`G1`/`G2` boundary constraints and a strict maximum point-wise deviation bound `delta_max`, verified by strict energy reduction and smooth `CurvatureComb` diagnostics.
  - Implement pure-Rust G1/G2/G3 surface boundary matching (`cadio-kernel::fairing::match_surface_continuity`) across analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) and `NurbsSurface` boundaries, quantitatively verified to `G1 <= 0.5 deg`, `G2` relative curvature error `<= 1%`, and `G3` curvature-derivative continuity.
  - Implement pure-Rust Catmull-Clark Sub-D <-> NURBS conversion (`cadio-model::subd`, `cadio-kernel::subd`): quad control cages convert to exact bicubic B-spline patches on regular quads (all four corners valence 4) plus G1-verified patches (`<= 0.5 deg`) around extraordinary vertices (`valence != 4`) stitched into a watertight `Body` passing `validate()`, alongside `nurbs_to_subd_cage` extraction.
  - Wire full `.cadio` persistence, `cadio-design::surfacing` Rust DSL builders + `eval_rust_dsl` + lossless `lift_document` round-trip, and typed commands (`doc.fair_curve`, `doc.fair_surface`, `doc.match_surface`, `doc.subd_to_nurbs`, `doc.nurbs_to_subd`, read-only `observe.surface_continuity`).

- **Track 4B — Mold & Castings + Piping / Wire Routing Workbenches (`cadio-model` + `cadio-kernel` + `cadio-design` + `cadio-app`)**:
  - **Mold & Castings (`cadio-model::mold`, `cadio-kernel::mold`, `cadio-design::mold`)**: Implement exact pull-direction draft-angle and undercut analysis (`analyze_draft_undercuts`), closed parting-line extraction, ruled/radiate parting surface construction, isotropic and anisotropic thermal shrinkage scaling, and watertight core/cavity mold-block splitting via `cadio_kernel::fuse::general_fuse` gated by closed-form volume conservation (`V_core + V_cavity + V_part == V_mold_block`).
  - **Piping / Wire Routing (`cadio-model::routing`, `cadio-kernel::routing`, `cadio-design::routing`)**: Layer directly on Wave 3C's `Sketch3D` (`cadio-model::sketch3d`, `cadio-kernel::sketch3d_wire`) to build 3D orthogonal and filleted pipe runs and multi-conductor wire harnesses with strict `min_bend_radius` refusal, standard `Elbow` / `Tee` / `Flange` fitting bodies, deterministic harness bundle diameter calculation, exact pipe-spool and wire cut-list BOM (`observe.routing_bom`), and pairwise clash plus bend-radius compliance verification.
  - Wire full `.cadio` persistence, `cadio-design::{mold,routing}` Rust DSL builders + `eval_rust_dsl` + lossless `lift_document`, and typed commands (`doc.mold_shrinkage`, `doc.mold_split`, read-only `observe.draft_analysis`, `doc.create_pipe_route`, `doc.create_wire_harness`, `doc.add_routing_fitting`, read-only `observe.routing_bom`).

### Long-Term Target vs. This Deliverable

- **Long-term target**: Full multi-patch styling ecosystems with arbitrary trimmed T-spline/NURBS networks, automated multi-slide/lifter/cooling-channel injection-mold assemblies, and P&ID/ECAD-driven plant-scale piping and electrical harness schematic synchronization.
- **This change's deliverable**: Independently authored, deterministic pure-Rust closures for (1) variational NURBS curve/surface fairing under `C0`/`G1`/`G2` + `delta_max`, G1/G2/G3 surface matching across analytic and NURBS boundaries, and Catmull-Clark Sub-D <-> NURBS watertight solid conversion; (2) straight-pull Mold & Castings analysis, parting surfaces, shrinkage compensation, and `general_fuse` core/cavity splitting with closed-form volume conservation; and (3) `Sketch3D`-driven Piping and Wire Routing with `min_bend_radius` refusal, standard fittings, bundle diameter sizing, clash/bend verification, and exact cut-list BOMs. Multi-action side-core/lifter slide mechanisms, automated mold-flow CFD, P&ID/ECAD schematic netlist import, and non-quad arbitrary T-spline topologies remain explicitly outside this closure and are refused by name when invoked.

## Capabilities

### New Capabilities

None — this change extends Cadio's existing core specifications with scoped Wave 4A–4B requirements.

### Modified Capabilities

- `cad-kernel`: Add requirements for variational NURBS curve/surface fairing with `CurvatureComb` smoothness verification, G1/G2/G3 surface continuity matching, Catmull-Clark Sub-D <-> NURBS watertight solid conversion, Mold & Castings draft/undercut/parting/shrinkage/`general_fuse` core-cavity split, and `Sketch3D`-based Piping/Wire Routing with `min_bend_radius` refusal, fittings, bundle sizing, and clash verification.
- `document-program`: Add requirements for `.cadio` persistence, deterministic replay, atomic undo/refusals, and read-only observation commands (`observe.surface_continuity`, `observe.draft_analysis`, `observe.routing_bom`) across Class-A surfacing, Sub-D, Mold & Castings, and Piping/Wire Routing.
- `design-source`: Add requirements for `cadio-design::{surfacing,mold,routing}` Rust DSL builders, `eval_rust_dsl`, and lossless `lift_document` round-tripping with zero unlifted commands.
- `cad-desktop-shell`: Add requirements for closed-schema command registration in `command_contract_matrix`, Curvature Comb / draft-undercut / routing inspection overlay parity, and read-only observation guarantees across desktop, CLI, agent socket, and MCP.
- `cadio-architecture`: Add Wave 4A–4B crate-layering, K0 determinism (`BTreeMap`/`BTreeSet` only), zero `unsafe`, `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line source-size ratchet, hot-file protection, and 6-suite `cadio-app` test-layout invariants.

## Impact

- **Affected specs**:
  - `openspec/specs/cad-kernel/spec.md`
  - `openspec/specs/document-program/spec.md`
  - `openspec/specs/design-source/spec.md`
  - `openspec/specs/cad-desktop-shell/spec.md`
  - `openspec/specs/cadio-architecture/spec.md`
- **Affected crates & non-overlapping track ownership**:
  - **Track 4A**: `crates/cadio-model/src/{subd.rs,commands/surfacing.rs}`, `crates/cadio-kernel/src/fairing/{mod.rs,curve.rs,surface.rs,continuity.rs}`, `crates/cadio-kernel/src/subd/{mod.rs,catmull_clark.rs,to_nurbs.rs,from_nurbs.rs}`, `crates/cadio-design/src/{surfacing.rs,eval/surfacing_methods.rs,lift/surfacing.rs}`, `crates/cadio-app/src/session/{surfacing.rs,builtin/surfacing.rs}`.
  - **Track 4B**: `crates/cadio-model/src/{mold.rs,routing.rs,commands/verticals.rs}`, `crates/cadio-kernel/src/mold/{mod.rs,draft_analysis.rs,parting.rs,shrinkage.rs,split.rs}`, `crates/cadio-kernel/src/routing/{mod.rs,pipe.rs,fittings.rs,harness.rs,verify.rs}`, `crates/cadio-design/src/{mold.rs,routing.rs,eval/verticals_methods.rs,lift/verticals.rs}`, `crates/cadio-app/src/session/{mold_routing.rs,builtin/mold_routing.rs}`.
- **Dependencies & provenance**: Zero new third-party dependencies; zero external BLAS or C/C++ kernels; pure safe Rust (`unsafe_code = "deny"`), deterministic `BTreeMap`/`BTreeSet` collections only, all Rust files `<= 1,500` lines, `just wasm-check` preserved for core crates (`cadio-model`, `cadio-kernel`, `cadio-design`), and 100% independent authorship following published CAGD mathematics under `docs/provenance.md`.

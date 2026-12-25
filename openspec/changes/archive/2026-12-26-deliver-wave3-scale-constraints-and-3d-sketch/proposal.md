# Proposal: Wave 3A–3C — Mid-Scale Assembly Performance, Quantified TNP Survival, Coupled Mechanical Constraints, and Constrained 3D Sketch

## Why

Cadio's verified baseline (`origin/main`, `93599a2`) delivers deterministic pure-Rust B-Rep/NURBS modeling, Wave 2A engineering workbenches (standard parts, sheet metal MVP, BOM balloons/break views, zebra/curvature comb diagnostics), Wave 2B unified cellular Booleans and blends, and ~200-part mechanical showcases. Moving from single-part and small-assembly proofs to daily-driver mechanical product engineering exposes three Stage 2 architectural gaps:

1. **Unverified Mid-Scale Assembly Tier & Unquantified TNP Survival (Track 3A)**: Today each rendered occurrence uploads its own world-space vertex buffer (`cadio-app/src/gpu/upload.rs`), curved-band density is computed globally rather than per screen-size LOD bucket, assembly trees materialize every row unconditionally, and parameter edits re-evaluate unchanged definitions across the document. Meanwhile, `TopologyJournal`, `BRepScope`, and `! anchor` persistence are unit-tested on individual cases, but lack a quantified **TNP Survival Benchmark** measuring exact rebind survival rates and verifying zero silent reference jumps across systematic upstream topology mutations.
2. **Basic Mate Solver Ceiling on Real Mechanical Trains (Track 3B)**: `cadio-model::mate` and `cadio-kernel::kinematics` solve tree mates and single-loop rigid SO(3) mechanisms (`Coincident`, `Concentric`, `Parallel`, `Perpendicular`, `Distance`, `Angle`, `Fastened`, `Revolute`, `Slider`, `FreeRevolute`, `FreeSlider`), but cannot model coupled gear trains (`Gear`), linear actuators (`RackAndPinion`), cam profiles (`CamFollower`), or bounded contact stops (`LimitDistance`, `LimitAngle`). Nor do they expose structured Jacobian SVD rank/nullspace `OverConstraintReport` diagnostics naming conflicting versus redundant mate IDs or propagate flexible sub-assembly degrees of freedom.
3. **Planar-Only Sketching Limits Spatial Framing and Multi-Axis Sweeps (Track 3C)**: `SketchSystem2` solves 2D planar profiles only. Authoring spatial weldment frames, 3D cooling/hydraulic tube paths, cable harnesses, and multi-axis sweep spines currently requires hand-coded 3D coordinate lists without parametric 3D geometric constraints, DOF feedback, or lossless `.cadio` and Rust DSL round-tripping.

## What Changes

This change delivers three parallelizable Wave 3 tracks across `cadio-model`, `cadio-kernel`, `cadio-viewer`, `cadio-design`, and `cadio-app`:

- **Track 3A — 500–2,000+ Mid-Scale Assembly Benchmark Tier & Quantified TNP Survival Gate (`cadio-model` + `cadio-kernel` + `cadio-viewer` + `cadio-app`)**:
  - Introduce shared `DefinitionId` GPU mesh instancing (`cadio-viewer::instancing`, `cadio-app/src/gpu/instanced.rs`) storing one local-space mesh per unique definition and LOD tier alongside compact per-occurrence transform/ID/emphasis instance records, paired with deterministic distance/screen-size LOD tessellation bucketing.
  - Introduce a virtualized assembly tree state model (`cadio-app/src/shell_nsh/state/tree_virtual.rs`) computing visible slice windows (`offset..offset+viewport_rows`) in $O(\text{visible\_rows})$ without materializing collapsed subtrees.
  - Add an incremental dirty-dependency rebuild cache (`cadio-app/src/session/rebuild_cache.rs`) tracking parameter/feature/definition dependency edges so editing a parameter or single definition rebuilds only affected definitions and dependent occurrences while guaranteeing bit-identical BOM, bounds, and clash parity against clean full replay.
  - Add a deterministic **500–2,000+ occurrence** mid-scale assembly benchmark suite (`crates/cadio-app/tests/benchmarks/mid_scale_assembly.rs`) reporting and gating build time, incremental rebuild speedup, GPU instance/vertex memory reduction, and exact BOM/bounds/clash parity.
  - Add a quantified **TNP Survival Benchmark** (`cadio-kernel/src/tnp_bench.rs` + `crates/cadio-app/tests/benchmarks/tnp_survival.rs`) exercising `TopologyJournal` / `BRepScope` / `! anchor` rebind survival across upstream face splits, coplanar merges, hole insertions, parameter resizes, and boolean cuts — reporting exact survival rates per mutation family and asserting explicit ambiguity refusals with **zero silent reference jumps**.

- **Track 3B — Coupled Multi-Loop, Gear/Cam/Contact Assembly Constraints & Over-Constraint Diagnostics (`cadio-model` + `cadio-kernel` + `cadio-design` + `cadio-app`)**:
  - Extend `cadio-model::mate` (via additive `mate_advanced.rs`) with `Gear` (ratio + axis pairing + sense), `RackAndPinion` (pitch radius + rotation/translation axis pairing), `CamFollower` (cam profile curve/surface contact with follower point/roller radius), `LimitDistance { min, max }`, and `LimitAngle { min_deg, max_deg }` bounded contact mates, plus an additive `flexible: bool` mode on sub-assembly occurrences (`#[serde(default)]`).
  - Implement a coupled multi-loop damped nonlinear solver (`cadio-kernel::kinematics::coupled_solver`) with active-set handling for inequality contact bounds (`LimitDistance`, `LimitAngle`), flexible sub-assembly pose propagation, and pure-Rust Jacobian SVD rank/nullspace analysis (`cadio-kernel::kinematics::over_constraint`) returning structured `OverConstraintReport` diagnostics naming exact conflicting mate IDs, redundant mate IDs, singular value spectrum summary, and remaining mechanism DOF.
  - Expose all new mate kinds, flexible sub-assembly declarations, and read-only `observe.assembly_constraints` diagnostics across `.cadio` commands, `cadio-design::assembly` Rust DSL + `lift_document` round-trip, and `cadio-app` session/UI command surfaces.

- **Track 3C — Constrained 3D Sketch (`cadio-model` + `cadio-kernel` + `cadio-design` + `cadio-app`)**:
  - Add first-class `Sketch3D` data contracts (`cadio-model::sketch3d`) supporting `Line3D`, `Arc3D`, and `Spline3D` (`CurveDef::Nurbs`) entities and 3D constraints (`Fixed`, `Coincident`, `AlongAxis`, `Distance`, `Parallel`, `Perpendicular`, `Tangent`, `EqualLength`, `OnPlane`, `Angle`).
  - Implement pure-Rust `SketchSystem3` (`cadio-kernel::constraint::sketch3`) using damped nonlinear least squares and Jacobian rank/nullspace classification to solve 3D sketch geometry deterministically and return exact DOF, rank, redundant constraint indices, and conflicting constraint indices.
  - Wire solved `Sketch3D` wire chains directly as 3D sweep spines (`doc.sweep`, `sweep_hollow_tube`) and spatial weldment frame paths (`Weldment::build` / `doc.weldment_*`), with full `.cadio` save/reload round-trip, `cadio-design::sketch3d` Rust DSL + `lift_document` round-trip, and typed agent/desktop commands (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, `observe.sketch_3d`).

### Long-Term Target vs. This Deliverable

- **Long-term target**: Stage 3 out-of-core assembly streaming for 10,000–100,000+ components, full multibody dynamics with inertia/friction/impact integration, and variational 3D free-form surface-curve sketching with G3 fairing.
- **This change's deliverable**: Deterministic pure-Rust Stage 2 closures for (1) verified 500–2,000+ occurrence instanced/LOD/virtualized/cached assemblies and a quantified TNP survival gate with zero silent reference jumps, (2) coupled multi-loop `Gear`/`RackAndPinion`/`CamFollower`/`LimitDistance`/`LimitAngle` assembly constraints with SVD `OverConstraintReport` diagnostics and flexible sub-assemblies, and (3) constrained 3D Sketch (`Line3D`, `Arc3D`, `Spline3D`) consumed directly by 3D sweeps, hollow tubes, and spatial weldment frames across `.cadio`, Rust DSL, and typed agent/desktop commands. Dynamic time-domain physics simulation, out-of-core disk streaming, and 3D curve-on-arbitrary-NURBS-surface sketching remain explicitly out of scope and refused by name where invoked.

## Capabilities

### New Capabilities

None — this change extends Cadio's existing core specifications with scoped Wave 3A–3C requirements.

### Modified Capabilities

- `cad-kernel`: Add requirements for the quantified TNP survival benchmark contract (zero silent jumps + explicit ambiguity refusals), coupled multi-loop assembly constraints (`Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, `LimitAngle`) with Jacobian SVD `OverConstraintReport` diagnostics and flexible sub-assemblies, and pure-Rust `SketchSystem3` 3D constraint solving + direct sweep/tube/weldment spine consumption.
- `document-program`: Add requirements for incremental dirty-dependency rebuild caching with full-replay parity, persisted advanced mates + flexible sub-assemblies + read-only `observe.assembly_constraints`, and persisted `Sketch3D` commands (`doc.create_sketch_3d`, `sketch3d.add_*`, `sketch3d.constrain`, `observe.sketch_3d`) bound to sweeps and weldments.
- `design-source`: Add requirements for `cadio-design::assembly` advanced mate & flexible sub-assembly builders and `cadio-design::sketch3d` DSL builders + `eval_rust_dsl` + lossless `lift_document` round-trip.
- `cad-desktop-shell`: Add requirements for shared `DefinitionId` GPU instancing, screen-size LOD bucketing, virtualized assembly tree windowing, deterministic 500–2,000+ occurrence mid-scale benchmarks, and interactive/agent 3D Sketch viewport presentation.
- `cadio-architecture`: Add Wave 3A–3C crate-layering, K0 determinism (`BTreeMap`/`BTreeSet`), `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line source-size ratchet, GPU-isolation, and 6-suite test-layout invariants.

## Impact

- **Affected specs**:
  - `openspec/specs/cad-kernel/spec.md`
  - `openspec/specs/document-program/spec.md`
  - `openspec/specs/design-source/spec.md`
  - `openspec/specs/cad-desktop-shell/spec.md`
  - `openspec/specs/cadio-architecture/spec.md`
- **Affected crates & non-overlapping track ownership**:
  - **Track 3A**: `crates/cadio-viewer/src/instancing.rs`, `crates/cadio-app/src/gpu/{instanced.rs,instanced.wgsl}`, `crates/cadio-app/src/session/rebuild_cache.rs`, `crates/cadio-app/src/shell_nsh/state/tree_virtual.rs`, `crates/cadio-kernel/src/tnp_bench.rs`, `crates/cadio-app/tests/benchmarks/{mid_scale_assembly.rs,tnp_survival.rs}`.
  - **Track 3B**: `crates/cadio-model/src/mate_advanced.rs`, `crates/cadio-kernel/src/constraint/assembly3_advanced.rs`, `crates/cadio-kernel/src/kinematics/{coupled_solver.rs,over_constraint.rs,flexible.rs}`, `crates/cadio-design/src/assembly_advanced.rs`, `crates/cadio-design/src/eval/assembly_advanced_methods.rs`, `crates/cadio-app/src/session/mate_solver/coupled.rs`, `crates/cadio-app/src/session/builtin/assembly_constraints.rs`.
  - **Track 3C**: `crates/cadio-model/src/{sketch3d.rs,commands/sketch3d.rs}`, `crates/cadio-kernel/src/constraint/{sketch3.rs,sketch3_rows.rs}`, `crates/cadio-kernel/src/sketch3d_wire.rs`, `crates/cadio-design/src/{sketch3d.rs,eval/sketch3d_methods.rs,lift/sketch3d.rs}`, `crates/cadio-app/src/session/{sketch3d.rs,builtin/sketch3d.rs}`, `crates/cadio-app/src/gpu/sketch3d_overlay.rs`.
- **Dependencies & provenance**: Zero new third-party dependencies required; pure safe Rust (`unsafe_code = "deny"`), deterministic `BTreeMap`/`BTreeSet` collections only, all Rust files `<= 1,500` lines, `just wasm-check` preserved for core crates, and 100% independent authorship under `docs/provenance.md`.

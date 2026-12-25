# Proposal: Wave 2B — Unified Cellular Booleans, N-Body Partitioning, NURBS–NURBS Trimming, and General Blends

## Why

Cadio's geometric kernel (`cadio-kernel`) has consolidated major analytic and curved Boolean operations onto `cadio_kernel::fuse`, hardened periodic curved-face chained Booleans (`harden-cellular-booleans`), and delivered multi-edge G1/G2 fillets, variable blends, and rotation-minimizing 3D sweeps. Five architectural ceilings identified in `docs/kernel-roadmap.md` (`R1`–`R2` and `#143`) now limit general mechanical modeling reliability:

1. **Residual Legacy Boolean Dispatch (`#143`)**: While `solid_boolean::combine_bodies` and most of `boolean.rs` already delegate solid assembly to `fuse`, residual special-case admission logic in `boolean.rs` (`cut_journalled`, `combine_cylinder`, `plate_of` / `read_plate`), duplicated helpers in `solid_boolean.rs`, and the unused obsolete patch assembler in `zone.rs` keep legacy maintenance surface alive alongside `fuse`. Completing M3 retirement eliminates split-brain Boolean contracts and guarantees every solid Boolean runs exclusively through one verified cellular pipeline.
2. **Pairwise Chained Multi-Body Booleans**: `fuse::multi::general_fuse_many` currently reduces `N >= 3` bodies via chained pairwise `general_fuse_with_options` calls (binary tree for Union, sequential passes for Intersection and Removal). When three or more operands share coincident planes, triple intersection curves, or near-tangent curved faces, intermediate pairwise passes accumulate split slivers, tolerance inflation, and operand-order sensitivity.
3. **NURBS–NURBS Boolean Trimming Closure**: `ssi::intersect_surfaces` marches and fits 3D `NurbsCurve` + paired `PCurve` branches, but trimming general free-form NURBS faces against arbitrary NURBS–NURBS intersection networks (including open interior-to-boundary splits, closed internal hole loops, and multi-branch UV graph cycles) still falls outside the watertight cellular Boolean closure.
4. **General Face-to-Face Blends & Mixed-Valence Vertex Setbacks**: `blend::face_pair::face_to_face_rolling_ball` currently handles only narrow single-bridge/chamfer face configurations, and `blend::setback::vertex_setback_blend` assumes simple straight-edge uniform-radius geometry around a vertex. General rolling-ball face-to-face blends across arbitrary analytic and NURBS support face pairs (even without a shared sharp edge, plus explicit overflow and rib-contact separation aligned with `evaluate-blend-intent`) and `N >= 3` mixed convex/concave vertex setback patches are required for cast, molded, and machined housings.
5. **Continuous 3D Sweep Twist & Scale Laws**: `loft::SweepOptions` currently supports only scalar linear `twist_radians` and `end_scale`, preventing nonlinear or piecewise twist/scale transitions (such as S-curve lead-ins, variable-pitch helical ducts, and tapered ergonomic ribs) along 3D rotation-minimizing-frame (RMF) spines.

## What Changes

This change specifies and plans three cleanly scoped Wave 2B kernel tracks (executed atop the R5 hotspot modularity split of `classify/`, `interference/`, `fuse/assemble/`, and `contact/`):

- **Track 2B-1 — Legacy 4-Path Boolean Retirement (`#143`)**:
  - Retire remaining legacy Boolean code paths (`zone.rs` removed completely; legacy special-case dispatch in `boolean.rs` and `solid_boolean.rs` reduced to thin documented admission/facade wrappers over `fuse` with zero fallback assemblers, confirming `assemble.rs` is already retired).
  - Preserve every closed-form mass/topology precision test, `TopologyJournal` lineage contract, K0 determinism guarantee, and documented `KernelError::Unsupported` admission refusal (including `doc.cut` cylindrical tool checks).

- **Track 2B-2 — Simultaneous N-Body Cellular Partition & NURBS–NURBS Trimming**:
  - Upgrade `fuse::general_fuse_many` from pairwise chained reduction to **simultaneous N-body cellular decomposition** (`fuse/nbody.rs`): compute shared BVH-culled SSI networks across all mutually intersecting operands in one unified imprinting pass, build a single shared vertex/edge/face cellular complex, classify cells once against all `N` operands (supporting `Union`, `Intersection`, `Removal`, and non-manifold cellular partition), and extract the final solid with composed `TopologyJournal` lineage and operand-order invariance (for symmetric operations).
  - Generalize NURBS–NURBS intersection curve fitting (`ssi`) and UV parameter-space face trimming (`face_split` / `fuse/split`) so intersecting free-form NURBS solids produce synchronized `NurbsCurve` + paired `PCurve::Nurbs2` edges, closed manifold shells, valid Euler characteristics, and converged quadrature volumes — while refusing singular tangency cusps, unbounded overlaps, and non-manifold intersections cleanly with typed `KernelError`.

- **Track 2B-3 — General Face-to-Face Blends, Complex Vertex Setbacks & 3D Sweep Twist/Scale Laws**:
  - Generalize `blend::fillet_face_to_face` into a rolling-ball face-to-face blend engine over arbitrary analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`, `Revolution`) and `Nurbs` support face pairs — with or without a shared sharp edge — computing offset-surface spine marching, contact rails, intervening-face overflow trimming, and signed contact-separation diagnostics aligned with `evaluate-blend-intent`.
  - Generalize `blend::fillet_vertex_setback` for `N >= 3` incident edges with mixed convex/concave edge signs and per-edge radii/setbacks, producing G1-continuous N-sided corner patches trimmed cleanly against adjacent blend ribbons and support faces.
  - Extend `loft::SweepOptions` and `sweep_along_curve` with continuous parameterized `SweepLaw` functions (`Constant`, `Linear`, `SmoothStep` / cubic S-curve, `PiecewiseLinear`, `CubicSpline`) for both twist angle $\theta(s)$ and cross-section scale $\sigma(s)$ along 3D RMF spines, exposed through `doc.sweep` and `cadio-design`.

### Long-Term Target vs. This Deliverable

- **Long-term target**: Industrial-grade general B-Rep Boolean, blend, and free-form modeling engine covering arbitrary self-intersecting 3D offsets, G2/G3 variational Class-A surface fairing, arbitrary singular-pole tangency resolution, and 1,000+ dirty-STEP third-party healing fixtures.
- **This change's deliverable**: Complete M3 single-pipeline Boolean consolidation (`#143`), simultaneous N-body cellular partition for `N >= 2` intersecting solids, watertight NURBS–NURBS Boolean trimming within bounded regular patch intersections, general rolling-ball face-to-face blends and `N >= 3` mixed-convexity vertex setbacks with explicit intent/overflow reporting, and continuous twist/scale laws on 3D RMF sweeps. Self-intersecting 3D shell offset recovery, G3 Class-A fairing, singular tangent-surface overlap Booleans, and dirty-STEP corpus scaling remain explicitly out of scope and refused by name where encountered.

## Capabilities

### New Capabilities

None — this change refines and extends existing kernel, document-program, and architecture contracts.

### Modified Capabilities

- `cad-kernel`: Add requirements for single-pipeline Boolean consolidation (`#143` zero-fallback retirement), simultaneous N-body cellular partitioning (`N >= 3`), watertight NURBS–NURBS intersection fitting and UV trimming, general rolling-ball face-to-face blends (analytic + NURBS, shared-edge and non-adjacent pairs), `N >= 3` mixed-convexity vertex setback corner patches, and continuous twist/scale laws along 3D RMF sweeps.
- `document-program`: Add requirements for deterministic multi-body `doc.boolean` / `doc.partition` replay, `doc.fillet_face_to_face` and `doc.fillet_vertex_setback` commands, and continuous twist/scale law parameters on `doc.sweep` with `TopologyJournal` / `BRepScope` lineage preservation and atomic refusal rollback.
- `cadio-architecture`: Add architectural invariants enforcing single-assembler Boolean consolidation (`#143`), R5 module size budgets (`<= 1,500` lines per Rust source file), and `wasm32-unknown-unknown` core compilation across all Wave 2B kernel operators.

## Impact

- **Affected specs**:
  - `openspec/specs/cad-kernel/spec.md`
  - `openspec/specs/document-program/spec.md`
  - `openspec/specs/cadio-architecture/spec.md`
- **Affected crates & non-overlapping track ownership**:
  - **Track 2B-1**: `crates/cadio-kernel/src/zone.rs` (delete), `crates/cadio-kernel/src/boolean.rs` (slim admission layer), `crates/cadio-kernel/src/solid_boolean.rs` (retain only `merge_faces*` / shared manifold helpers & facade), `crates/cadio-kernel/src/capability.rs` & `lib.rs` exports.
  - **Track 2B-2**: `crates/cadio-kernel/src/fuse/nbody.rs` (new simultaneous N-body cellular orchestrator invoked by `fuse/multi.rs`), `crates/cadio-kernel/src/ssi/nurbs_pair.rs` (new NURBS–NURBS seeding/marching/fitting helpers), `crates/cadio-kernel/src/face_split/nurbs_trim.rs` (new UV-space spline face trimming submodule).
  - **Track 2B-3**: `crates/cadio-kernel/src/blend/face_pair/` (directory split + general rolling-ball engine), `crates/cadio-kernel/src/blend/setback/` (directory split + mixed-valence `N >= 3` corner patch engine), `crates/cadio-kernel/src/loft/laws.rs` (new `SweepLaw` evaluation & station frame scaling/twisting), plus thin command/DSL wiring in `cadio-model/src/commands/features.rs`, `cadio-design/src/part/`, and `cadio-app/src/session/m4/`.
- **Dependencies & provenance**: Zero new third-party dependencies; pure safe Rust (`unsafe_code = "deny"`), deterministic `BTreeMap`/`BTreeSet` collections only, all Rust source files `<= 1,500` lines, `just wasm-check` green, and independent authorship under `docs/provenance.md`.

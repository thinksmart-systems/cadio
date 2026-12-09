# Change: Wave 32 L5 Freeform Blends and Non-Manifold Cellular Complexes

## Why

Wave 30 delivered hybrid cellular decomposition (`cellular_partition`) and multi-ribbon variable/chordal filleting on canonical faces, but two L5 geometric modeling capabilities remained incomplete:

1. **Non-manifold topological complexes had no `BodyKind` contract or assembly path.** `BodyKind` only distinguished `Solid`, `Sheet`, and `Wire`, preventing `validate` from accepting T-junctions where three or more faces meet along a shared edge, and preventing `cellular_partition` from reassembling adjacent volume and sheet cells into a single connected complex sharing internal partition faces.
2. **Freeform L5 blending lacked G2 curvature continuity, NURBS-NURBS multi-edge pcurve synchronization, 4+ edge vertex setback corners, and narrow-face overflow/absorption.** `blend.rs` constructed G1 circular-arc ribbons primarily across canonical surfaces and 3-edge corners without G2 curvature-continuous cross-sections, synchronized NURBS-NURBS pcurves, `N >= 4` converging vertex setback patches, or explicit narrow-face overflow/absorption handling.

## What Changes

- **Non-manifold topology contract and cellular assembly (`cadio-model`, `cadio-kernel`)**:
  - Add `BodyKind::NonManifold` to `cadio_model::BodyKind`.
  - Add `validate_non_manifold` (`EdgeRule::NonManifold` allowing `*count >= 1` for T-junctions while enforcing non-empty shells/faces/loops, closed loop chains, coedge geometry, and tolerance order; skipping closed-solid Euler and enclosed-volume checks).
  - Add `SelectiveKeepRule::AssembleNonManifold` and `assemble_non_manifold_complex` in `cadio_kernel::cellular_partition` to build a validated `BodyKind::NonManifold` complex sharing internal partition faces and seam edges across adjacent cells, and refuse `BodyKind::NonManifold` cleanly in single-solid/point-in-solid/trim operations (`extrude`, `classify`, `solid_boolean`, `fuse`, `partition_mixed_bodies`).
- **L5 freeform blends (`cadio-kernel`)**:
  - Add `BlendContinuity::{G1Circular, G2Curvature}`, `fillet_edges_g2`, and `fillet_edges_variable_with_continuity` using surface second-derivative evaluation (`nurbs_ops::evaluate_surface_d2` and analytic partials) along contact rails.
  - Extend multi-ribbon variable-radius and chordal-width blending to NURBS-NURBS face pairs with synchronized `PCurve` generation verified via `pcurve::agrees`.
  - Add `fillet_vertex_setback` for `N >= 4` converging edges at a vertex using `nurbs_ops::fill_n_sided_patch`, plus explicit narrow-face overflow/absorption handling.

## Impact

- Affected specs: `cadio-architecture`.
- Affected crates: `cadio-model`, `cadio-kernel`.
- Preserves dependency direction (`docs/architecture.md`), `BTreeMap`/`BTreeSet` determinism (zero `HashMap`/`HashSet`), zero `unsafe`/`#[ignore]`, and domain-native naming (`just naming`).

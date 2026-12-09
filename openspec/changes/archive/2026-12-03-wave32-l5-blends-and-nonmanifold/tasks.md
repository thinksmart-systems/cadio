## 1. Non-Manifold Topology Contract & Cellular Assembly
- [x] 1.1 Add `BodyKind::NonManifold` to `crates/cadio-model/src/topology.rs`.
- [x] 1.2 Add `validate_non_manifold` (`EdgeRule::NonManifold`) to `crates/cadio-kernel/src/validate.rs`.
- [x] 1.3 Update exhaustive `BodyKind` match sites in `extrude.rs`, `classify.rs`, `solid_boolean.rs`, `fuse.rs`, and `cellular_partition.rs`.
- [x] 1.4 Implement `SelectiveKeepRule::AssembleNonManifold` and `assemble_non_manifold_complex` in `crates/cadio-kernel/src/cellular_partition.rs`.
- [x] 1.5 Add unit/integration tests in `crates/cadio-kernel/tests/{body_kind.rs, cellular_hybrid.rs}`.

## 2. L5 Freeform Blends
- [x] 2.1 Add `BlendContinuity::{G1Circular, G2Curvature}`, `fillet_edges_g2`, and `fillet_edges_variable_with_continuity` in `crates/cadio-kernel/src/blend.rs`.
- [x] 2.2 Extend NURBS-NURBS multi-edge variable-radius and chordal-width blending with synchronized `PCurve`s.
- [x] 2.3 Add `fillet_vertex_setback` for 4+ converging edges and narrow-face overflow/absorption handling.
- [x] 2.4 Add freeform blend tests in `crates/cadio-kernel/tests/blend_l5.rs` (alongside `tests/blend_multi_ribbon.rs`).

## 3. Verification
- [x] 3.1 Verify `cargo fmt --all -- --check`, `just naming`, `openspec validate --all --strict --no-interactive`, and workspace clippy/tests.

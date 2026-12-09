## ADDED Requirements

### Requirement: Non-manifold body contract and cellular complex assembly

`cadio-model` SHALL define `BodyKind::NonManifold`, and `cadio-kernel::validate` SHALL validate
non-manifold complexes under `EdgeRule::NonManifold` (`*count >= 1`) while enforcing loop chains,
coedge geometry, and tolerance ordering. `cadio-kernel::cellular_partition` SHALL provide
`SelectiveKeepRule::AssembleNonManifold` and `assemble_non_manifold_complex` to recombine cells
into a validated, tessellatable `BodyKind::NonManifold` complex.

#### Scenario: Validate a T-junction non-manifold body and assemble a partitioned complex

- **WHEN** three planar faces meet along a shared edge under `BodyKind::NonManifold`, or
  `assemble_non_manifold_complex` combines adjacent `CellularPartitionResult` cells
- **THEN** `validate` accepts the valid non-manifold complex, rejects open loops or bad tolerance
  ordering, and `tessellate` produces a non-empty triangle mesh while single-solid operations
  refuse `BodyKind::NonManifold` explicitly

### Requirement: L5 freeform curvature-continuous blends and vertex setback corners

`cadio-kernel::blend` SHALL provide `BlendContinuity::G2Curvature` (`fillet_edges_g2` and
`fillet_edges_variable_with_continuity`), NURBS-NURBS multi-edge variable-radius and chordal-width
blending with synchronized `PCurve`s, `fillet_vertex_setback` for four or more converging edges,
and deterministic narrow-face overflow/absorption handling.

#### Scenario: Construct G2 blends, NURBS-NURBS ribbons, and 4+ edge setback corners

- **WHEN** `fillet_edges_g2`, `fillet_edges_variable_with_continuity`, or `fillet_vertex_setback`
  is invoked on valid solid topology
- **THEN** the resulting body passes `validate` with synchronized `PCurve`s verified by
  `pcurve::agrees`, or refuses unsupported/unrecoverable narrow-face overflow explicitly

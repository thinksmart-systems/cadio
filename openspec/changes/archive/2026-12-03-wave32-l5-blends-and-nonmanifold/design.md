# Design: Wave 32 L5 Freeform Blends and Non-Manifold Cellular Complexes

## Architecture & Module Boundaries

- **`cadio-model` (`topology.rs`)**:
  - `BodyKind::NonManifold` extends the existing `BodyKind` enum (`Solid`, `Sheet`, `Wire`) without breaking JSON deserialization defaults (`#[default] Solid`).
- **`cadio-kernel` (`validate.rs`, `cellular_partition.rs`, `extrude.rs`, `classify.rs`, `solid_boolean.rs`, `fuse.rs`)**:
  - `validate::validate` dispatches `BodyKind::NonManifold` to `validate_non_manifold`, which runs `walk_faces(body, EdgeRule::NonManifold)`. Every edge used at least once (`*count >= 1`) is permitted, enabling 3+ faces at T-junctions while retaining all geometric and loop-chain checks.
  - `cellular_partition::assemble_non_manifold_complex` (and `SelectiveKeepRule::AssembleNonManifold` in `select_cells`) merges coincident vertices and edges across `CellVolume` and `CellSheet` bodies using deterministic `BTreeMap` buckets, flips `Coedge::sense` and reverses/re-checks `PCurve` when an edge orientation flips, deduplicates shared internal partition faces, enforces `tol(vertex) >= tol(edge) >= tol(face)`, and validates the resulting `BodyKind::NonManifold` body.
  - Single-solid consumers (`solid_boolean`, `fuse`, `classify`, `extrude`, and `partition_mixed_bodies` inputs) refuse `BodyKind::NonManifold` explicitly with `KernelError::unsupported` or `KernelError::Degenerate`.
- **`cadio-kernel` (`blend.rs`)**:
  - `BlendContinuity::G2Curvature` samples support surface normals and second partials (`nurbs_ops::evaluate_surface_d2` and analytic surface derivatives) along contact rails to construct G2 curvature-continuous blend cross-sections.
  - Multi-ribbon NURBS-NURBS variable-radius and chordal-width blends compute synchronized 2D parameter-space `PCurve`s on both support faces and ribbon faces, verified with `pcurve::agrees`.
  - `fillet_vertex_setback` trims `N >= 4` converging ribbons by the requested setback and fills the resulting `2N`-edge corner loop via `nurbs_ops::fill_n_sided_patch`, while narrow-face overflow/absorption detects and handles ribbon encroachment deterministically.

## Independent & Determinism Invariants

- All symbols follow `docs/provenance.md` independent domain naming (`just naming`).
- Zero `HashMap`/`HashSet`, zero `unsafe`, zero `#[ignore]`.

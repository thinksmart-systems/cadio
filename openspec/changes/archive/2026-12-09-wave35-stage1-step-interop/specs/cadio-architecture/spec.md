## ADDED Requirements

### Requirement: Oriented STEP edge curves, non-planar multi-bound classification, and AP214 assembly fidelity

`cadio-exchange::step` SHALL import AP214/AP242 `APPLIED_*_ASSIGNMENT` metadata, resolve `SHAPE_REPRESENTATION_RELATIONSHIP` links and 3D rigid assembly rotations, normalize `EDGE_CURVE` `.F.` curves/pcurves onto `edge.vertices[0] -> edge.vertices[1]` on import and export, and classify non-planar multi-`FACE_BOUND` holes vs periodic bands without relaxing `StepError::Unknown`.

#### Scenario: AP214 assembly, opposite-sense edges, and non-planar multi-bound faces round-trip watertightly

- **WHEN** `cadio-exchange::step` imports an AP214/AP242 file with `APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT`, `SHAPE_REPRESENTATION_RELATIONSHIP` part links, off-Z-axis rigid `ITEM_DEFINED_TRANSFORMATION` poses, `EDGE_CURVE(..., .F.)` trims, or multi-`FACE_BOUND` cylindrical faces with inner hole loops
- **THEN** every part imports as a validated, watertight `BodyKind::Solid` whose edges align with `edge.vertices[0] -> edge.vertices[1]`, re-exports cleanly via `write_step`, and continues to refuse unsupported geometry (such as `HYPERBOLA`) by `StepError::Unknown`

### Requirement: Deterministic closest-gap sewing and edge-curve direction alignment in kernel healing

`cadio-kernel::heal::heal_body` SHALL align open-endpoint edge curves whose parameterization runs opposite to `edge.vertices[0] -> edge.vertices[1]` (`align_edge_curves` rule) and pair free boundary rims in deterministic ascending `(gap, first, second)` order during `sew_edges`, using ordered collections (`BTreeMap`/`BTreeSet`) and domain-native naming.

#### Scenario: Healing normalizes reversed edge curves and welds closest-gap seams deterministically

- **WHEN** `heal_body` runs with `HealOptions::industrial()` on a body containing reversed edge-curve parameterizations or adjacent free rims within `sew_tolerance`
- **THEN** `align_edge_curves` normalizes the reversed curves, `resync_pcurves` restates coherent 2D pcurves, `sew_edges` welds the tightest-gap pairs deterministically, and the resulting body passes `validate` and watertight `tessellate`

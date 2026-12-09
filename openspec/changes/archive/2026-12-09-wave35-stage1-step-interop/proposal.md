# Change: Wave 35 Stage 1 STEP Interoperability and Kernel Healing Repairs

## Why

Offline STEP AP214/AP242 corpus evaluation across repository fixtures (`fixtures/exchange/`) and synthetic standards-based test parts surfaced four concrete interoperability and healing gaps:

1. **AP214 administrative assignment metadata caused false import refusals**: files carrying `APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT` (and sibling `APPLIED_*_ASSIGNMENT` records) were refused with `StepError::Unknown` even when all geometric entities were supported.
2. **AP214 indirect shape links and 3D occurrence rotations failed assembly import**: `PRODUCT_DEFINITION_SHAPE` -> `SHAPE_REPRESENTATION` linked to `ADVANCED_BREP_SHAPE_REPRESENTATION` via `SHAPE_REPRESENTATION_RELATIONSHIP` fell back to a shared whole-file body, and `ITEM_DEFINED_TRANSFORMATION` rotations off the Z axis were refused instead of rigidly transforming the part body.
3. **Opposite-sense `EDGE_CURVE` records broke watertightness and STEP roundtrip export**: when `EDGE_CURVE(..., same_sense = .F.)` appeared on `LINE`, `CIRCLE`, `ELLIPSE`, or `B_SPLINE_CURVE_WITH_KNOTS`, the imported curve ran opposite to `edge.vertices[0] -> edge.vertices[1]`, breaking tessellation closure and failing `write_step` roundtrip export; `cadio-kernel::heal` also lacked an explicit edge-curve orientation alignment pass and closest-gap edge sewing order.
4. **Non-planar multi-`FACE_BOUND` faces without `FACE_OUTER_BOUND` misclassified inner holes as outer bounds**: cylindrical walls carrying side-bore `FACE_BOUND` hole loops before the outer cylindrical patch loop inverted the face trim and broke mesh closure.

## What Changes

- **STEP AP214/AP242 reader and writer (`crates/cadio-exchange/src/step.rs`)**:
  - Admit explicit AP214/AP242 administrative assignment metadata (`APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT` and sibling `APPLIED_*_ASSIGNMENT` records) in `is_metadata` without weakening strict `StepError::Unknown` refusals for unsupported geometry/surface entities.
  - Normalize `EDGE_CURVE` `same_sense = .F.` curves (and wrapped `PCURVE`s) onto `edge.vertices[0] -> edge.vertices[1]` on import (keyed by `(root, same_sense, trim)`), and normalize backwards edge curves on export in shared `emit_edge_curves` (used by both `step_text_with_pmi` and `emit_body_brep`), plus flip negative-span `ELLIPSE` placement normals in `curve_reference`.
  - Classify outer vs internal hole loops on multi-loop non-planar faces lacking `FACE_OUTER_BOUND` via `(u, v)` unwrapping and periodic-band detection (`classify_non_planar_bounds`), preserving two-rim periodic bands while rotating the outer patch loop to index 0 and marking holes `internal = true`.
  - Traverse standalone `SHAPE_REPRESENTATION_RELATIONSHIP` / `REPRESENTATION_RELATIONSHIP` edges in `definition_shape` and rigidly apply off-Z-axis `ITEM_DEFINED_TRANSFORMATION` rotations via `decompose_euler_zyx` + `Body::rotated_about`.
- **Kernel healing (`crates/cadio-kernel/src/heal.rs`)**:
  - Add Check -> Clean `run_align_edge_curves` pass (using `reverse_curve_def`) to align any open-endpoint edge whose curve parameterization runs opposite to `edge.vertices[0] -> edge.vertices[1]`, invalidating stale coedge pcurves so `run_resync_pcurves` restates them.
  - Sort candidate overlap pairs in `sew_edges` by `(gap, first, second)` for deterministic closest-gap welding.
- **Independent regression suite (`crates/cadio-exchange/tests/step_interop_corpus.rs`)**:
  - Add self-authored synthetic tests `corpus_m` through `corpus_q` covering every defect above while strictly upholding `docs/provenance.md`.

## Impact

- Affected specs: `cadio-architecture`.
- Affected crates: `cadio-exchange`, `cadio-kernel`.
- Preserves `docs/architecture.md` dependency boundaries, `BTreeMap`/`BTreeSet` K0 determinism, domain-native naming, zero `unsafe`, and strict `docs/provenance.md` isolation (no external STEP payloads or logs tracked in git).

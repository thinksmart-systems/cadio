# Design: Wave 35 Stage 1 STEP Interoperability and Kernel Healing Repairs

## 1. Oriented `EDGE_CURVE` Normalization in Exchange and Kernel

- **Model invariant**: In `cadio-model`, an open-endpoint `Edge` (`vertices[0] != vertices[1]`) always parameterizes `edge.curve` in `edge.vertices[0] -> edge.vertices[1]` order (`curve.point_at(0.0)` near `vertices[0]`, `curve.point_at(1.0)` near `vertices[1]`), while `Coedge.sense` records face-loop traversal.
- **STEP import (`step.rs`)**: When `EDGE_CURVE(#v0, #v1, #curve, .F.)` has `same_sense = .F.`, `#v0 -> #v1` stays `edge.vertices = [v_from, v_to]` so `ORIENTED_EDGE` senses remain valid, while the constructed `CurveDef` is oriented from `v_from -> v_to` (reversing `Line`, flipping `Circle`/`Ellipse` placement normal, or reversing `NurbsCurve` control/weights/knots) and keyed by `(root_curve_id, same_sense, trim_vertices)` so opposite-sense or differently trimmed uses of one STEP curve do not clobber each other. Any `PCurve` inside a wrapped `SURFACE_CURVE` is reversed via `reverse_pcurve` when `same_sense == false` before `pcurve::agrees`.
- **STEP export (`step.rs`)**: Shared `emit_edge_curves` (serving both `step_text_with_pmi` and `emit_body_brep`) checks `one.distance(start) > two.distance(start)` on open-endpoint edges and emits a reversed `CurveDef` entity (cached per curve index) so every exported `EDGE_CURVE` states `.T.` consistently. `curve_reference` also flips negative-span `CurveDef::Ellipse` placement normals symmetrically with `CurveDef::Circle`.
- **Kernel repair (`heal.rs`)**: `Repair::run_align_edge_curves` runs before `sew_edges` as an explicit Check -> Clean rule (`align_edge_curves` in `HealReport.rule_stats`), normalizing any reversed `CurveDef` via `reverse_curve_def` and clearing stale `coedge.pcurve` entries for `run_resync_pcurves` to restate. `sew_edges` collects all BVH overlap agreements and sorts by `(gap, first, second)` before greedy consumption.

## 2. Non-Planar Multi-`FACE_BOUND` Classification and AP214 Assemblies

- **Non-planar loop classification (`classify_non_planar_bounds`)**: On multi-loop non-planar faces lacking `FACE_OUTER_BOUND` (or 2-loop non-planar faces with one `FACE_OUTER_BOUND`), each loop is sampled and inverted onto surface `(u, v)` via `SurfaceEval::invert` with periodic unwrapping (`SurfaceEval::period`).
  - If all loops wrap a full period (e.g. a hollow cylindrical/conical bore band), all loops remain outer (`internal = false`).
  - If some loops wrap and some do not, wrapping loops stay outer and non-wrapping loops become internal holes (`internal = true`).
  - If no loops wrap and no `FACE_OUTER_BOUND` was stated, the loop with largest unwrapped `(u, v)` area is rotated to index 0 (`internal = false`) and strictly smaller loops are marked `internal = true`.
- **AP214 metadata, indirect shape links, and 3D assembly transforms**:
  - `is_metadata` explicitly admits AP214/AP242 `APPLIED_*_ASSIGNMENT` PDM records without relaxing `StepError::Unknown` on geometric/topological entities.
  - `definition_shape` follows standalone `SHAPE_REPRESENTATION_RELATIONSHIP` / `REPRESENTATION_RELATIONSHIP` links via BFS from `SHAPE_REPRESENTATION` to `ADVANCED_BREP_SHAPE_REPRESENTATION` (complex `REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION` records live outside `self.records` so assembly links cannot leak into part shapes).
  - Off-Z-axis rigid rotations in `ITEM_DEFINED_TRANSFORMATION` (`det > 0.5`) decompose into `Ry(roll) * Rx(tilt) * Rz(spin)` (`decompose_euler_zyx`) and rigidly rotate the instance `Body` via `Body::rotated_about`.

## 3. Provenance Isolation

- All regression tests in `crates/cadio-exchange/tests/step_interop_corpus.rs` (`corpus_m`..`corpus_q`) use independent in-repo geometry and STEP payloads per `docs/provenance.md`. No external STEP files or evaluation logs are copied or tracked in git.

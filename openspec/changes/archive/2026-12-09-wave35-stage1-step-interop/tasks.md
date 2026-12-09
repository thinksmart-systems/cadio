# Tasks: Wave 35 Stage 1 STEP Interoperability and Kernel Healing Repairs

- [x] 1.1 Admit AP214/AP242 administrative `APPLIED_*_ASSIGNMENT` metadata in `crates/cadio-exchange/src/step.rs` while preserving strict `StepError::Unknown` refusals on unsupported geometry.
- [x] 1.2 Normalize `EDGE_CURVE` `same_sense = .F.` curves and pcurves on import, share `emit_edge_curves` with curve-direction normalization on export, and fix negative-span `Ellipse` placement normals in `crates/cadio-exchange/src/step.rs`.
- [x] 1.3 Classify non-planar multi-`FACE_BOUND` outer-vs-hole loops vs periodic bands in `classify_non_planar_bounds`, follow standalone `SHAPE_REPRESENTATION_RELATIONSHIP` links in `definition_shape`, and apply 3D rigid `ITEM_DEFINED_TRANSFORMATION` rotations in `crates/cadio-exchange/src/step.rs`.
- [x] 2.1 Add `run_align_edge_curves` (`align_edge_curves` rule) and closest-gap sorted `sew_edges` pairing in `crates/cadio-kernel/src/heal.rs`.
- [x] 3.1 Add self-authored synthetic regression tests (`corpus_m` through `corpus_q`) in `crates/cadio-exchange/tests/step_interop_corpus.rs` covering every defect fixed without tracking external STEP assets.
- [x] 4.1 Author `wave35-stage1-step-interop` OpenSpec artifacts and validate all static, clippy, unit/integration, and offline `step_corpus_bench` gates.

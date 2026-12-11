# Tasks: Wave 34 Signature Anchors and Offline STEP Corpus Benchmark

- [x] 1.1 Add `SignatureAnchor`, `AnchorKind`, `AnchorSurfaceKind`, `AnchorCurveKind`, and `Document::anchors` to `crates/cadio-model/src/document.rs` while preserving `SCHEMA = 2` and byte-identical empty-anchor output.
- [x] 1.2 Implement strict `! anchor <feature_id> <entity_id> <canonical_json>` parsing and validation in `Document::parse()`.
- [x] 2.1 Add `BRepScope::export_anchors` and `BRepScope::seed_anchors` in `crates/cadio-app/src/session/brep_scope.rs` and `Session::seed_signature_anchors` in `crates/cadio-app/src/session/mod.rs`.
- [x] 2.2 Wire `program::save` to emit anchors only for record-referenced entity IDs and `program::replay_with_prior_scope` / `rebuild::replay_document_cancellable_with_prior_scope` to seed `BRepScope` from `document.anchors`.
- [x] 3.1 Add `cadio-model` unit/integration tests and `crates/cadio-app/tests/modeling/wave34_signature_anchors.rs` covering determinism, selective emission, strict parse refusals, hand-edited replay re-attachment, and bogus-ID refusal.
- [x] 3.2 Author Wave 34 OpenSpec artifacts (`proposal.md`, `design.md`, `tasks.md`, delta `specs/`) and update `docs/roadmap.md`.

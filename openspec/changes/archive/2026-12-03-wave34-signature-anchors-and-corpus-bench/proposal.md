# Change: Wave 34 Persistent Geometric Signature Anchors and Offline STEP Corpus Benchmark

## Why

1. **`.cadio` files lost geometric fallback across external edits.** `BRepScope` retained prior cell signatures in memory (`seed_prior_scope`), but `Document` (`SCHEMA = 2`) did not persist geometric signatures for referenced entities. When an externally edited `.cadio` file shifted entity IDs or upstream dimensions, `program::replay` could not re-attach downstream entity selectors via `signature_fallback`.
2. **Offline STEP corpus regression measurement lacked a standardized contract.** Stage S5 requires an offline, deterministic STEP corpus benchmark contract over `fixtures/exchange/` (and optional external corpus paths) reporting per-fixture pass/refusal classification, entity coverage, and bounding/tessellation timings without admitting third-party bytes into git.

## What Changes

- **Persistent geometric signature anchors (`cadio-model`, `cadio-app`)**:
  - Add `SignatureAnchor`, `AnchorKind`, `AnchorSurfaceKind`, and `AnchorCurveKind` to `cadio-model::document` (`SCHEMA = 2` preserved, zero `cadio-kernel`/`cadio-app` dependencies).
  - Add `pub anchors: Vec<SignatureAnchor>` to `Document`. Emit `! anchor <feature_id> <entity_id> <canonical_json>` lines in `Document::to_text()` sorted by `(feature_id, entity_id)` **only** when `!self.anchors.is_empty()`, preserving byte-identical output and SHA-256 `digest()` for all plain/legacy documents.
  - Parse `! anchor ...` lines strictly in `Document::parse()`, rejecting malformed IDs, invalid/unknown JSON fields, invalid `AnchorKind`, and duplicate `(feature_id, entity_id)` pairs with `DocumentError`.
  - Add `BRepScope::export_anchors` and `BRepScope::seed_anchors`, wire `program::save` to emit anchors only for entity IDs referenced by `program` records, and wire `program::replay` / `program::replay_with_prior_scope` / `rebuild::replay_document_cancellable_with_prior_scope` to seed `BRepScope` from persisted anchors.
- **S5 offline STEP corpus benchmark contract (`openspec`, `docs/roadmap.md`)**:
  - Specify the deterministic offline STEP corpus benchmark contract for measuring parse/topology/tessellation pass rates, explicit named refusals, and memory/latency metrics across repository fixtures without network access or unreviewed third-party fixture admission.

## Impact

- Affected specs: `document-program`, `cadio-architecture`.
- Affected crates: `cadio-model`, `cadio-app`.
- Preserves `SCHEMA = 2`, byte-identical `.cadio` output when `anchors` is empty, `docs/architecture.md` dependency direction, `BTreeMap`/`BTreeSet` determinism, zero `unsafe`/`#[ignore]`, domain-native naming, and the 6-suite `cadio-app/tests/` layout.

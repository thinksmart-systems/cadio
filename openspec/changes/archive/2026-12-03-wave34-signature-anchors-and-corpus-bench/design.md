# Design: Wave 34 Signature Anchors and Offline STEP Corpus Benchmark

## 1. `.cadio` Persistent Signature Anchors (`SCHEMA = 2`)

- `cadio-model` remains dependency-free of `cadio-kernel` and `cadio-app` (`docs/architecture.md`). `SignatureAnchor` stores independent quantised cell properties (`feature_id`, `entity_id`, `kind: AnchorKind`, `normal: [i64; 3]`, `at: [i64; 3]`, `size: i64`).
- **Backwards compatibility & canonical bytes**: `Document::to_text()` omits `! anchor` lines entirely when `self.anchors.is_empty()`. Every existing `.cadio` document without anchors produces identical bytes and SHA-256 `digest()`.
- **Strict trust boundary**: `Document::parse()` validates the feature identifier, parses `entity_id` as `u64`, rejects duplicate `(feature_id, entity_id)` pairs, rejects unknown JSON keys or non-object payloads, and validates `kind` against the closed `AnchorKind` vocabulary.
- **Selective emission**: `program::save()` scans `program` records for referenced entity IDs (both in typed `record.params` selector fields and non-lifecycle `record.resolved` entries) and exports anchors from `Session::brep_scope()` only for those referenced `(feature_id, entity_id)` pairs.
- **Replay seeding**: `program::replay_with_prior_scope()` and `rebuild::replay_document_cancellable_with_prior_scope()` seed `document.anchors` into `BRepScope::prior_signatures` before replaying records. Downstream selectors that miss direct/lineage lookup fall back to `signature_fallback` with auditable `RebindRecord`s, while unanchored bogus IDs (`999999`) still refuse cleanly as `unresolved`.

## 2. S5 Offline STEP Corpus Benchmark Contract

- Runs strictly offline over deterministic fixture sets (`fixtures/exchange/` and optional local corpus directories outside git).
- Emits deterministic structured metrics per fixture: parse/build outcome (`ok` vs named refusal), entity/face/edge/shell counts, tessellation triangle count, and elapsed timing.
- Enforces `docs/provenance.md` and `docs/adr/0033`: no unreviewed third-party STEP bytes are committed to the repository.

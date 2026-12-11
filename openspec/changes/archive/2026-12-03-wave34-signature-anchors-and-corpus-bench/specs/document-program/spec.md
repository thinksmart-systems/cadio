## ADDED Requirements

### Requirement: Persistent geometric signature anchors in `.cadio` documents

A `Document` (`SCHEMA = 2`) SHALL support optional `SignatureAnchor` entries serialized as
`! anchor <feature_id> <entity_id> <canonical_json>` lines sorted by `(feature_id, entity_id)`
only when non-empty. Documents with empty `anchors` SHALL produce byte-identical `to_text()` output
and SHA-256 `digest()` values. `Document::parse()` SHALL strictly validate anchor feature IDs,
`u64` entity IDs, JSON structure, `AnchorKind` values, and uniqueness of `(feature_id, entity_id)`.

#### Scenario: Empty anchors preserve byte-identical canonical text and digest

- **WHEN** a `Document` with empty `anchors` is serialized with `to_text()` and hashed with `digest()`
- **THEN** no `! anchor` lines are emitted
- **AND** the output bytes and SHA-256 digest match legacy `SCHEMA = 2` documents identically

#### Scenario: Malformed or duplicate signature anchors are refused on parse

- **WHEN** `Document::parse()` reads a `! anchor` line with an invalid feature ID, non-`u64` entity ID,
  unknown JSON field, invalid `kind`, or duplicate `(feature_id, entity_id)` pair
- **THEN** parsing fails with `DocumentError` naming the offending line

#### Scenario: Hand-edited `.cadio` document re-attaches via persisted signature anchors

- **WHEN** `program::save` writes `! anchor` lines for record-referenced entity IDs, the `.cadio`
  text is externally edited so upstream entity IDs shift, and `program::replay` loads the edited text
- **THEN** `BRepScope` is seeded from the persisted anchors
- **AND** downstream modeling selectors re-attach via `signature_fallback` with auditable `RebindRecord`s
- **AND** unanchored bogus entity IDs still refuse cleanly as `unresolved`

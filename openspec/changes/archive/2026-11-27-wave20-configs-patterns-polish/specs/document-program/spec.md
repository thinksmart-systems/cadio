## ADDED Requirements

### Requirement: Canonical mirror and assembly pattern program records

The Document Program SHALL support `doc.mirror`, `doc.pattern_linear`, and `doc.pattern_circular` commands using closed `#[serde(deny_unknown_fields)]` schemas, replaying deterministically across save/reload, `doc.compare`, and `doc.patch` while expanding patterned occurrences into BOM counts without duplicating solid geometry.

#### Scenario: Replay mirror and assembly pattern records deterministically

- **WHEN** a Document Program contains `doc.mirror`, `doc.pattern_linear`, or `doc.pattern_circular` records and is saved, parsed, replayed, and compared
- **THEN** canonical text round-trips identically, replay produces deterministic body/occurrence identities and BOM quantities without duplicating solid bodies, and unknown fields or invalid targets refuse cleanly by line

### Requirement: Canonical .cadio configuration directives with byte-identical empty serialization

`Document` SHALL persist named SKU configurations (`! config <name> ...`) and the active configuration (`! active_config <name>`) in canonical sorted order under `# cadio-document 2` ONLY when non-empty; documents with no configurations SHALL yield byte-identical `to_text()` and `digest()` output to baseline Schema 2 documents.

#### Scenario: Save, parse, and replay a document with ! config and ! active_config directives

- **WHEN** a document defines one or more `! config <name> ...` entries and optional `! active_config <name>`, and is serialized via `to_text()`, parsed via `Document::parse`, and replayed
- **THEN** `to_text()` emits sorted canonical `! config` and `! active_config` directives, re-serializing produces identical bytes and `digest()`, and evaluation applies the active configuration's parameter overrides deterministically

#### Scenario: Empty configurations preserve byte-identical Schema 2 output and malformed directives refuse

- **WHEN** a document has no configurations, or `Document::parse` encounters a malformed `! config` / `! active_config` directive or unknown active configuration name
- **THEN** documents with no configurations emit zero configuration directives with byte-identical `to_text()` and `digest()`, while malformed directives refuse with a structured `DocumentError` naming the line without producing a partial document

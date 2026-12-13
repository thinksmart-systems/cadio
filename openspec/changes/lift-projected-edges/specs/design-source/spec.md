## ADDED Requirements

### Requirement: Associative endpoints in Rust sketches

A lifted sketch SHALL retain the source body, edge identity and endpoint mapping for projected vertices. The sketch SHALL recompute owned vertices from the source before extrusion and reject conflicting ownership.

#### Scenario: A projected rib follows an edited plate

- **WHEN** a plate width changes in Rust and again after applying, saving and reopening the document
- **THEN** the rib follows its projected edge while its free vertex remains fixed
- **AND** mapping both endpoints to the same vertex fails without consuming undo history

#### Scenario: Reuse a projected section
- **WHEN** an extrusion, sweep or loft references a projected sketch
- **THEN** the operation consumes the same resolved outline as the sketch body, including when that body comes from the cache

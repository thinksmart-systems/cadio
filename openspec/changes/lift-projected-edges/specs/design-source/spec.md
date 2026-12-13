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

#### Scenario: Use a projection as reference geometry
- **WHEN** a user projects an edge and draws a contour away from both endpoints
- **THEN** the sketch retains the association without moving any contour vertices
- **AND** a missing edge still prevents evaluation

#### Scenario: A source lies outside the part
- **WHEN** a sketch references a body that the current Rust part cannot build
- **THEN** the lift reports the sketch and its unavailable source as incomplete, even if a local body has the same short name

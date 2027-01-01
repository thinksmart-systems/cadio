## Purpose

Help people and agents identify a mechanical feature from words or observed
geometry and determine which operations the current session can offer.

## ADDED Requirements

### Requirement: Shared offline term lookup

Cadio SHALL resolve English and Simplified Chinese names and everyday phrases
for holes, slots, bosses and fillets locally. Given the same query and session
state, Focus and the agent SHALL return the same ordered concept keys, geometric
distinctions and ambiguity outcome without requiring a model provider.

#### Scenario: Find a precisely named feature
- **WHEN** a caller searches for `counterbore` or `平底沉孔`
- **THEN** the same flat-shoulder concept ranks first and references the same example
- **AND** a repeated lookup preserves the order and leaves the document unchanged

#### Scenario: The request leaves the seat shape open
- **WHEN** the query is “hide the screw head” or “把螺丝头藏进去”
- **THEN** the result requires clarification and retains both counterbore and countersink
- **AND** it identifies flat versus conical seating as the missing choice even if only one route is available
- **AND** neither candidate becomes a default action

#### Scenario: No matching term
- **WHEN** a query matches no concept
- **THEN** lookup returns an empty candidate list without guessing a command

### Requirement: Construction and recognition have independent evidence

Cadio SHALL resolve construction links against registered commands and current
feature schemas. It SHALL identify selected geometry only from matching
recognition results on the current body and revision.

#### Scenario: A feature type is missing
- **WHEN** a term references a type absent from the active session
- **THEN** its explanation remains available with a reason for the unavailable route
- **AND** Cadio offers no substitute operation or implicit package installation

#### Scenario: Explain a selected shoulder
- **WHEN** a selected face belongs to a reported `hole_counterbore`
- **THEN** Cadio links the counterbore explanation to the reported faces and measured radii
- **AND** it distinguishes observed geometry from any recorded feature identity

#### Scenario: Several recognized features share a selected face
- **WHEN** multiple current recognition results link that face to distinct concepts
- **THEN** Cadio presents all supported matches with their evidence and leaves the choice open

#### Scenario: Recognition cannot establish a term
- **WHEN** no current recognition result supports the selection or the body has changed
- **THEN** Cadio clears stale highlights and reports the identification as unavailable until supported by fresh evidence
- **AND** it infers no construction history from a mesh or example

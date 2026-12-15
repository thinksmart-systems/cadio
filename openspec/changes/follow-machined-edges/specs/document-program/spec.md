## ADDED Requirements

### Requirement: Machining retains longitudinal rounds

Through-hole and through-rod commands SHALL retain each selected longitudinal round when its stock edge has one unambiguous descendant. They SHALL reject a lost or ambiguous selection without changing the document.

#### Scenario: Selected corners around a rod

- **WHEN** a user rounds two opposite corners, adds a through rod, resizes the plate and reopens it
- **THEN** the two selected edges remain rounded and the rod extends beyond both stock faces

#### Scenario: A selected edge is split

- **WHEN** the incident supports of a selected edge bound several resulting edges
- **THEN** the operation refuses to guess a fragment

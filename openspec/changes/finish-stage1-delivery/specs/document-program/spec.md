## ADDED Requirements

### Requirement: Profile vertices driven by projected B-Rep endpoints

A profile SHALL record the preceding source feature, persistent edge identity, and any outline vertices driven by its projected endpoints. Editing the source's dimensions, placement, or solid geometry SHALL rebuild dependent profiles atomically.

#### Scenario: Rebuild and reopen a linked outline

- **WHEN** a profile uses the endpoints of an upstream edge and a parameter edit changes that edge's length
- **THEN** the evaluated outline and extruded body follow the new endpoints
- **AND** saving and reopening preserves the result and the association

#### Scenario: Edit a projection through history and derived geometry

- **WHEN** a source is edited while a dependent sketch is past the rollback bar, or a sketch projects an occurrence or mirrored body derived from that source
- **THEN** the dependent outline follows the evaluated source geometry when shown
- **AND** a failed dependent rebuild leaves the edited source and the affected sketches unchanged

#### Scenario: Editing solid geometry that drives an outline

- **WHEN** a body edit changes an edge that drives a profile
- **THEN** the profile follows the current edge when it has a unique successor
- **AND** an edit that removes the reference or makes it ambiguous is refused before changing either body

### Requirement: Signed partial revolutions in the document program

The public revolve command and Rust DSL SHALL pass signed sweep angles to the kernel's capped revolution operation. Parameter edits and document replay SHALL use the recorded angle.

#### Scenario: Export an edited partial revolution after reopen

- **WHEN** a user creates a 90 degree revolution and edits it to a negative half-turn before saving
- **THEN** both the original and reopened edited bodies export as closed STEP solids with the corresponding analytic volumes

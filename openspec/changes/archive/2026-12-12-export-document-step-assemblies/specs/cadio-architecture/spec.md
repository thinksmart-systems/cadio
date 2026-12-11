## ADDED Requirements

### Requirement: Public STEP commands transfer placed instances

A single-body import SHALL refuse a STEP assembly. Assembly import SHALL resolve the frame for each product from its relationship regardless of endpoint order. When an evaluated document contains occurrences, `doc.export_step` without a part ID SHALL write the evaluated leaf instances with their world placements and multiplied quantities under one assembly root. An explicit part ID SHALL export that part in local coordinates.

#### Scenario: Two placements share one part

- **WHEN** a STEP assembly places the same part twice and the document imports and exports it
- **THEN** an independent reader transfers one root and finds both valid solids at their original world positions

#### Scenario: A document nests quantities and reuses a label

- **WHEN** a parent quantity places a repeated part and a second definition uses the same display name
- **THEN** the exported leaf counts multiply and the two definitions remain distinct

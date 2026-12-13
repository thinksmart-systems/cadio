## ADDED Requirements

### Requirement: Regenerated rounds retain unique references

A support edit SHALL keep the identities of a regenerated round and its boundary cells when their incident faces uniquely determine them. Ambiguous regeneration SHALL be refused.

#### Scenario: An annotated mount is resized
- **WHEN** a side push regenerates two equal rounds on a plate with a projected tangent and an annotated occurrence
- **THEN** the annotation remains on the selected end arc and the projection follows the displaced tangent
- **AND** undo, redo, reopening and changing the plate width preserve these associations

#### Scenario: Multiple arcs have indistinguishable incidence
- **WHEN** a regenerated round has two rims with the same incident faces
- **THEN** the edit is refused before publishing a new body

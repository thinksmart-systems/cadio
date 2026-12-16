## ADDED Requirements

### Requirement: Custom features lower from a typed Rust trait into grouped records

`cadio-design` SHALL provide a `CustomFeature` trait declaring a `CustomFeatureSchema` and an `apply` method that appends features to a `Part`. Applying a custom feature through `Part::apply_custom_feature` SHALL validate parameters against the schema, record all newly lowered record ids in a `CustomFeatureInstance`, and produce deterministic output on repeated builds.

#### Scenario: Applying a built-in custom feature groups its lowered records
- **WHEN** a design applies `cadio.std/counterbore_hole` or `cadio.std/mounting_boss` to a `Part`
- **THEN** the resulting `Document` contains the lowered modeling records and one `CustomFeatureInstance` listing those member record ids and authored parameter values

#### Scenario: Invalid custom feature parameters are refused before lowering
- **WHEN** a caller supplies a parameter outside its schema bounds or of the wrong type
- **THEN** `Part::apply_custom_feature` returns a structured refusal and leaves the `Part` unchanged

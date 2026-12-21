## ADDED Requirements

### Requirement: Agents and the shell discover, apply, edit, and suppress custom features

`cadio-app` SHALL expose typed commands to list registered custom feature schemas (`doc.list_custom_features`), apply a custom feature (`doc.apply_custom_feature`), edit its parameters to regenerate its member records (`doc.edit_custom_feature`), and toggle suppression for the whole custom feature (`doc.set_custom_feature_suppressed`).

#### Scenario: Editing a custom feature regenerates its geometry in place
- **WHEN** a caller applies a custom feature and then invokes `doc.edit_custom_feature` with updated parameters
- **THEN** the instance keeps its identity, its lowered member records are replaced with the newly generated records, and the solid volume reflects the new parameters

#### Scenario: Suppressing a custom feature suppresses all of its member records
- **WHEN** a caller invokes `doc.set_custom_feature_suppressed` with `suppressed: true`
- **THEN** the custom feature instance is marked suppressed and all of its member records are suppressed together

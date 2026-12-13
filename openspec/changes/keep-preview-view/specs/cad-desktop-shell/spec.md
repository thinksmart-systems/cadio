## ADDED Requirements

### Requirement: Preview geometry in the active view
The desktop SHALL display a model edit preview with the same isolation and radial explode settings as the committed scene, and SHALL update an open editing card when those settings change.

#### Scenario: Edit an isolated plate in an assembly
- **WHEN** the user opens a face edit on the isolated plate or drags its rotation handle
- **THEN** its neighbours stay invisible throughout the preview

#### Scenario: Change the display while a card is active
- **WHEN** the user ends isolation and explodes the assembly before committing an edit
- **THEN** the preview displays each visible part at its resulting exploded position
- **AND** applying the edit adds only one model undo step

#### Scenario: Change the display during an incomplete mate adjustment
- **WHEN** the user enters an incomplete distance and changes isolation or explode
- **THEN** the previous placement stays hidden and the incomplete value still blocks Apply
- **AND** correcting the distance restores the preview in the current view

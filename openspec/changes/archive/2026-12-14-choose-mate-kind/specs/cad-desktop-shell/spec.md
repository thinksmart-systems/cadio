## ADDED Requirements

### Requirement: Choose and commit a mate in the native wizard
The native wizard SHALL show the selected face pair and the mate kind. A user selection SHALL take precedence over geometry-based suggestions. The displayed scalar SHALL be committed with the chosen kind.

#### Scenario: Choose distance on planar faces
- **WHEN** the user picks two faces, chooses Distance, enters a partial number and clicks Apply
- **THEN** no mate or undo record is created
- **WHEN** the number is completed and Apply is clicked
- **THEN** the new mate has the entered distance and contributes one undo step

#### Scenario: Override a concentric suggestion
- **WHEN** two cylindrical faces suggest Concentric and the user selects Coincident
- **THEN** confirmation applies Coincident

## ADDED Requirements

### Requirement: Applying a typed task uses its displayed values

A typed task SHALL evaluate the current input without requiring Return. Incomplete input SHALL prevent the previous value from being applied.

#### Scenario: Edit a distance and apply directly
- **WHEN** a designer changes a face offset and clicks Apply without pressing Return
- **THEN** the preview and committed shape use the displayed distance and one undo restores the original body

#### Scenario: Apply with an incomplete distance
- **WHEN** the distance consists of a minus sign
- **THEN** the preview clears and Apply leaves the document and undo history unchanged
- **AND** completing the negative distance permits a new preview and commit

#### Scenario: Switch the active dimensions
- **WHEN** a designer switches from a two-sided chamfer to an equal chamfer or from a face translation to an offset
- **THEN** inactive dimensions no longer block a valid preview or commit
- **AND** editing a translation component updates the vector and replacing the vector updates all three components

#### Scenario: Remove an optional task value
- **WHEN** a designer clears either loft tangent or an optional feature name
- **THEN** preview and Apply omit the cleared value and keep the remaining inputs

#### Scenario: Type the pattern mode
- **WHEN** a designer replaces linear with circular one character at a time
- **THEN** the input remains mounted through each incomplete prefix and no stale preview is shown
- **AND** Apply records one circular pattern in one undo step

#### Scenario: Submit the current mode without toggling it
- **WHEN** a designer changes the pattern mode and presses Return before Apply
- **THEN** the assigned mode remains selected and the toggle action is never rendered as an editable value

#### Scenario: Retarget a task to another body
- **WHEN** a designer changes the target of an open task
- **THEN** face and edge references from the previous body disappear from both the inputs and the preview
- **AND** independent dimensional inputs retain their values and unfinished dimensions still block Apply

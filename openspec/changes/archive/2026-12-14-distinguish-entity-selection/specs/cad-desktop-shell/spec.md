## ADDED Requirements

### Requirement: Whole-entity picks have no implicit face or edge

A whole-entity pick SHALL identify the object without supplying a subentity index to commands, measurement or direct manipulation.

#### Scenario: An object is selected before opening push and pull
- **WHEN** a designer selects a body in the browser and attempts to apply an offset without a face
- **THEN** the task has no preview and cannot change the document or undo history
- **AND** explicitly picking face zero permits a preview and one undoable edit

#### Scenario: A task follows a different object
- **WHEN** the designer cycles to another body during a face task
- **THEN** the new target has no selected face until one is explicitly picked

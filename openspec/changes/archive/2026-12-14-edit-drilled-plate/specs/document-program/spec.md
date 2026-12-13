## ADDED Requirements

### Requirement: Edits made after drilling participate in the plate recipe

A drilled plate SHALL retain planar displacements, bore offsets, bore translations and vertical rounds after resizing and reopening.

#### Scenario: An upstream change collapses the edited hole
- **WHEN** an inward wall offset would reduce the requested radius to zero
- **THEN** the command is refused with no change to the model or undo depth
- **AND** a valid resize and subsequent export preserve the edited hole and plate

## ADDED Requirements

### Requirement: Inspect mechanical terms in the Focus palette

Focus SHALL display non-executing term suggestions alongside existing matches
for a nonblank query. Inspecting a suggestion SHALL preserve the active
document, revision, selection and undo history and SHALL NOT submit an agent
prompt. Existing command, document and explicit agent actions SHALL remain
available through their usual paths.

#### Scenario: Compare two seats before choosing a modeling action
- **WHEN** a person opens the screw-head suggestions with the keyboard or pointer
- **THEN** Focus shows the flat shoulder and conical seat as different choices
- **AND** choosing either explanation or dismissing it applies no edit
- **AND** clearing the query restores the regular palette including unavailable commands and recent documents

#### Scenario: Use a discovered counterbore on the active part
- **WHEN** the user explicitly starts the counterbore operation from its explanation
- **THEN** Focus obtains the target from the active part and exposes the current feature parameters
- **AND** the pilot uses the +Z face of a plate spanning `−t/2` to `+t/2` in Z with `plate_thickness` equal to the measured thickness `t`
- **AND** cancellation or refusal leaves the part intact and a successful commit creates one undoable edit

#### Scenario: The example cannot be applied to the selected stock
- **WHEN** the plate is tilted or offset in Z, or the target or feature schema changes before commit
- **THEN** Focus blocks the handoff with a reason and requires a fresh compatible target and schema
- **AND** no edit is attempted with an example ID, stale parameters or the sample plate thickness

### Requirement: Examples run independently of the active document

Focus SHALL present a parameterized Cadio example for each pilot contrast with
the distinguishing geometry highlighted in 3D. The example SHALL use an
isolated evaluation and expose its source and dimensions for inspection.

#### Scenario: Change an example dimension
- **WHEN** a person changes the example counterbore diameter from 11 to 14 mm
- **THEN** the shoulder highlight follows the rebuilt example and its through diameter remains 6.6 mm
- **AND** the active document retains its original geometry and history

#### Scenario: Example evaluation fails
- **WHEN** an example uses a recess depth greater than the plate thickness
- **THEN** Focus reports the refusal and never presents stale geometry as the requested result
- **AND** the user can correct the example or return to the unchanged document

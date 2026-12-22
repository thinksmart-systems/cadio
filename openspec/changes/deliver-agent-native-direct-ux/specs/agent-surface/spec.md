## ADDED Requirements

### Requirement: Proposed agent patches render as a 3D Ghost Preview before acceptance

Whenever an agent submits a proposed `Patch` (`docs/adr/0029`) targeting the active document, the desktop shell SHALL evaluate the candidate in an isolated shadow session and render a 3D Ghost Preview directly in the viewport distinguishing added volume from removed volume alongside explicit `Accept`, `Reject`, and `Refine` controls. The live document SHALL NOT be mutated until the user clicks `Accept`, and clicking `Reject` SHALL discard the preview with zero impact on revision or undo history.

#### Scenario: Accepting a Ghost Preview applies the patch atomically in one undo step

- **WHEN** an agent proposes a patch that adds a boss and cuts a bore on a bracket, the user inspects the translucent green/red Ghost Preview in the viewport, and clicks `Accept`
- **THEN** the live document advances by one revision, records one atomic undo step, and clears the Ghost Preview overlay

#### Scenario: Rejecting a Ghost Preview leaves the live document untouched

- **WHEN** an agent proposes a patch and the user clicks `Reject` on the Ghost Preview bar
- **THEN** the Ghost Preview overlay is removed and the live document's geometry, revision, and undo stack remain byte-for-byte identical to before the proposal

#### Scenario: Refused patch surfaces a structured diagnostic without mutating state

- **WHEN** an agent proposes a patch whose shadow evaluation hits a kernel refusal
- **THEN** the shell displays the structured `RefusalCard` with remediation instead of a broken preview and leaves the live document untouched

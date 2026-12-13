## ADDED Requirements

### Requirement: Rebuild edited cut results without retargeting the edit

When an operand changes, a subtraction SHALL replay ordered planar offsets and moves on uniquely identifiable trims of the stock. The stock face must retain its identity and unique local outward direction. The result must have one matching oriented plane at the expected position after preceding edits. Untracked changes and ambiguous or missing targets SHALL prevent destructive rebuilds.

#### Scenario: A through hole changes the face order

- **WHEN** a plate cap is offset and moved, then the cutter enters the plate
- **THEN** the rebuilt plate contains the hole and both cap changes
- **AND** resizing the stock after a save and reopen applies each edit once

#### Scenario: A cut separates the edited cap into two pieces

- **WHEN** changing the stock dimensions or tool placement splits the edited cap
- **THEN** rebuilding refuses with the source face in the diagnostic
- **AND** the operands, result, revision and undo history are unchanged

#### Scenario: A named parameter moves the tool before the direct edit replays

- **WHEN** a parameter binding changes the original placement of the tool
- **THEN** the document SHALL resolve the recorded stock face against the new cut before dispatching the edit
- **AND** opening the resulting document produces the same trimmed face and volume

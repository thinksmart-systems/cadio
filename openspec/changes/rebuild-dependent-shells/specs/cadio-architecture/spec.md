## ADDED Requirements

### Requirement: Shells follow their evaluated solid inputs

A direct change to a source solid or its placement SHALL rebuild dependent shells and their occurrences before commit. The live shell, replay and reopened document SHALL agree on the boundary and persistent references. A collapsed cavity SHALL refuse the edit with a reason and preserve the prior document and undo history.

#### Scenario: A taller enclosure

- **WHEN** the 100 by 65 mm enclosure with a 2.5 mm wall grows from 30 to 38 mm with the bottom fixed through a direct edit or a parameter binding
- **THEN** the derived shell measures 44650 mm³ and its opening reference resolves after undo, redo, save and reopen

#### Scenario: The cavity no longer fits

- **WHEN** the thickness of the floor reaches or exceeds the full stock depth in a convex open box
- **THEN** the shell operation refuses the missing cavity and leaves the original stock intact

## ADDED Requirements

### Requirement: Three-way engineering merge candidates

The model SHALL reconcile independent edits by stable record and input identity and return a named conflict for incompatible changes. A caller SHALL replay the candidate before writing it.

#### Scenario: Independent dimensions change
- **WHEN** one branch changes width and the other changes height in the same statement
- **THEN** both dimensions survive and reversing the branch arguments yields the same candidate

#### Scenario: Replacing or deleting an engineering target
- **WHEN** a competing edit would be hidden by a later assignment or removal
- **THEN** the merge reports the displaced feature dimension, placement axis, constraint list, mate or operation
- **AND** omitted placement coordinates reset, omitted optional constraints persist and successive relative changes compose

#### Scenario: A formula loses an input
- **WHEN** a binding or intermediate formula disconnects an edited input, including an inactive configuration override
- **THEN** the merge reports the affected dimension and preserves both alternatives
- **AND** independent changes to retained inputs are evaluated together

#### Scenario: Two commands edit the same sketch
- **WHEN** a replacement hides a point, bound coordinate, segment dimension or arc on the same directed segment
- **THEN** the merge names the affected list or segment and refuses the candidate
- **AND** edits to separate identifiable arcs or an independent extrusion depth can be combined

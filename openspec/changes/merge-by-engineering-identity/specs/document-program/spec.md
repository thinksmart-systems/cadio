## ADDED Requirements

### Requirement: Three-way engineering merge candidates

The model SHALL reconcile independent edits by stable record and input identity and return a named conflict for incompatible changes. A caller SHALL replay the candidate before writing it.

#### Scenario: Independent dimensions change
- **WHEN** one branch changes width and the other changes height in the same statement
- **THEN** both dimensions survive and reversing the branch arguments yields the same candidate

#### Scenario: A later assignment disconnects a dimension or its inputs
- **WHEN** a later assignment replaces a changed source dimension, its binding or an edited input, including through an intermediate formula or inactive override
- **THEN** the merge names the affected feature dimension and returns no candidate
- **AND** independent changes to the inputs of a retained expression are evaluated together

#### Scenario: Two commands edit the same sketch
- **WHEN** an inspector replaces points edited directly or through a bound coordinate, or an arc replaces another edit to the same directed segment
- **THEN** the merge names the point list or affected arc and preserves both alternatives
- **AND** edits of separate identifiable arcs can be combined

#### Scenario: A later placement resets an axis
- **WHEN** one author changes a position and another appends a placement that replaces or resets that coordinate
- **THEN** the merge names the overwritten axis and refuses the candidate
- **AND** successive relative offsets remain distinct operations in program order

#### Scenario: Two commands replace one engineering value
- **WHEN** concurrent changes replace the same sketch constraints or the same scalar mate value through different commands
- **THEN** the conflict identifies the constraint list or joint value
- **AND** omitting the optional constraint list leaves it intact

#### Scenario: A removed target has concurrent edits
- **WHEN** one branch deletes a feature or mate whose operations or anchors changed on the other branch
- **THEN** the merge reports the affected engineering target and preserves both alternatives

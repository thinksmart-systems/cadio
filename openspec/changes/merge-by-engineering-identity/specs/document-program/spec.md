## ADDED Requirements

### Requirement: Three-way engineering merge candidates

The model SHALL reconcile independent edits by stable record and input identity and return a named conflict for incompatible changes. A caller SHALL replay the candidate before writing it.

#### Scenario: Independent dimensions change
- **WHEN** one branch changes width and the other changes height in the same statement
- **THEN** both dimensions survive and reversing the branch arguments yields the same candidate

#### Scenario: A later operation would obscure an edit
- **WHEN** a source number and an appended assignment change the same feature dimension to different values
- **THEN** the merge identifies the affected dimension and returns no candidate

#### Scenario: An assignment would mask a bound dimension
- **WHEN** a later assignment would discard a change to an inspector expression or its named inputs
- **THEN** the merge reports the affected feature dimension, including changes to inactive overrides
- **AND** independent changes to the inputs of a retained expression are evaluated together

#### Scenario: A named formula loses an input
- **WHEN** one author changes an input and another disconnects it from a feature by replacing an intermediate formula
- **THEN** the merge reports the affected dimension even if its binding name is unchanged

#### Scenario: A later assignment replaces a sketch
- **WHEN** an inspector edit replaces the point list that another branch changed directly or through a bound coordinate
- **THEN** the whole list is compared as one feature parameter and the conflict names that parameter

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

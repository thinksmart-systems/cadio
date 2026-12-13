## ADDED Requirements

### Requirement: Closing edge inference
The workbench SHALL infer an axis constraint for a closing edge only when finishing an open outline with automatic constraints enabled. Continuing the outline SHALL preserve the actual picked geometry.

#### Scenario: Extend an apparent rectangle
- **WHEN** the user draws three aligned sides and continues with a diagonal
- **THEN** the next segment remains diagonal after Finish, save and reopen

#### Scenario: Close the aligned profile
- **WHEN** the user undoes the extension and clicks the starting vertex
- **THEN** the closing axis constraint persists with the other three sides

## ADDED Requirements

### Requirement: Resolve the reviewed product in its own directory

The runner SHALL use the input file location for standalone and plan base replay. Proposal replay, preview and application SHALL resolve links from the proposal location. A missing component SHALL prevent a successful review.

#### Scenario: Review a linked product
- **WHEN** a CLI plan runs outside the directory of a linked assembly and its proposal is written alongside the base
- **THEN** the standalone run, plan, review and application measure the same plate

#### Scenario: Remove a component
- **WHEN** the linked plate disappears
- **THEN** the review fails before changing the open document

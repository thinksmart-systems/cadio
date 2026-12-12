## ADDED Requirements

### Requirement: A selected entity must have one successor

A persisted face or edge selection SHALL NOT choose by identifier order or expand silently when it names multiple successors. A tie in the best geometry matches SHALL NOT choose an arbitrary winner.

#### Scenario: An operation splits a plate
- **WHEN** a slot severs the selected top face and a push references its original identifier
- **THEN** the push is refused without modifying geometry, records, selection history or undo depth
- **AND** selecting a specific surviving face can still edit that half

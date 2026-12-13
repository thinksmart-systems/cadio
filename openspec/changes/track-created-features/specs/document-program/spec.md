## ADDED Requirements

### Requirement: Ordered multi-feature creation

A command that creates multiple features SHALL record all their IDs in creation order. Replay SHALL validate this order even when command recording is disabled.

#### Scenario: A pattern with two-digit IDs
- **WHEN** a linear pattern of twelve occurrences is saved and replayed
- **THEN** all twelve IDs retain their original order
- **AND** a saved list with the first and last IDs exchanged fails identity validation

## ADDED Requirements

### Requirement: Preserve STEP product display names

The STEP assembly reader and writer SHALL preserve product display text independently of the definition identifier.

#### Scenario: A placed product has a non-ASCII name
- **WHEN** the source uses Part 21 hex escapes, punctuation or quoted apostrophes
- **THEN** the application reads the decoded name
- **AND** the output round-trips that name and keeps distinct definitions separate

## ADDED Requirements

### Requirement: Replay outcomes and public responses

Internal replay SHALL run the same typed commands and enforce validation and identity without requiring a serialized response. Public calls SHALL return the complete response even when command recording is disabled.

#### Scenario: Call after replay
- **WHEN** a caller creates a second slot in a replayed session
- **THEN** the command reports the new identity and the same measurements as the original slot
- **AND** invalid dimensions still fail without adding a feature

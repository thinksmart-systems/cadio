## ADDED Requirements

### Requirement: Reconstruct nested Rust assemblies

A lifted design SHALL retain each recoverable subassembly definition once, with parent-local positions and quantities. A partial projection SHALL NOT claim to be complete.

#### Scenario: Shared carrier
- **WHEN** the same product is used at two distinct mounts with the same local contents
- **THEN** lifting and evaluating the result restores both world placements, counts and product paths

#### Scenario: Divergent copies
- **WHEN** copies of a common mount cannot represent the recorded quantity or contents
- **THEN** the Rust projection reports the unsupported records and does not silently flatten the hierarchy

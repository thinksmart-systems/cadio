## ADDED Requirements

### Requirement: Keep nested placements relative to their mounts

An occurrence SHALL record its placement relative to the immediate parent. Each parent and leaf SHALL retain bindings to its own dimensions. Replay SHALL compose the resolved path into a world placement and Rust recovery SHALL preserve expressions.

#### Scenario: Move and rotate a carrier
- **WHEN** a configuration changes the carrier translation and angle and its leaf offset
- **THEN** the saved, reopened and reapplied assembly places all copies at the configured position, and switching rows restores the other transform

#### Scenario: Divergent definitions
- **WHEN** two instances of the same carrier use different bindings with equal numeric values
- **THEN** source recovery reports incomplete coverage instead of merging those definitions

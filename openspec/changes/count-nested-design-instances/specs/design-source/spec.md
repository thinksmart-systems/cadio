## ADDED Requirements

### Requirement: Nested quantities in design programs and bills

Each design occurrence SHALL count every parent mount in its total quantity. Source evaluation and compiled emission SHALL agree on the solved placement and count.

#### Scenario: Repeated carrier in a configuration
- **WHEN** three carriers each hold two copies of one plate
- **THEN** the solved occurrence has quantity six and the configuration bill measures six plates

#### Scenario: Unrepresentable variant
- **WHEN** a cycle, a missing part or an out-of-range placement quantity prevents a complete configuration bill
- **THEN** the batch refuses with a reason before writing any files

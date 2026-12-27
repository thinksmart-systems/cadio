## ADDED Requirements

### Requirement: Bind benchmark results to the executed trial

The benchmark scorer SHALL preserve the frozen manifest identity, execution mode, channel and attempt when recounting scores. Each represented channel SHALL retain the full scheduled task denominator.

#### Scenario: Recount a recorded benchmark

- **WHEN** the scorer reads a current scorecard for the same manifest
- **THEN** it recomputes totals from the recorded trials, retains missing tasks and reports each attempt separately
- **AND** an incomplete offline result or a false pass retains exit code 1
- **AND** it rejects older formats, a different manifest or conflicting trial identities with exit code 2 before publishing a score

#### Scenario: A recorded success contradicts its checks

- **WHEN** a trial claims a pass with an absent, unknown or unsuccessful required check
- **THEN** recounting rejects the inconsistent scorecard before publishing a score

#### Scenario: Headless replay and channel separation

- **WHEN** the user selects GUI or mixed input for an offline MCP replay
- **THEN** the runner refuses that label before invoking Cadio
- **WHEN** the same task passes in one channel and fails in another
- **THEN** the combined score includes two scheduled outcomes for that task and one success

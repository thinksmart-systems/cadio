## ADDED Requirements

### Requirement: Measure the placed product during review

Review SHALL measure the same active product as the engineering report, including each placement multiplicity and excluding its extra definition.

#### Scenario: Resize a repeated plate
- **WHEN** the width of a plate placed six times changes
- **THEN** review reports the volume change of six plates and counts their faces and edges exactly once per instance

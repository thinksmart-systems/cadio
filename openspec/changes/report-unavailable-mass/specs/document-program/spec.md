## ADDED Requirements

### Requirement: An unavailable measurement propagates through totals

Import SHALL retain supported geometry and placements when the kernel refuses a mass measurement. Affected features and bill rows SHALL report the reason. An assembly or document total SHALL be null if a contributing measurement is unavailable and identify the affected features. Volume deltas SHALL require both operands.

#### Scenario: A measurable plate and a swept part share a document

- **WHEN** the integral for the swept part is unsupported
- **THEN** the plate retains its measurements, both quantities remain available and the document reports no partial volume

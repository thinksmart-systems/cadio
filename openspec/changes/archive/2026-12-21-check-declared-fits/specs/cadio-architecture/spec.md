## ADDED Requirements

### Requirement: Declared fits govern gap diagnostics

The document lint command SHALL evaluate each active fit against its placed pair. A measured gap outside the declared band SHALL produce a finding naming the pair, expected band and measured distance. A permitted positive clearance SHALL take precedence over a generic near-gap warning. Missing partners, unavailable distances and unknown interference SHALL remain unverified and SHALL prevent a clean result.

#### Scenario: A raised lid

- **WHEN** a seat declares zero gap and a lid is lifted 2 mm
- **THEN** lint reports the 2 mm mismatch, even though no volume overlaps

#### Scenario: The declared clearance is intentional

- **WHEN** the assembly measures the requested 0.125 mm clearance within tolerance
- **THEN** the pair emits no unintended near-gap warning

#### Scenario: A required partner is unavailable

- **WHEN** the pair cannot be measured or an endpoint has no evaluated placement
- **THEN** the result is unverified and the draft remains intact

#### Scenario: A definition has multiple placements

- **WHEN** a fit names two part definitions
- **THEN** it is measured on each visible pair of their instances and identifies the specific pair outside the band
- **AND** a fit naming an individual occurrence applies only to that occurrence

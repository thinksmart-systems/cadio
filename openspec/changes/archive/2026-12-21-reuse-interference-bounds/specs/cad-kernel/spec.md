## ADDED Requirements

### Requirement: Batched interference preserves pairwise evidence

For an ordered set of placed bodies and one tolerance the kernel SHALL evaluate each unordered pair once in lexicographic input-index order. It SHALL retain each body's face bounds only for the current batch. A pair SHALL report the same overlap, provenance, clearance or refusal as an individual interference measurement.

#### Scenario: An invalid body lies between valid members

- **WHEN** a batch contains an empty member, overlapping and nested members, and a distant member
- **THEN** only pairs involving the empty member are refused and every other result equals the corresponding individual check

#### Scenario: Checking a large family

- **WHEN** a project checks 40 non-overlapping thousand-sided prisms
- **THEN** the report includes all 40 wall measurements and clearance for 780 pairs within the existing scale bound

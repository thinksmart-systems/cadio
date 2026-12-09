## ADDED Requirements

### Requirement: Offline STEP corpus benchmark contract

Cadio SHALL provide an offline, deterministic STEP corpus benchmark contract over repository
fixtures (`fixtures/exchange/` and optional local corpus directories) that records per-fixture
parse/topology/tessellation outcomes, explicit named refusals, entity counts, and elapsed timings
without network access or unreviewed third-party fixture admission.

#### Scenario: Offline STEP corpus run reports deterministic outcomes and named refusals

- **WHEN** the offline STEP corpus benchmark executes against the fixture set
- **THEN** each fixture produces deterministic pass or named-refusal classification, entity counts,
  and timing metrics without mutating tracked repository provenance boundaries

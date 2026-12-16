## ADDED Requirements

### Requirement: A blend evaluation separates construction from intent

An evaluation SHALL record the request, units, hard limits, adjustable targets
and tolerance before solving. It SHALL report solid validity, measured deviations
and any unmeasured requirement separately. A strict rolling-ball fillet SHALL
require the specified radius and contact on the specified supports within
tolerance. A design blend MAY move contacts only within declared freedoms and
SHALL report the adjustment. A sampled check SHALL state its coverage.

#### Scenario: Rollover changes the effective radius

- **WHEN** a kernel builds a closed 1 mm full round for a strict 2.5 mm request with a 0.001 mm tolerance
- **THEN** construction succeeds and the radius requirement fails with the measured deviation, even if the display mesh is closed

#### Scenario: A protected flange moves

- **WHEN** a design blend may vary its width but displaces the mounting face beyond its declared tolerance
- **THEN** the candidate fails the protected-face check even if both seams meet their continuity target

### Requirement: Comparisons preserve the problem and the denominator

The evaluator SHALL keep one outcome per scheduled case and strategy, including
unavailable inputs, refusals, failures and budget exhaustion. It SHALL score
only like contracts together and SHALL require independent checks and
deterministic replay before accepting a candidate for review.

#### Scenario: Only the second order builds

- **WHEN** the first operation order fails and the second meets all requirements
- **THEN** the search has one successful case with two recorded attempts and the selected recipe replays without search

#### Scenario: Imported topology cannot identify the requested edge

- **WHEN** STEP import succeeds but the benchmark's selector is ambiguous
- **THEN** report the import outcome and the unresolved selection, keeping the case in the scheduled count without awarding a blend pass

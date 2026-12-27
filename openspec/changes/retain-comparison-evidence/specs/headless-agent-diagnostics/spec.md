## ADDED Requirements

### Requirement: Comparison verdicts remain independently checkable offline

The comparison runner SHALL keep local evidence for each attempt and verify
its integrity before publishing a report, resuming or regrading. It SHALL
retain reported usage when file capture fails and block reuse of that run.

#### Scenario: Recheck an existing delivery

- **WHEN** a reviewer regrades a completed attempt offline
- **THEN** the verifier checks the retained delivery and a fresh native export where applicable, using the recorded requirements and required readers without changing the original evidence or invoking a model

#### Scenario: A trial loses its evidence

- **WHEN** a declared file changes or disappears during capture or before reporting
- **THEN** the runner refuses publication and cannot resume with incomplete evidence

#### Scenario: Partial files survive a timeout

- **WHEN** an attempt times out after writing files
- **THEN** the runner retains the available files and refuses to regrade the timeout as a completed attempt

## ADDED Requirements

### Requirement: A resolved document must build in all declared configurations

Patch review and application SHALL check the saved selection and every other
declared configuration using the same replay as the Git merge driver. Failure
SHALL identify the failing configuration and leave the open document unchanged.

#### Scenario: Manual resolution breaks a smaller plate
- **WHEN** a reviewer proposes a positive default width but a negative width in the inactive small configuration
- **THEN** review and application refuse the proposal and name the failing configuration

#### Scenario: A corrected document arrives after review
- **WHEN** a manual correction changes the candidate after an earlier review
- **THEN** applying with the earlier digest fails and applying after fresh review succeeds in a single undo step

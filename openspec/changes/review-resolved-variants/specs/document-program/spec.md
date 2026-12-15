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

### Requirement: Engineering comments identify the reviewed change

A patch review SHALL accept engineering comments bound to the base and proposal
digests and a changed record with its optional parameter. The review command
and native review panel SHALL present comments on the identified changes.
Comments SHALL leave the engineering document and undo history untouched.

#### Scenario: Two changes to a single record
- **WHEN** a review comment names a changed width on a plate whose height also changed
- **THEN** the comment accompanies the width alone

#### Scenario: Review context expires
- **WHEN** a comment names a different revision, an absent change or a blank message
- **THEN** the review refuses the comments without altering the open document

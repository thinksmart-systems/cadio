## ADDED Requirements

### Requirement: Current assembly findings in the native inspector

The native inspector SHALL offer an explicit assembly check when a fit declaration is active. It SHALL display the result of the shared diagnostic command only for the checked document, revision and rollback position. A failed or unverified check SHALL NOT be shown as a clean result.

#### Scenario: A lid sits above its declared seat

- **WHEN** the user checks a lid 2 mm above a required zero clearance seat
- **THEN** the inspector reports the measured excess clearance even without a collision
- **AND** the user can continue editing the draft

#### Scenario: The active configuration changes

- **WHEN** a checked assembly changes configuration or another tab becomes active
- **THEN** the previous result is absent from the new view
- **AND** a new check on an interfering configuration reports overlap

#### Scenario: No measurement is available

- **WHEN** the partner of a declared fit is hidden
- **THEN** the inspector reports the missing pair without claiming success

#### Scenario: The rollback bar changes which bodies participate

- **WHEN** the user checks a seated pair and rolls forward to include an interfering body
- **THEN** the clean result disappears and checking again reports interference
- **AND** rolling back past the interfering body hides the previous interference result

#### Scenario: A recovered document has the same history position

- **WHEN** the user recovers a different assembly with the same revision and rollback position
- **THEN** the previous report disappears and checking again evaluates the recovered geometry
- **AND** a failed recovery keeps the current document and its report

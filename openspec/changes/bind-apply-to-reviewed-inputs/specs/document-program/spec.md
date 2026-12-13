## ADDED Requirements

### Requirement: Apply checks both sides of the review

The command and desktop SHALL apply only a reviewed base and a reviewed proposal. An already applied result SHALL keep the session and its history unchanged.

#### Scenario: The base is saved again
- **WHEN** a reviewed base has since been edited and saved
- **THEN** even explicit discard refuses with both base digests and preserves the local document

#### Scenario: Repeated acceptance
- **WHEN** an identical request follows a successful application
- **THEN** the document, revision and undo depth stay unchanged

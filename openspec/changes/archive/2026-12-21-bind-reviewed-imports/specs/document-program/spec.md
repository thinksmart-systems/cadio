## ADDED Requirements

### Requirement: Patch review identifies imported content

A review SHALL bind the base and proposed document to the external content consumed by their imports, including imports reached through subassemblies and configured links. Acceptance SHALL check the reviewed inputs before replacing the session or treating the request as a retry.

#### Scenario: An input is replaced or removed
- **WHEN** a reviewed STEP input changes bytes at the same path or goes missing before acceptance
- **THEN** application refuses and preserves geometry, revision, dirty state and undo and redo history

#### Scenario: Input bytes are restored
- **WHEN** a file is rewritten with the reviewed content and both documents still match the review
- **THEN** the patch applies and repeating it leaves history unchanged

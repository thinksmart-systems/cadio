## ADDED Requirements

### Requirement: A placed product retains its ancestry

STEP assembly transfer SHALL preserve the parent chain, local frames, shared definitions and world geometry of placed products through document replay. An assembly's own solid SHALL transfer alongside its children.

#### Scenario: Branches share a definition

- **WHEN** two instances of a cluster and their parent all place the same pin
- **THEN** the exported root and cluster refer to one pin definition, and three pins transfer at their evaluated positions

## ADDED Requirements

### Requirement: Custom feature instances persist canonically alongside lowered records

A document SHALL persist custom feature instances as canonical `! custom_feature <id> <json>` metadata lines recording the feature's `type_id`, `version`, `display_name`, authored `params`, `member_records`, and `suppressed` state, while keeping the lowered atomic operations as ordinary `+` program records. A document without custom features SHALL serialise identically to documents before this requirement.

#### Scenario: Round-trip without the authoring plugin
- **WHEN** a document containing a custom feature instance is saved and reopened in a session that does not have that custom feature registered
- **THEN** parsing succeeds, canonical re-serialisation produces identical bytes, and replaying the lowered `+` records reproduces the exact geometry

#### Scenario: Malformed or duplicate custom feature metadata is refused
- **WHEN** a document declares two custom feature instances with the same id or invalid JSON payload
- **THEN** `Document::parse` refuses the document with a structured `DocumentError`

## ADDED Requirements

### Requirement: Bore wall edits follow their cutting cylinder

The document SHALL keep an offset or translation of a uniquely identified bore wall relative to the single cutter through upstream changes and replay.

#### Scenario: Moving and resizing the cutter
- **WHEN** a hole is narrowed and moved directly, the cutter moves, its bound radius changes and the saved document reopens
- **THEN** the resulting hole uses the updated cutter axis and radius with both edits applied once in order

#### Scenario: A radius change would close the bore
- **WHEN** an upstream radius no longer leaves a positive hole after the offset
- **THEN** the edit is refused without replacing the document or consuming an undo step

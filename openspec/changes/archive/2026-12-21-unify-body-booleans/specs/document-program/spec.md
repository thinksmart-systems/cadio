## ADDED Requirements

### Requirement: Consistent Boolean boundaries

Interactive execution, design rebuild and replay SHALL evaluate a body Boolean with the same ordered operands and alignment policy through cellular fusion. They SHALL retain the same boundary when a tolerance below linear resolution is specified. An empty intersection SHALL fail without retrying under a different tolerance or modifying the document.

#### Scenario: A tool extends through both caps

- **WHEN** a Boolean combines a plate and a taller tool with and without a tolerance below linear resolution
- **THEN** each operation produces the same topology and volume in both runs
- **AND** the recorded operation reconstructs the same solid on reopen

#### Scenario: Alignment collapses the intersection

- **WHEN** the requested alignment moves two opposing faces into contact and removes all material from the intersection
- **THEN** the command refuses without creating a result or consuming either operand

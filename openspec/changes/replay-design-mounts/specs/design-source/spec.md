## ADDED Requirements

### Requirement: Saved design occurrences retain parent mounts

The typed occurrence command SHALL retain parent-local frames alongside solved world placement and quantity in a saved nested design.

#### Scenario: Reopen an active configuration
- **WHEN** a nested design is saved with a selected width, reopened and exported
- **THEN** the physical quantity, transformed plate centers, plate volume and carrier hierarchy agree with the design

#### Scenario: Invalid parent mount
- **WHEN** a parent count is zero or a product repeats on its own path
- **THEN** the command refuses without advancing the program

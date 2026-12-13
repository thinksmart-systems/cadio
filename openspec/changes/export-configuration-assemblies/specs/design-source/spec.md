## ADDED Requirements

### Requirement: Positioned STEP for each configuration

When a project declares assemblies and requests STEP, each configuration export SHALL include assembly.step with the solved hierarchy, quantities and placements alongside the individual part files.

#### Scenario: Three carriers holding two plates each
- **WHEN** the selected plate size is evaluated and the carriers are placed under a rotated parent
- **THEN** one product contains three carrier mounts and six placed plates with the dimensions and volume of the selected bill

#### Scenario: Output path collision
- **WHEN** a part export already uses the assembly filename
- **THEN** the batch reports the collision before writing any file

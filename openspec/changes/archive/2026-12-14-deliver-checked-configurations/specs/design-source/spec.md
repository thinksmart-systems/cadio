## ADDED Requirements

### Requirement: Deliver all checked rows from a generated project

For a configured project, the generated builder SHALL evaluate the same rows and policy for check and export. Export SHALL prepare each row’s BOM and declared formats before writing any output. It SHALL refuse unresolved parts and conflicting file destinations.

#### Scenario: One failing row
- **WHEN** the selected row passes but another row exceeds its mass limit
- **THEN** export exits with findings without creating any files

#### Scenario: Two passing rows
- **WHEN** a project with two configurations exports STEP and drawings
- **THEN** each directory includes its own BOM, part files and the assembly STEP when applicable

#### Scenario: Ambiguous destinations
- **WHEN** two configurations differ only in letter case
- **THEN** neither directory is written

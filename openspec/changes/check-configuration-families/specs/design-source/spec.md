## ADDED Requirements

### Requirement: Evaluate every configured product in generated checks

A generated project SHALL display the selected dimensions and report a named result for every configured variant under the project policy. A failing inactive row SHALL produce a findings exit code.

#### Scenario: Review a family from the workbench
- **WHEN** the selected configuration passes a mass limit and another exceeds it
- **THEN** both outcomes identify their configurations, project status reports findings and the selected body remains displayed

#### Scenario: An entry is missing after a rename
- **WHEN** a generated project names an entry that matches neither an evaluated part nor an assembly
- **THEN** emission and checking fail with the missing name before producing a document, findings or exports

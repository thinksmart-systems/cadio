## ADDED Requirements

### Requirement: Evaluate every configured product in generated checks

A generated project SHALL display the selected dimensions and report a named result for every configured variant under the project policy. A failing inactive row SHALL produce a findings exit code.

#### Scenario: Review a family from the workbench
- **WHEN** the selected configuration passes a mass limit and another exceeds it
- **THEN** both outcomes identify their configurations, project status reports findings and the selected body remains displayed

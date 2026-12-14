## ADDED Requirements

### Requirement: Three-way engineering merge candidates
The model SHALL reconcile independent edits by stable identity and name conflicts. The caller SHALL replay before writing.

#### Scenario: Independent assignments
- **WHEN** two branches change separate dimensions, retained formula inputs, identifiable arcs or drawing fields
- **THEN** both edits survive in either branch order, relative edits compose and omitted optional constraints persist

#### Scenario: Displaced assignments
- **WHEN** deletion, replacement, a constraint solve or a formula change would hide an edit, including an inactive override
- **THEN** refuse the candidate and name the affected feature, input, joint, operation, drawing field or sketch segment
- **AND** include implicit writes such as reset placement axes and default scales of restated sheets and views

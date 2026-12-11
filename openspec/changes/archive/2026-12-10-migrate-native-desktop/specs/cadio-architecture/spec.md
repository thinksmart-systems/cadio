## ADDED Requirements

### Requirement: Native presentation ownership

The cadio-app host SHALL own the window toolkit, GPU integration and installed application resources. Model, kernel, viewer, design, exchange and document session logic SHALL remain independent of native host types.

#### Scenario: A session runs without a window

- **WHEN** an agent opens a document or runs a plan headlessly
- **THEN** the existing program, registry and output contracts remain available without initializing a desktop runtime

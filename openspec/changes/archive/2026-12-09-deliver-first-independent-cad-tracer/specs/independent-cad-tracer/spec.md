# Independent CAD tracer

## Purpose

Establish one independent ISO 10303-21 (STEP) source-to-model-to-query-to-Viewer path with
self-authored fixtures, independent execution, and explicit capability boundaries.

## ADDED Requirements

### Requirement: Bounded published-standard scope

The tracer SHALL document its supported ISO 10303-21 (STEP) entity subset, provenance, units,
and expected closed-form outcomes before claiming support, and SHALL refuse unsupported entities
by name.

#### Scenario: Establish the tracer input contract

- **WHEN** a STEP subset is defined for the tracer
- **THEN** the supported entity list is documented in `docs/exchange/step-subset.md` and checked by `step_subset` tests
- **AND** every tracked fixture in `fixtures/exchange/` has recorded recorded provenance

### Requirement: STEP source produces a shared engineering model

Exchange SHALL read supported STEP inputs into the shared Engineering Model, preserving precise
geometry, oriented topology, units, and entity identity. Unsupported or malformed entities SHALL
return an explicit refusal rather than being silently skipped.

#### Scenario: Read a supported STEP fixture

- **WHEN** Exchange reads a supported STEP fixture
- **THEN** the resulting model validates through `cadio_kernel::validate`
- **AND** its exact geometry and topology are inspectable through the public model interface

#### Scenario: Reject invalid or unsupported source

- **WHEN** an input is malformed or contains an unsupported entity type
- **THEN** the reader returns a named error rather than fabricating geometry

### Requirement: Query and display share model authority

Kernel SHALL execute exact engineering queries against the same precise model that supplies
derived Viewer geometry.

#### Scenario: Inspect one selected entity

- **WHEN** a supported entity is queried and displayed
- **THEN** exact mass properties match closed-form geometry within stated tolerance
- **AND** the rendered entity and query share the same model identity

### Requirement: Real Viewer acceptance

The tracer SHALL render the model through a real Viewer host and demonstrate expected geometry,
camera navigation, entity picking, and inspection.

#### Scenario: Open and interact with the tracer

- **WHEN** a supported STEP fixture is opened in the desktop shell
- **THEN** expected faces render under the viewport camera
- **AND** picking resolves to the shared engineering entity identity

### Requirement: Independent offline execution

Cadio execution SHALL require zero external CAD runtimes or network services.

#### Scenario: Execute independently without external CAD runtimes

- **WHEN** the regression fixtures run in the offline Cadio workspace
- **THEN** Exchange, Kernel, and Viewer checks pass with zero external CAD dependencies

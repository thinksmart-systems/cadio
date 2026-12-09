# Design

## Context

See `proposal.md` for motivation. `docs/architecture.md` fixes dependency direction across
`cadio-model`, `cadio-kernel`, `cadio-exchange`, and `cadio-viewer`; `docs/provenance.md` governs
independent authorship and open-source dependency admission.

This change crosses all three pillars and the shared model, so a design is required.

## Goals / Non-Goals

**Goals:** Exercise the agreed ownership seams through one independent ISO 10303-21 (STEP) read
path and a frozen self-authored regression fixture set. Add only the public model types,
algorithms, display preparation, and host composition those tests actually need.

**Non-Goals:** Build a generic plugin framework, mirror any external CAD kernel's library layout,
implement every format/modeling operator, publish packages, or claim unexecuted platforms.

## Decisions

### Choose the subset and self-authored fixtures before the reader

A published interchange standard is implemented directly from its specification
(`docs/adr/0033-a-published-format-is-read-without-permission.md`). The first milestone is
therefore a written entity subset (`docs/exchange/step-subset.md`) — the geometry, topology, and
product structure this tracer reads, and what it refuses by name outside them — paired with
self-authored fixtures in `fixtures/exchange/` with recorded provenance.

### Evolve the four crates through public-interface TDD

Introduce shared typed geometric definitions, topology, units, identity, and coverage in
`cadio-model` when a real test first needs them. Keep evaluation, construction, and validation
in Kernel. Exchange decodes source entities and uses Kernel rather than embedding a second
evaluator. Viewer never imports Exchange.

### Use one model for queries and rendering

Retain precise geometry and derived display data as separately identified representations. Derive
display meshes from the precise model and preserve entity correspondence through picking.

### Independent execution and analytic verification

Store self-authored test inputs and closed-form expected results under `fixtures/` with recorded
provenance. Cadio executes with zero external CAD runtimes or network dependencies. Platform
claims start with the platforms actually executed.

## Risks / Trade-offs

- **Scope discipline** -> Keep unsupported STEP entities explicitly refused by name rather than
  silently skipped.
- **Mesh/model drift** -> Verify mass properties on exact B-Rep geometry and check tessellation
  agreement within chord error.

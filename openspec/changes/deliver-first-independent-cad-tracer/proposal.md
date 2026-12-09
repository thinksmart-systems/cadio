# Proposal

## Why

Cadio's initialized workspace establishes crate ownership seams (`cadio-model`, `cadio-kernel`,
`cadio-exchange`, `cadio-viewer`). One end-to-end tracer reading a published CAD exchange format
into the shared Engineering Model, evaluating an engineering query, and rendering/picking in the
Viewer proves those seams before expanding format coverage and modeling operators.

## What Changes

- Define a bounded ISO 10303-21 (STEP) entity subset in `docs/exchange/step-subset.md`, paired
  with self-authored regression fixtures under `fixtures/exchange/`.
- Implement an independent Rust Exchange reader into the shared Engineering Model, retaining
  precise geometry/topology and reporting explicit unsupported/partial outcomes outside the subset.
- Prove exact engineering queries (`mass`, `validate`) and real Viewer rendering, picking,
  navigation, and inspection against that same model.
- Execute the entire path independently of external CAD runtimes and qualify each claimed
  execution platform with real execution evidence.

This is the first narrow tracer, not complete CAD parity. Broad format coverage, full modeling,
healing, drawing generation, and multi-platform qualification follow in subsequent roadmap waves.

## Capabilities

### New Capabilities

- `independent-cad-tracer`: independent reading of a published ISO 10303-21 (STEP) subset through
  the shared model/query/Viewer seams, verified against self-authored regression fixtures and
  negative controls.

### Modified Capabilities

None. `cadio-architecture` continues to own crate dependency direction, and `docs/provenance.md`
continues to govern independent authorship and fixture provenance (`docs/adr/0033`).

## Impact

Implementation spans `cadio-model`, `cadio-kernel`, `cadio-exchange`, and `cadio-viewer`, adding
only the public types, tests, and host wiring required by the tracer.

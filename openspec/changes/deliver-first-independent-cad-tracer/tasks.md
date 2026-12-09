# Tasks

## What this change starts from

STEP (ISO 10303-21) is a published open standard (`docs/adr/0033-a-published-format-is-read-without-permission.md`).
This tracer starts from a documented entity subset and self-authored regression fixtures:

- **the subset**: which product-structure and geometry entities are read, documented in `docs/exchange/step-subset.md`;
- **the fixtures**: self-authored files in `fixtures/exchange/`, with provenance recorded in `fixtures/exchange/README.md`;
- **the standard**: verified against closed-form geometry, topological invariants, and explicit refusals outside the subset.

## 1. Choose the subset and fixtures

- [x] 1.1 Write down the supported STEP entity subset (`docs/exchange/step-subset.md`) and author independent fixtures in `fixtures/exchange/` with provenance in `fixtures/exchange/README.md`, verified by `crates/cadio-exchange/tests/step_subset.rs`.
- [x] 1.2 State the semantics the subset must carry (geometry, topology, units, identity, product structure), engineering queries (`mass`, `validate`), and numerical tolerance policies.

## 2. Exchange, Model, and Kernel tracer

- [x] 2.1 Write public Exchange tests reading `fixtures/exchange/` into the shared Engineering Model, plus malformed and unsupported entity controls.
- [x] 2.2 Add the minimal shared model types and STEP decoding needed by that seam, preserving units, identities, and explicit refusals without any external CAD runtime.
- [x] 2.3 Implement precise geometry, oriented topology, and Kernel validation through the same seam.
- [x] 2.4 Verify exact Kernel mass queries against closed-form values without substituting mesh approximations as exact CAD results.

## 3. Viewer tracer

- [x] 3.1 Derive display meshes from the precise model with engineering entity correspondence and bounded chord error.
- [x] 3.2 Compose the desktop/test host outside the core dependency graph with zero Viewer-to-Exchange dependency.
- [x] 3.3 Verify rendered geometry, camera navigation, entity picking, and inspection against the shared model.

## 4. Independence and qualification

- [x] 4.1 Execute the full path offline with self-authored fixtures and zero external CAD runtimes.
- [x] 4.2 Run workspace Cargo checks, strict OpenSpec validation (`just spec-check`), and provenance/naming checks (`just naming`).

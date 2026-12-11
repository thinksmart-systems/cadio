## ADDED Requirements

### Requirement: Full-operator `BRepScope` coverage and undo/redo/async-rebuild fidelity

`Session` SHALL record `BRepScope` topology transitions across all modeling operators (`shell`,
`cut`, `boolean`/`combine`, `draft`, `direct`, `heal`, `mirror`, `partition`, and `blend`), enforce
strict `EntityCategory` (`Face`, `Edge`, `Vertex`) matching during lineage and signature fallback,
and preserve `BRepScope` state identically across `Session::undo`, `Session::redo`, and
`EvaluatedDocument` async rebuilds.

#### Scenario: Preserve `BRepScope` lineage and rebinds across undo, redo, and async rebuild

- **WHEN** a modeling session executes topology-mutating operators, performs `undo` and `redo`, or
  applies an `EvaluatedDocument` from `rebuild::replay_document_cancellable`
- **THEN** `Session::brep_scope()` reflects the exact pre-undo/post-redo lineage, prior-scope
  signatures, and `RebindRecord` audit entries with zero cross-category (`Face` vs `Edge`) fallback

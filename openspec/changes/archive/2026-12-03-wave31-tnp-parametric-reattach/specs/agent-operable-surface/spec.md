## ADDED Requirements

### Requirement: Additive `rebinds` audit output in `observe.brep_scope`

The host SHALL extend `observe.brep_scope` additively with `rebinds` (`RebindRecord` entries:
`consumer_feature`, `target_feature`, `origin_id`, `resolved_ids`, `method`, `category`) backed by
`Session`'s persistent `BRepScope`, preserving all existing `features` and `resolution` fields and
read-only guarantees.

#### Scenario: Observe typed lineage and additive rebind records across edits and rebuilds

- **WHEN** a modeling session applies topology-mutating operators (`shell`, `cut`, `boolean`/`combine`,
  `draft`, `direct`, `heal`, `mirror`, `partition`, or `blend`), edits parameters via `doc.set_params`,
  and an agent calls `observe.brep_scope` with `{}` or `{ "feature": id, "entity_id": origin_id }`
- **THEN** `observe.brep_scope` answers deterministic `features` summaries, additive `rebinds`, and
  typed entity resolution (`lineage`, `signature_fallback`, `direct_identity`, or `unresolved`)
  without changing session revision or undo depth

### Requirement: Parametric re-attachment across `doc.set_params` and refusal on unresolved IDs

Downstream feature selectors (`edge_ids`, `face_ids`, and single-entity selectors) SHALL re-attach
prior entity references deterministically across `doc.set_params` and `program::replay` using typed
`EntityCategory` resolution, while refusing (`CommandError::Refused`) any unknown or explicitly
deleted entity identifier that resolves to `unresolved`.

#### Scenario: Re-attach downstream blend after parametric upstream resize and refuse bogus IDs

- **WHEN** an agent modifies an upstream feature parameter via `doc.set_params` causing fresh entity
  IDs during `program::replay`, or invokes a modeling operator with an unknown/deleted ID such as `999999`
- **THEN** valid downstream references re-attach onto matching-category live entities and record
  `RebindRecord` entries, whereas unknown or explicitly deleted unseeded IDs resolve to `unresolved`
  and fail with `CommandError::Refused`

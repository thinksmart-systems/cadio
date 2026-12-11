# Wave 31 Design: Full-Operator TNP, Typed Re-Attachment, and Rebuild Fidelity

## Context

`BRepScope` (`crates/cadio-app/src/session/brep_scope.rs`) wraps `cadio_kernel::CellTracker` to maintain per-feature topological lineage and geometric `CellSignature` maps. Wave 31 extends this foundation across all topology-mutating operators, undo/redo/async rebuild boundaries, and parametric re-execution (`doc.set_params` / `program::replay`).

## Architecture

1. **Typed Resolution & Unresolved Invariant in `BRepScope`**:
   - `EntityCategory` (`Face`, `Edge`, `Vertex`) partitions live body cells and signature candidates by topological dimension before calling `CellTracker::disambiguate_cell`.
   - `resolve_typed_entity` evaluates `lineage` -> `signature_fallback` -> `direct_identity` -> `unresolved`.
   - Unknown IDs absent from both `signatures`/`prior_signatures` and `current_body` always resolve to `unresolved`.
   - Cells explicitly marked `TopologyChange::Deleted` in the latest journalled transition without replacement remain `unresolved` (never silently rebound) unless a prior-scope/rebuild seed applies.

2. **Parametric Rebuild & Derived Feature Linking**:
   - `seed_prior_scope(&prior)` copies non-deleted pre-edit cell signatures into `prior_signatures` without overwriting newly replayed `signatures` or `tracker` steps.
   - `record_rebuild_transition(feature_id, before, after)` captures pre-rebuild signatures into `prior_signatures` when a feature is rebuilt from updated parameters without a direct `TopologyJournal`.
   - `link_derived_feature(parent, child, parent_body, child_body, journal)` seeds parent signatures onto derived child features (`mirror`, `cut`, `boolean`, `partition`) and records the derivation transition.
   - `RebindRecord` entries (`consumer_feature`, `target_feature`, `origin_id`, `resolved_ids`, `method`, `category`) are recorded in `BRepScope::rebinds` and surfaced additively in `observe.brep_scope`.

3. **Full-Operator & Snapshot Wiring**:
   - `shell`, `cut`, `boolean`/`combine`, `draft`, `direct` (`offset_faces`, `move_faces`, `replace_face`, `delete_faces`, `defeature`), `heal`, `mirror`, `partition`, and `blend` all record `BRepScope` transitions.
   - Downstream selectors (`resolve_edge_list`, `resolve_single_edge`, `resolve_face_list`, `resolve_face_selector`, `resolve_face_selectors`) fall back through `resolve_typed_entity` when direct IDs are missing and return `CommandError::Refused` on `unresolved`.
   - Undo/redo snapshots and `EvaluatedDocument` carry `BRepScope` so state restoration preserves lineage and rebind records identically.

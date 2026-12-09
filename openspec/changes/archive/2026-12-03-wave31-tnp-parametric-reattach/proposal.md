# Change: Wave 31 Full-Operator TNP Coverage, Typed Re-Attachment, and Parametric Rebuild Fidelity

## Why

Wave 29 introduced `CellTracker` and `BRepScope`, but persistent topological naming remained partial:

1. **Operator journal coverage was incomplete.** Only `blend` (`chamfer`, `fillet`, `fillet_tritangent`, `fillet_variable`) and `partition` recorded `BRepScope` transitions, while `shell`, `cut`, `boolean`/`combine`, `draft`, `direct` (`offset_faces`, `move_faces`, `replace_face`, `delete_faces`, `defeature`), `heal`, and `mirror` discarded or lacked `TopologyJournal` wiring.
2. **Untyped fallback risked cross-dimension mismatches.** `CellTracker::disambiguate_cell` and `BRepScope::resolve_entity` compared mixed cell candidates without strict `EntityCategory` (`Face`, `Edge`, `Vertex`) filtering, allowing a missing face to fall back onto an edge or vertex.
3. **Undo/redo, async rebuild, and parametric replay dropped `BRepScope`.** `Session::undo`/`redo` and `EvaluatedDocument` omitted `brep_scope`, `apply_document_state` cleared it, and `doc.set_params` / `program::replay` started with an empty scope instead of seeding prior signatures for deterministic parametric re-attachment.

## What Changes

- **Kernel journal & typed disambiguation (`cadio-kernel`)**:
  - Expose journal-returning entrypoints (`shell_journalled`, `cut_journalled`, `combine_bodies_journalled`, direct-edit `*_journalled`) alongside existing `Body`-returning APIs.
  - Enforce strict cell-dimension matching (`Face`, `Edge`, `Vertex`) in `CellTracker::disambiguate_cell` and add `PartialEq`/`Eq` where needed.
- **Typed `BRepScope` & parametric re-attach (`cadio-app`)**:
  - Add `EntityCategory`, `RebindMethod`, `RebindRecord`, `resolve_typed_entity`, `seed_prior_scope`, `record_rebuild_transition`, `link_derived_feature`, and `record_rebind`/`rebinds`/`clear_rebinds` to `BRepScope`.
  - Enforce the unresolved invariant: unknown IDs (e.g., `999999`) and explicitly deleted cells without replacement remain `unresolved` (refused by downstream selectors) unless a prior-scope/rebuild seed applies.
  - Wire full-operator `BRepScope` recording across `shell`, `cut`, `boolean`/`combine`, `draft`, `direct`, `heal`, `mirror`, `partition`, and `blend`.
  - Snapshot `brep_scope` in undo/redo history and `EvaluatedDocument`, and preserve prior signatures across `doc.set_params` and `program::replay`.
- **Additive `observe.brep_scope` diagnostics (`cadio-app`)**:
  - Extend `BrepScopeInfo` additively with `rebinds` (`RebindRecord` entries) while preserving all existing fields and read-only guarantees.

## Impact

- Affected specs: `cadio-architecture`, `agent-operable-surface`.
- Affected crates: `cadio-kernel`, `cadio-app`.
- Preserves dependency direction (`docs/architecture.md`), `BTreeMap`/`BTreeSet` determinism, zero `unsafe`/`#[ignore]`, domain-native naming, and the 6-suite `cadio-app/tests/` layout.

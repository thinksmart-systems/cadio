## 1. Kernel Journals & Typed Disambiguation (`cadio-kernel`)
- [x] 1.1 Enforce strict `CellKind` dimension matching in `CellTracker::disambiguate_cell` (`Face` / `Edge` / `Vertex`).
- [x] 1.2 Expose `*_journalled` entrypoints for `shell`, `cut`, `solid_boolean::merge_faces`, and `direct` (`offset_faces`, `move_faces`, `replace_face`, `delete_faces`; `combine_bodies` and `defeature` holes/chamfers/pockets track transitions via `BRepScope` signature diffing in `session/{mod.rs, m5.rs}`).

## 2. Typed `BRepScope` & Parametric Re-Attachment (`cadio-app`)
- [x] 2.1 Add `EntityCategory`, `RebindMethod`, `RebindRecord`, manual `PartialEq`, `resolve_typed_entity`, `seed_prior_scope`, `record_rebuild_transition`, `link_derived_feature`, and rebind audit helpers in `crates/cadio-app/src/session/brep_scope.rs`.
- [x] 2.2 Wire `BRepScope` transitions across `shell`, `cut`, `boolean`/`combine`, `draft`, `direct`, `heal`, `mirror`, `partition`, and `blend`.
- [x] 2.3 Snapshot `brep_scope` across `Session::undo`/`redo` and `EvaluatedDocument` async rebuild, and seed prior scope across `doc.set_params` and `program::replay`.
- [x] 2.4 Wire typed `BRepScope` fallback into downstream edge/face selectors with `CommandError::Refused` on `unresolved`, and surface additive `rebinds` in `observe.brep_scope`.

## 3. Verification
- [x] 3.1 Verify `cadio-app` unit tests (`session::brep_scope`), `command_contract_matrix` (`999999` refusal), and wave31 parametric re-attach integration tests (`tests/modeling/wave31_tnp_reattach.rs`).
- [x] 3.2 Run `openspec validate --all --strict --no-interactive`, `just naming`, `cargo fmt --all -- --check`, and `cargo clippy`.

# Tasks

## 1. cadio-model

- [x] 1.1 Define `OFFSET_FACES`, `MOVE_FACES`, `REPLACE_FACE`, `DELETE_FACES`, `DEFEATURE`, and `HEAL` command constants and `#[serde(deny_unknown_fields)]` parameter structs (`OffsetFacesParams`, `MoveFacesParams`, `ReplaceFaceParams`, `DeleteFacesParams`, `DefeatureParams`, `HealParams`) in `crates/cadio-model/src/commands.rs`.
- [x] 1.2 Extend `cadio_model::commands::validate_record` to enforce non-empty targets, non-empty face selections where required, finite numeric scalars, valid `DefeatureParams` modes (`holes`, `chamfers`, `pockets`, `faces`), valid analytic `ReplaceFaceParams` surfaces/senses, and non-negative `HealParams` tolerances.
- [x] 1.3 Wire canonical `.cadio` serialization, parsing, and deterministic replay for all six commands in `crates/cadio-model/src/document.rs`, and add unit/integration tests covering validation, refusals, and `.cadio` round-trip persistence.

## 2. cadio-design

- [x] 2.1 Add `Part::{offset_faces, move_faces, delete_faces, defeature, heal}` fluent builder methods in `crates/cadio-design/src/part.rs` lowering to `doc.offset_faces`, `doc.move_faces`, `doc.delete_faces`, `doc.defeature`, and `doc.heal`.
- [x] 2.2 Extend `eval_rust_dsl` and `eval_rust_dsl_with_overrides` in `crates/cadio-design/src/eval.rs` to evaluate `.offset_faces(...)`, `.move_faces(...)`, `.delete_faces(...)`, `.defeature(...)`, and `.heal(...)` chains with `AstBindingMap` ownership classification (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`).
- [x] 2.3 Extend `lift_document` in `crates/cadio-design/src/lift.rs` to lift `doc.offset_faces`, `doc.move_faces`, `doc.delete_faces`, `doc.defeature`, and `doc.heal` records cleanly with zero `UnliftedRecord`s, and verify `tokenize_rust_dsl` (`crates/cadio-design/src/dsl_tokens.rs`) emits contiguous ordered highlight spans.
- [x] 2.4 Add public-interface tests in `crates/cadio-design/tests/` verifying `Part` builders, `eval_rust_dsl` -> `lift_document` round-trips, `AstBindingMap` literal rewriting, `dsl_tokens` contiguous spans, and structured refusals.

## 3. cadio-app session/commands

- [x] 3.1 Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` commands `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, and `doc.delete_faces` in `crates/cadio-app/src/session/builtin.rs` wired to `cadio_kernel::direct::{offset_faces, move_faces, replace_face, delete_faces}`, supporting parametric history replay, 1-step atomic `doc.undo`/`doc.redo`, and structured closure refusals.
- [x] 3.2 Register read-only `observe.recognize_features` (wired to `cadio_kernel::recognition::recognize_features` with zero session mutation) and path-free `.off_tile()` `doc.defeature` (wired to `cadio_kernel::recognition::{defeature_holes, defeature_chamfers, defeature_pockets, defeature_faces}`) with 1-step atomic undo/redo and unhealable-boundary refusals.
- [x] 3.3 Register path-free `.off_tile()` `doc.heal` (wired to `cadio_kernel::heal::heal_body`) returning full `HealReport` counts (`sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`) and `closed_after`, while keeping `doc.import_step` strictly diagnostic with zero silent tolerance inflation and preserving `the_scoped_commands_are_the_reviewed_ones`.
- [x] 3.4 Add public-interface session/command tests in `crates/cadio-app/tests/` (and `session/command/tests.rs`) covering direct push-pull edits, closure refusals, `observe.recognize_features`, `doc.defeature`, `doc.heal` on imperfect STEP/B-Rep bodies, `.cadio` save/load replay, and 1-step atomic undo/redo.

## 4. cadio-app UI/tests

- [x] 4.1 Register path-free `.off_tile()` `ui.begin_push_pull` (`#[serde(deny_unknown_fields)]`) and mount the Ribbon `Direct` tile (`toolbar:ui.begin_push_pull`) in `crates/cadio-app/src/shell/ribbon.rs` using a curated inline SVG `CadioIcon` (`crates/cadio-app/src/shell/icons.rs`, zero `IconName`) fitting within `1280×720`–`3840×2160` (`112 px` / `66 px` chrome, zero horizontal overflow).
- [x] 4.2 Implement the interactive `task:push_pull` card in `crates/cadio-app/src/shell/properties.rs` (`Offset`/`Move`/`Delete` modes, viewport face selection binding, numeric inputs, live non-mutating preview and refusal banner, confirm in 1 undo step, `Escape` cancel).
- [x] 4.3 Add the Inspector `RECOGNIZED FEATURES` section (`inspector:recognized_features`, `Detect` -> `observe.recognize_features`, per-feature `Remove` -> `doc.defeature`) and conditional `Heal` button (`inspector:heal` -> `doc.heal`) when the active body has open edges, surfacing `HealReport` metrics (`inspector:heal:report`) and `closed_after`.
- [x] 4.4 Add GPUI shell tests in `crates/cadio-app/tests/` verifying Ribbon `Direct` tile layout across `1280×720`, `1440×900`, and `3840×2160` (`112 px` / `66 px` chrome), `task:push_pull` live preview/commit/cancel, `RECOGNIZED FEATURES` detect/remove workflow, and conditional `Heal` on open imported bodies.

## 5. Verification

- [x] 5.1 Run `just naming`, `just fmt-check`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `just doc-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and workspace tests (`just test`, including `the_scoped_commands_are_the_reviewed_ones`) and confirm zero errors or skipped assertions.

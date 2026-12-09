# Tasks

## 1. cadio-model

- [x] 1.1 Add command constants (`DATUM_PLANE`, `DATUM_AXIS`, `CHAMFER`, `FILLET_VARIABLE`, `DRAFT`, `SWEEP`, `LOFT`) and `#[serde(deny_unknown_fields)]` parameter structs (`DatumPlaneParams`, `DatumAxisParams`, `ChamferParams`, `FilletVariableParams`, `DraftParams`, `SweepParams`, `LoftParams`, plus optional `seed_edge` / `tangent_chain` / `angle_tolerance` fields on `FilletParams`) in `crates/cadio-model/src/commands.rs`.
- [x] 1.2 Wire deterministic range/geometry/identifier validation for all new M4 command records into `cadio_model::commands::validate_record` while preserving backward-compatible validation and byte-identical Schema 2 `.cadio` serialization for documents without M4 records.
- [x] 1.3 Add unit tests in `crates/cadio-model/tests/` verifying closed-schema deserialization (`deny_unknown_fields`), validation refusals, and canonical `.cadio` text round-trip determinism for M4 records.

## 2. cadio-design

- [x] 2.1 Add `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}` builder methods and evaluation support (including named datum resolution and `cadio_kernel::fuse::general_fuse` fallback on `KernelError::Unsupported` in `Part::{union, subtract, intersect}`) in `crates/cadio-design/src/part.rs`.
- [x] 2.2 Extend `eval_rust_dsl` in `crates/cadio-design/src/eval.rs` to evaluate all 7 new `Part` M4 methods with `AstBindingMap` ownership classification (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`) and Strict AST Ownership `rewrite_ast_binding`.
- [x] 2.3 Extend `lift_document` in `crates/cadio-design/src/lift.rs` to lift M4 records cleanly with `LiftedLineLink` / `LiftedLiteralLink` provenance, and extend `dsl_tokens` (`crates/cadio-design/src/dsl_tokens.rs`) so M4 types and builders highlight contiguously under `DslTokenKind::TypeOrBuilder`.
- [x] 2.4 Add public-interface tests in `crates/cadio-design/tests/` covering `Part` M4 builders, `general_fuse` fallback, `eval_rust_dsl` + `rewrite_ast_binding`, `lift_document` round-trips, and `dsl_tokens` contiguous span coverage.

## 3. cadio-app session/commands

- [x] 3.1 Implement construction datum state and resolution in `crates/cadio-app/src/session/` (`doc.create_datum_plane`, `doc.create_datum_axis`, `.cadio` persistence/replay, non-solid datum handling, and datum lookup in `doc.loft`, `doc.draft`, `doc.mirror`, `doc.create_profile`).
- [x] 3.2 Implement `doc.chamfer` (`chamfer_edges`), upgraded `doc.fillet` (`fillet_edges` with arbitrary `edges`/`seed_edge`/`tangent_chain` + legacy vertical fallback), `doc.fillet_variable` (`fillet_edge_variable`), and read-only `observe.tangent_chain` (`propagate_tangent_chain`) in `crates/cadio-app/src/session/`.
- [x] 3.3 Implement `doc.draft` (`draft_faces`), upgraded `doc.sweep` (`sweep_along_curve` with legacy `{ on, path }` polyline compatibility), `doc.loft` (`loft_sections`), and `general_fuse` fallback in `doc.boolean` (`combine_bodies` / `Session::build`) when the specialized analytic path returns `KernelError::Unsupported`, with `.cadio` persistence and 1-step atomic undo/redo.
- [x] 3.4 Register all new M4 commands and `ui.begin_chamfer`, `ui.begin_draft`, `ui.begin_loft` as path-free `.off_tile()` `#[serde(deny_unknown_fields)]` entries in `crates/cadio-app/src/session/builtin.rs` without altering `the_scoped_commands_are_the_reviewed_ones`.

## 4. cadio-app UI/tests

- [x] 4.1 Add curated 16×16 `currentColor` inline SVG `CadioIcon` variants for `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` in `crates/cadio-app/src/shell/icons.rs` (zero `IconName`).
- [x] 4.2 Pack `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` cleanly into 2-row `stack` slots in `crates/cadio-app/src/shell/ribbon.rs` fitting `1280×720`, `1440×900`, and `3840×2160` in dark and light themes with fixed `112 px` / `66 px` chrome and zero clipping or overlap.
- [x] 4.3 Implement interactive `task:chamfer`, `task:draft`, and `task:loft` cards in `crates/cadio-app/src/shell/` (`properties.rs` / `mod.rs`) with selection/datum/numeric controls, refusal retention, `Escape` cancellation, and 1-step atomic `doc.undo`/`doc.redo`.
- [x] 4.4 Add integration tests in `crates/cadio-app/tests/` covering M4 command schemas, `the_scoped_commands_are_the_reviewed_ones`, datum persistence and referencing, edge-chain fillet/chamfer/variable fillet, draft/sweep/loft + `general_fuse` fallback, 1-step undo/redo, Ribbon multi-resolution layout (`1280×720`, `1440×900`, `3840×2160`), and `task:chamfer` / `task:draft` / `task:loft` workflows.

## 5. Verification

- [x] 5.1 Run `openspec validate wave23-m4-modeling-wiring --strict --no-interactive`, `just spec-check`, `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just clippy`, and `just test` (plus targeted live smoke check when desktop display is available).

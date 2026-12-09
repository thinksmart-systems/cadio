# Change: Wave 24 M5 Direct Modeling, Feature Recognition/Defeaturing, and Explicit B-Rep Healing

## Why

The M5 geometric operators in `cadio-kernel` (`direct`, `recognition`, `heal`) have already landed on `main`, giving Cadio pure-Rust B-Rep push-pull editing, boundary-based manufacturing feature recognition and defeaturing, and tolerance-bounded topology repair. However, per [docs/product/roadmap.md](../../../../docs/product/roadmap.md), these M5 capabilities remain kernel-only until wired into `cadio-model`, `cadio-design`, and `cadio-app`:

1. **No Document Program, Rust DSL, or interactive Push-Pull direct modeling**: Engineers and agents cannot invoke `cadio_kernel::direct::{offset_faces, move_faces, replace_face, delete_faces}` through `.cadio` Document Programs, `cadio-design` `Part` chains, or a Ribbon-driven `task:push_pull` card alongside parametric history and 1-step atomic undo/redo.
2. **No feature recognition or defeaturing commands or Inspector controls**: Imported STEP bodies and modeled solids cannot be inspected via a read-only `observe.recognize_features` query or cleaned up directly via `doc.defeature` (`defeature_holes`, `defeature_chamfers`, `defeature_pockets`, `defeature_faces`) from the command surface, Rust DSL, or Inspector `RECOGNIZED FEATURES` section.
3. **No explicit user/agent B-Rep healing workflow preserving non-mutating diagnostic boundaries**: `doc.import_step` reports post-import `open_edges` and `warnings` without mutating geometry (`docs/provenance.md`), but users and agents have no explicit `doc.heal` command, `Part::heal` DSL builder, or conditional Inspector `Heal` button to repair open shells via `cadio_kernel::heal::heal_body` and inspect `HealReport` counts (`sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`) and `closed_after`.

## What Changes

- **Direct B-Rep Push-Pull Modeling (`cadio-model`, `cadio-design`, `cadio-app`)**:
  - Add `cadio_model::commands::{OFFSET_FACES, MOVE_FACES, REPLACE_FACE, DELETE_FACES}` with typed, `#[serde(deny_unknown_fields)]` parameter structs, `validate_record` rules, and canonical `.cadio` persistence.
  - Register path-free `.off_tile()` commands `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, and `doc.delete_faces` in `cadio-app` wired to `cadio_kernel::direct::*`, supporting parametric history replay, 1-step atomic `doc.undo`/`doc.redo`, and structured refusals outside the analytic direct-modeling closure.
- **Feature Recognition & Defeaturing (`cadio-model`, `cadio-design`, `cadio-app`)**:
  - Register read-only `observe.recognize_features` wired to `cadio_kernel::recognition::recognize_features`, returning deterministic `FeatureReport` inventory (`holes`, `circular_bosses`, `fillets`, `chamfers`, `pockets`, `bosses`, and unified `features` list) without mutating `Session`.
  - Add `cadio_model::commands::DEFEATURE` and path-free `.off_tile()` `doc.defeature` wired to `cadio_kernel::recognition::{defeature_holes, defeature_chamfers, defeature_pockets, defeature_faces}` for direct cleanup of STEP imports and modeled bodies in 1 undoable step.
- **Explicit B-Rep Healing (`cadio-model`, `cadio-design`, `cadio-app`)**:
  - Add `cadio_model::commands::HEAL` and path-free `.off_tile()` `doc.heal` wired to `cadio_kernel::heal::heal_body`, returning full `HealReport` counts (`sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`) plus `closed_after`.
  - Preserve the independent guardrail: STEP import (`cadio-exchange::step`, `doc.import_step`) remains strictly diagnostic with zero silent tolerance inflation; healing is always explicit, deterministic, and inspectable.
- **`cadio-design` Rust DSL (`cadio-design`)**:
  - Add `Part::{offset_faces, move_faces, delete_faces, defeature, heal}` lowering to the new `cadio_model::commands::*` records.
  - Extend `eval_rust_dsl` / `eval_rust_dsl_with_overrides` (with `AstBindingMap` ownership classification), `lift_document` (zero `UnliftedRecord`s for the new commands), and `dsl_tokens::tokenize_rust_dsl` highlighting.
- **Desktop Shell UI (`cadio-app`)**:
  - Add path-free `.off_tile()` `ui.begin_push_pull` and Ribbon `Direct` (`toolbar:ui.begin_push_pull`) tile using curated inline SVG `CadioIcon` (zero `IconName`), fitting cleanly across `1280×720`–`3840×2160` with `112 px` top and `66 px` bottom chrome.
  - Mount the interactive `task:push_pull` card (`Offset`, `Move`, `Delete` modes, face selection, numeric controls, live non-mutating preview/refusal feedback, 1-step confirm, `Escape` cancel).
  - Add Inspector `RECOGNIZED FEATURES` section (`Detect` -> `observe.recognize_features`, per-feature `Remove` -> `doc.defeature`) and conditional `Heal` button (`doc.heal`) when the active body has open edges, displaying `HealReport` metrics and `closed_after`.

## Impact

- Affected specs: `cadio-architecture`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app` (consuming existing `cadio-kernel::{direct, recognition, heal}` without modifying kernel algorithms or `cadio-exchange` non-healing STEP import).
- Preserves `docs/architecture.md` dependency direction, zero new external crates (`--offline --locked`), independent non-silent-healing boundary, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `the_scoped_commands_are_the_reviewed_ones` (zero new path-taking commands), and fixed shell chrome (`112 px` / `66 px`).

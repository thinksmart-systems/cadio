# Design: Wave 24 M5 Direct Modeling, Feature Recognition/Defeaturing, and Explicit B-Rep Healing

## 1. Shared Command Vocabulary & Persistence (`crates/cadio-model`)

1. **Direct, Defeature, and Heal Constants & Schemas (`crates/cadio-model/src/commands.rs`)**:
   - Define public command constants:
     - `OFFSET_FACES: &str = "doc.offset_faces"`
     - `MOVE_FACES: &str = "doc.move_faces"`
     - `REPLACE_FACE: &str = "doc.replace_face"`
     - `DELETE_FACES: &str = "doc.delete_faces"`
     - `DEFEATURE: &str = "doc.defeature"`
     - `HEAL: &str = "doc.heal"`
   - Define `#[serde(deny_unknown_fields)]` parameter structs (`OffsetFacesParams`, `MoveFacesParams`, `ReplaceFaceParams`, `DeleteFacesParams`, `DefeatureParams`, `HealParams`):
     - `OffsetFacesParams`: `id: String` (target body/feature), `faces: Vec<u64>` (selected face identities/indices resolved deterministically on the target body), `distance: f64`, optional `name: Option<String>`.
     - `MoveFacesParams`: `id: String`, `faces: Vec<u64>`, `translation: [f64; 3]`, optional `name: Option<String>`.
     - `ReplaceFaceParams`: `id: String`, `face: u64`, replacement analytic `surface` descriptor (`SurfaceDef` or structured analytic surface parameters for `Plane`/`Cylinder`/`Cone`/`Sphere`) and `sense` (`forward`/`reversed`), optional `name: Option<String>`.
     - `DeleteFacesParams`: `id: String`, `faces: Vec<u64>`, optional `name: Option<String>`.
     - `DefeatureParams`: `id: String`, `mode` (`holes` | `chamfers` | `pockets` | `faces`), optional `faces: Vec<u64>` (required when `mode == "faces"`), optional linear/angular `tolerance` overrides (defaulting to body tolerance), optional `name: Option<String>`.
     - `HealParams`: `id: String`, `sew_tolerance: f64` (default `1e-3`), `min_edge_length: f64` (default `1e-6`), `resync_pcurves: bool` (default `true`), `fix_orientation: bool` (default `true`), optional `name: Option<String>`.
   - Extend `validate_record` in `cadio-model/src/commands.rs` to validate target non-emptiness, non-empty face lists where required, finite numeric scalars, non-negative healing tolerances (`sew_tolerance >= 0.0`, `min_edge_length >= 0.0`), valid `DefeatureParams` modes (`holes`, `chamfers`, `pockets`, `faces`), and valid `ReplaceFaceParams` surface/sense values before kernel execution.
2. **Deterministic `.cadio` Persistence & Replay (`crates/cadio-model/src/document.rs`)**:
   - Record `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `doc.defeature`, and `doc.heal` as canonical `Document` command records alongside parametric records (`doc.create_body`, `doc.create_profile`, `doc.boolean`, `doc.fillet`, `doc.shell`, `doc.mirror`, `doc.import_step`).
   - Saving and reloading a `.cadio` file replays these records deterministically in program order to reconstruct identical B-Rep topology and mass properties.

## 2. Kernel Wiring & Independent Boundaries (`crates/cadio-app/src/session`)

1. **Direct B-Rep Push-Pull Modeling (`cadio_kernel::direct`)**:
   - Wire `doc.offset_faces` -> `cadio_kernel::direct::offset_faces(&body, &face_ids, distance)`.
   - Wire `doc.move_faces` -> `cadio_kernel::direct::move_faces(&body, &face_ids, Vector3::new(dx, dy, dz))`.
   - Wire `doc.replace_face` -> `cadio_kernel::direct::replace_face(&body, face_id, surface_def, sense)`.
   - Wire `doc.delete_faces` -> `cadio_kernel::direct::delete_faces(&body, &face_ids)`.
   - Preserve explicit structured refusals outside the kernel's closure without falling back to meshes or widening tolerances:
     - Non-solid bodies (`BodyKind::Solid` required) or empty face selections.
     - Surfaces outside the direct analytic closure (`Plane`, `Cylinder`, `Cone`, `Sphere` only for `offset_faces`, `move_faces`, `replace_face`).
     - Degenerate/collapsing edits (zero/negative cylinder/sphere radius, cone apex collapse, collapsed or inverted adjacent edges, inward replacement orientation).
     - Unresolvable or ambiguous `delete_faces` gap closures (`KernelError::Unsupported`).
   - Resolve target face IDs deterministically in body face order (supporting both stable entity IDs and 0-based face indices mapped deterministically against the evaluated target `Body`).
   - Execute each command through the session rebuild/history pipeline as **1 atomic undoable/redoable step** (`doc.undo` restores the exact prior program state; `doc.redo` reapplies it).
2. **Feature Recognition & Defeaturing (`cadio_kernel::recognition`)**:
   - Register read-only command `observe.recognize_features` (`Group::Observe`, `.off_tile()`, `#[serde(deny_unknown_fields)]`) taking target body `id` (defaulting to active/latest built solid) and optional linear/angular tolerances, invoking `cadio_kernel::recognition::recognize_features(&body, tolerance)`.
   - Return structured JSON (`RecognizedFeaturesResult`) containing counts and per-feature entries (`index`, `kind`, `faces`, `support_faces`, plus summary scalars such as `radii`, `depth`, `height`, `width`, `angle_rad`) in `FeatureReport::features()` deterministic order with zero mutation of `Session` or `Document`.
   - Register mutating path-free `.off_tile()` command `doc.defeature` dispatching to:
     - `cadio_kernel::recognition::defeature_holes(&body, tolerance)` for batch hole removal,
     - `cadio_kernel::recognition::defeature_chamfers(&body, tolerance)` for batch chamfer removal,
     - `cadio_kernel::recognition::defeature_pockets(&body, tolerance)` for batch pocket removal,
     - `cadio_kernel::recognition::defeature_faces(&body, &face_ids)` for removing a specific recognized feature's face list (or explicitly selected faces) in 1 atomic undo step.
   - Surface kernel refusals verbatim when a feature cannot heal back into a valid solid (e.g., multi-support or corner fillets refused by `defeature_fillet` / `delete_faces`) without mutating the document.
3. **Explicit B-Rep Healing & Independent Guardrail (`cadio_kernel::heal`, `cadio_exchange::step`)**:
   - Keep `cadio_exchange::step` (`read_step_with_report`, `read_assembly_with_report`, `doc.import_step`) strictly Stage 3 diagnostic-only: never silently sew edges, flip faces, collapse micro-edges, or inflate tolerances during STEP import.
   - Register path-free `.off_tile()` command `doc.heal` (`#[serde(deny_unknown_fields)]`) taking `HealParams`, invoking `cadio_kernel::heal::heal_body(&body, HealOptions { sew_tolerance, min_edge_length, resync_pcurves, fix_orientation })`, and returning `HealResult`:
     - `id: String`
     - `sewn_edges: usize`
     - `collapsed_micro_edges: usize`
     - `resynced_pcurves: usize`
     - `flipped_faces: usize`
     - `max_tolerance_inflation: f64`
     - `notes: Vec<String>`
     - `closed_after: bool` (checked via closed manifold edge pairing / `cadio_kernel::validate::validate` after healing)
   - Persist `doc.heal` in the Document Program so rebuilds and `doc.undo`/`doc.redo` stay deterministic and single-step atomic, and leave `scoped_commands` (`the_scoped_commands_are_the_reviewed_ones`) unchanged with zero new path-taking commands.

## 3. `cadio-design` Rust DSL, Eval, Lift, and Tokens (`crates/cadio-design`)

1. **Fluent `Part` Builders (`crates/cadio-design/src/part.rs`)**:
   - Add `Part` methods emitting the new `cadio_model::commands` records:
     - `Part::offset_faces(self, id: &str, target: &str, faces: impl IntoIterator<Item = u64>, distance: f64) -> Self`
     - `Part::move_faces(self, id: &str, target: &str, faces: impl IntoIterator<Item = u64>, translation: [f64; 3]) -> Self`
     - `Part::delete_faces(self, id: &str, target: &str, faces: impl IntoIterator<Item = u64>) -> Self`
     - `Part::defeature(self, id: &str, target: &str, mode: &str, faces: impl IntoIterator<Item = u64>) -> Self` (and/or typed helper for batch modes vs explicit faces)
     - `Part::heal(self, id: &str, target: &str, sew_tolerance: f64, min_edge_length: f64, resync_pcurves: bool, fix_orientation: bool) -> Self`
   - Also validate parameters via `cadio_model::commands::validate_record` (and provide `try_*` or clean error propagation inside `eval_rust_dsl` when invalid).
2. **`eval_rust_dsl` & Strict AST Ownership (`crates/cadio-design/src/eval.rs`)**:
   - Extend the `syn`-based Rust DSL evaluator (`eval_rust_dsl` and `eval_rust_dsl_with_overrides`) to evaluate `.offset_faces(...)`, `.move_faces(...)`, `.delete_faces(...)`, `.defeature(...)`, and `.heal(...)` chains on `Part`, supporting `let` bindings, parameter references, and arithmetic expressions.
   - Register numeric arguments (`distance`, `translation` components, `sew_tolerance`, `min_edge_length`) in `AstBindingMap` with `DirectLiteral`, `SingleVar`, `FormulaLocked`, or `LoopLocked` ownership so live literal scrubbing and `rewrite_ast_binding` respect Strict AST Ownership.
3. **`lift_document` Round-Tripping (`crates/cadio-design/src/lift.rs`)**:
   - Lift `doc.offset_faces`, `doc.move_faces`, `doc.delete_faces`, `doc.defeature`, and `doc.heal` records into idiomatic `.offset_faces(...)`, `.move_faces(...)`, `.delete_faces(...)`, `.defeature(...)`, and `.heal(...)` calls on `Part` with `LiftedLineLink` / `LiftedLiteralLink` entries and zero `UnliftedRecord`s.
4. **Deterministic Syntax Highlighting (`crates/cadio-design/src/dsl_tokens.rs`)**:
   - Ensure `tokenize_rust_dsl` highlights all tokens in the new `Part` method chains, slice/array literals (`&[0, 1]`, `[0.0, 0.0, 5.0]`), booleans, and numeric literals contiguously across `0..source.len()` without weakening `AstBindingMap` byte spans.

## 4. Desktop Shell Ribbon, Task Card, and Inspector (`crates/cadio-app/src/shell`)

1. **Ribbon `Direct` Tile & Chrome Budget (`crates/cadio-app/src/shell/ribbon.rs`, `icons.rs`)**:
   - Register path-free `.off_tile()` command `ui.begin_push_pull` (`#[serde(deny_unknown_fields)]`) to open/update/commit/cancel the interactive `task:push_pull` card.
   - Place the `Direct` tile (`toolbar:ui.begin_push_pull`, label `"Direct"`) in `MODEL_SECTIONS` (e.g., stacked cleanly alongside `Modify`/`Feature` tiles) using a curated inline SVG `CadioIcon` (zero `IconName`).
   - Verify layout across `1280×720`, `1440×900`, and `3840×2160` (`1920×1080@2x`): zero horizontal overflow past `width`, zero overlapping `toolbar:*` bounds, zero clipping, and invariant `112 px` top chrome (`viewport.y == 122 px`) and `66 px` bottom chrome.
2. **Interactive `task:push_pull` Card (`crates/cadio-app/src/shell/properties.rs`, `mod.rs`)**:
   - Render `task:push_pull` in the Inspector dock when `ui.begin_push_pull` is active:
     - Operation selector (`Offset`, `Move`, `Delete`)
     - Target body / selected faces summary (synced with viewport face selection, supporting single or multiple faces)
     - Numeric stepper/typing inputs: `Distance` for `Offset`; `dX`/`dY`/`dZ` for `Move`
     - Live non-mutating 3D preview & immediate refusal feedback inside the card when an edit leaves the direct closure
     - Confirm button (`task:push_pull:confirm`) committing `doc.offset_faces`, `doc.move_faces`, or `doc.delete_faces` in 1 atomic undo step, and Cancel (`task:push_pull:cancel` / `Escape`) dismissing cleanly without mutating the document.
3. **Inspector `RECOGNIZED FEATURES` & Conditional `Heal` (`crates/cadio-app/src/shell/properties.rs`)**:
   - Add `RECOGNIZED FEATURES` section (`inspector:recognized_features`) in `panel:properties`:
     - Header `Detect` button (`inspector:recognized_features:detect`) calling `observe.recognize_features` for the active/selected solid and caching the detected `FeatureReport` for the current body version.
     - Per-feature rows (`inspector:recognized_features:item:{i}`) showing feature kind (`Hole`, `CircularBoss`, `Fillet`, `Chamfer`, `Pocket`, `Boss`), face count, and key dimension, paired with a `Remove` button (`inspector:recognized_features:remove:{i}`) calling `doc.defeature` (`mode: "faces"`, `faces: feature.faces`) in 1 undoable step (plus batch `Remove Holes` / `Remove Chamfers` / `Remove Pockets` actions when applicable or per-feature dispatch).
   - Add conditional `Heal` section/button (`inspector:heal`) visible whenever the active body has open edges (`open_edges > 0` / `!closed`, such as an unclosed imported STEP shell), wired to `doc.heal`:
     - Clicking `inspector:heal` runs `doc.heal` in 1 undoable step and surfaces the resulting `HealReport` counts (`sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`) and `closed_after` badge in `panel:properties` (`inspector:heal:report`).
     - Keep all colors and text sizes sourced from `theme.rs` (`just ui-tokens`, `just ui-type`, `just ui-layering`).

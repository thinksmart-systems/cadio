# Design: Wave 23 M4 Modeling Wiring

## 1. Shared Command Vocabulary & Validation (`crates/cadio-model/src/commands.rs`)

1. **Command Constants & `#[serde(deny_unknown_fields)]` Parameter Structs**:
   - `DATUM_PLANE` (`"doc.create_datum_plane"`): `DatumPlaneParams` — optional `name`, plane specification via named reference (`xy`/`xz`/`yz` or existing datum plane) + signed `offset` (or explicit `origin`, `normal`, optional `x_axis`), and optional `unit`. Rejects empty/blank names when supplied, non-finite coordinates/offsets, or zero-length normals.
   - `DATUM_AXIS` (`"doc.create_datum_axis"`): `DatumAxisParams` — optional `name`, axis specification via `origin` + `direction` (or named axis `x`/`y`/`z` / datum plane normal), and optional `unit`. Rejects non-finite coordinates or zero-length direction vectors.
   - `CHAMFER` (`"doc.chamfer"`): `ChamferParams` — `id: String`, `edges: Option<Vec<usize>>` (and/or `edge_ids: Option<Vec<u64>>`), optional `seed_edge: Option<usize>` (or `EntityId`), `tangent_chain: bool` (default `false`), optional `angle_tolerance: Option<f64>`, `distance: f64` (`> 0.0`, finite).
   - `FILLET` (`"doc.fillet"`): extend `FilletParams` cleanly with `#[serde(default)]` optional `seed_edge`, `tangent_chain: bool`, `angle_tolerance: Option<f64>`, and arbitrary edge addressing (`edges` / `edge_ids`) while keeping `FilletParams { id, edges, radius }` JSON and struct compatibility intact (`radius >= 0.0` for legacy `0.0` removal, `> 0.0` for general `fillet_edges`).
   - `FILLET_VARIABLE` (`"doc.fillet_variable"`): `FilletVariableParams` — `id: String`, target `edge` (index or `EntityId`), `r0: f64` (`> 0.0`, finite), `r1: f64` (`> 0.0`, finite).
   - `DRAFT` (`"doc.draft"`): `DraftParams` — `id: String`, `faces: Vec<usize>` (non-empty), `neutral_plane: String` (or `DatumRef`: named datum plane, `"xy"`/`"xz"`/`"yz"`, or explicit `{ origin, normal }`), `pull_direction` (named datum axis, `"x"`/`"y"`/`"z"`, or `[f64; 3]`), and `angle_degrees: f64` (finite, non-zero, `|angle_degrees| < 90.0`).
   - `SWEEP` (`"doc.sweep"`): `SweepParams` — supports both general 3D curve sweep (`profile` / `on` feature ID, 3D spine curve `CurveDef` / polyline / datum-aligned path, `twist_degrees` / `twist_radians`, `end_scale`, optional `name`) and backward-compatible legacy `{ on, path, name }` polyline sweeps.
   - `LOFT` (`"doc.loft"`): `LoftParams` — `sections: Vec<LoftSectionSpec>` (`len() >= 2`), where each section pairs a profile source (feature ID, profile loops/points/arcs, or sketch) with a plane reference (named datum plane, `"xy"`/`"xz"`/`"yz"` + `at` offset, or explicit `Plane`), plus optional `name`.
2. **Validation & Legacy Serialization Guarantees**:
   - Wire all new command constants into `validate_record` (and `Command` / `NAMES` where appropriate without breaking existing `NAMES` tests if any assert exact counts).
   - No new `!` document directives are required when datums are persisted as `doc.create_datum_plane` / `doc.create_datum_axis` `Record`s, preserving byte-identical Schema 2 `to_text()` and `digest()` for all existing documents.

## 2. Construction Datums & Kernel Wiring (`crates/cadio-app/src/session/`)

1. **Construction Datum Entities (`Session`)**:
   - Store resolved `Plane` (for `doc.create_datum_plane`) and `origin`/`direction` (for `doc.create_datum_axis`) on construction features (`geometry: false`, non-solid datum payload) so they carry persistent IDs, appear in the Browser tree, do not contribute solid volume/area/mesh closure, and support `doc.set_hidden`, `doc.rename_feature`, `doc.delete_feature`, `doc.undo`/`doc.redo`, and `doc.save`/`doc.open` replay.
   - Provide a shared datum resolver helper used by `doc.loft`, `doc.draft`, `doc.mirror`, and `doc.create_profile` to resolve a plane or axis identifier against active session datums first, then canonical `"xy"`/`"xz"`/`"yz"` or `"x"`/`"y"`/`"z"` names, refusing unknown or suppressed datum names cleanly without mutation.
2. **General Edge-Chain Fillet, Chamfer, Variable Fillet & Tangent Chain Observation**:
   - Edge resolution maps picked/requested edge indices (against `body.edges()` / scene edge index order) or explicit `EntityId`s deterministically to `cadio_model::EntityId`s, optionally expanding via `cadio_kernel::blend::propagate_tangent_chain(&body, seed, angle_tol)`.
   - `doc.chamfer` calls `cadio_kernel::blend::chamfer_edges(&body, &edge_ids, params.distance, Tolerance::default())`.
   - `doc.fillet` calls `cadio_kernel::blend::fillet_edges(&body, &edge_ids, params.radius, Tolerance::default())` whenever `seed_edge`, `tangent_chain`, or general non-vertical/arbitrary edges are requested; when legacy vertical-edge parameters (`edges: None` or vertical indices, or `radius == 0.0` removal) apply on a swept/extruded prism and general `fillet_edges` is not triggered or falls back, preserves `cadio_kernel::fillet::fillet_vertical_edges` behavior cleanly.
   - `doc.fillet_variable` calls `cadio_kernel::fillet_variable::fillet_edge_variable(&body, edge_id, params.r0, params.r1, Tolerance::default())`.
   - `observe.tangent_chain` (`.off_tile()`, `records = false`, `#[serde(deny_unknown_fields)]`, zero path fields) resolves the target body and `seed_edge`, calls `cadio_kernel::blend::propagate_tangent_chain`, and returns the ordered chain edge indices and `EntityId`s without mutating `Session`.
3. **Draft, Sweep, Loft & General Fuse Fallback**:
   - `doc.draft` resolves face indices to `body.faces()` `EntityId`s, resolves `neutral_plane` and `pull_direction` (supporting datum names), converts `angle_degrees` to radians, and executes `cadio_kernel::draft::draft_faces`.
   - `doc.sweep` invokes `cadio_kernel::loft::sweep_along_curve(&profile, &spine, SweepOptions { twist_radians, end_scale }, Tolerance::default())` for 3D curve/options requests while retaining backward compatibility with existing `{ on, path }` polyline `doc.sweep` records.
   - `doc.loft` resolves each section's `Profile` and `Plane` (including named datum planes) into `cadio_kernel::loft::LoftSection` and invokes `cadio_kernel::loft::loft_sections(&sections, Tolerance::default())`.
   - `doc.boolean` (both `Session::boolean_bodies` / `Session::combine_bodies` and `Session::build` `doc.combine`) catches `KernelError::Unsupported { .. }` from `cadio_kernel::solid_boolean::combine_bodies` (or outline combination when operands lack sweep outlines) and falls back to `cadio_kernel::fuse::general_fuse(&a, &b, operation, Tolerance::default())`, propagating any subsequent refusal verbatim.
   - Every mutating command (`doc.create_datum_plane`, `doc.create_datum_axis`, `doc.chamfer`, `doc.fillet`, `doc.fillet_variable`, `doc.draft`, `doc.sweep`, `doc.loft`) records canonical `.cadio` recipes, replays deterministically, and commits in 1 atomic undo/redo step (`self.checkpoint()` only after kernel validation succeeds).

## 3. `cadio-design` Rust DSL, Evaluation, Lifting & Tokens (`crates/cadio-design/`)

1. **`Part` Fluent Builders (`crates/cadio-design/src/part.rs`)**:
   - Add `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}` lowering to `doc.create_datum_plane`, `doc.create_datum_axis`, `doc.chamfer`, `doc.fillet_variable`, `doc.draft`, `doc.sweep`, and `doc.loft` records with `SourceLocation` provenance.
   - Extend `Part` evaluation (`Part::build` / `Command::Boolean` & new M4 feature arms):
     - Resolve named datums within the part's evaluation context so `loft`, `draft`, `mirror`, and `sketch` / `create_profile` can reference prior datum features.
     - Route `chamfer`, `fillet` (with `fillet_edges` / tangent chain fallback to `fillet_vertical_edges`), `fillet_variable`, `draft`, `sweep`, and `loft` through the corresponding `cadio-kernel` entry points.
     - Route `Part::{union, subtract, intersect}` (`Command::Boolean`) through `cadio_kernel::solid_boolean::combine_bodies` first and fall back to `cadio_kernel::fuse::general_fuse` whenever `combine_bodies` returns `KernelError::Unsupported`.
2. **`eval_rust_dsl`, `lift_document` & `dsl_tokens`**:
   - Extend `crates/cadio-design/src/eval.rs` so `eval_rust_dsl` evaluates `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}` (and parameter struct forms) in-process, recording numeric scalar inputs (`offset`, `distance`, `r0`, `r1`, `angle`, `twist`, `end_scale`, coordinates) in `AstBindingMap` (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`) for Strict AST Ownership `rewrite_ast_binding`.
   - Extend `crates/cadio-design/src/lift.rs` to lift `doc.create_datum_plane`, `doc.create_datum_axis`, `doc.chamfer`, `doc.fillet` (including `seed_edge`/`tangent_chain`), `doc.fillet_variable`, `doc.draft`, `doc.loft`, and general `doc.sweep` records into clean `Part::*` calls with `LiftedLineLink` and `LiftedLiteralLink` provenance (keeping legacy `{ on, path }` polyline `doc.sweep` records compatible with existing unlifted tests unless upgraded to the general schema).
   - Extend `crates/cadio-design/src/dsl_tokens.rs` (`is_type_or_builder` / classification) so M4 parameter/option types (`DatumPlaneParams`, `DatumAxisParams`, `ChamferParams`, `FilletVariableParams`, `DraftParams`, `LoftParams`, `SweepParams`, `LoftSection`, `SweepOptions`, etc.) highlight cleanly via `DslTokenKind::TypeOrBuilder` with contiguous `0..source.len()` byte spans.

## 4. Desktop Shell Ribbon, Icons & Interactive Task Cards (`crates/cadio-app/src/shell/`)

1. **Path-Free Commands & `scoped_commands` Invariant**:
   - All new commands (`doc.create_datum_plane`, `doc.create_datum_axis`, `doc.chamfer`, `doc.fillet_variable`, `doc.draft`, `doc.loft`, `observe.tangent_chain`, plus interactive triggers `ui.begin_chamfer`, `ui.begin_draft`, `ui.begin_loft`) declare `.off_tile()`, `#[serde(deny_unknown_fields)]` on params and results, and zero `"format": "path"` properties, keeping `the_scoped_commands_are_the_reviewed_ones` untouched.
2. **Ribbon Packing, Curated `CadioIcon` & Multi-Resolution Chrome**:
   - Add curated 16×16 outline `currentColor` SVGs in `crates/cadio-app/src/shell/icons.rs` (`CadioIcon` variants for `Chamfer`, `Draft`, `Sweep`, `Loft`, `Datum` — zero `IconName`).
   - Pack `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` cleanly into existing 2-row `stack` slots in `MODEL_SECTIONS` (e.g., `Modify` pairing `doc.fillet` with `stack(trigger("ui.begin_chamfer"), trigger("ui.begin_draft"))`, `Create` / `Feature` packing `doc.sweep`, `ui.begin_loft`, and `doc.create_datum_plane` / `Datum` inside 2-row `stack` columns) so total Ribbon width fits cleanly inside `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) without horizontal overflow, vertical clipping, or tile overlap, and keeping top (`112 px` token sum, `viewport.y == 122 px`) and bottom (`66 px`) chrome invariant.
3. **Interactive Task Cards (`task:chamfer`, `task:draft`, `task:loft`)**:
   - Register path-free `.off_tile()` `ui.begin_chamfer`, `ui.begin_draft`, and `ui.begin_loft` mutually exclusive with `Session::pending` and other task cards (`Shell::task`, `mirror_task`, `pattern_task`).
   - Render `task:chamfer` (target body, picked edges / tangent-chain toggle + preview, setback `distance` stepper/input, `confirm`/`cancel`), `task:draft` (target body, picked faces, neutral plane / datum selector, pull direction / datum axis selector, `angle` stepper/input, `confirm`/`cancel`), and `task:loft` (2+ profile/section + plane/datum selectors, `confirm`/`cancel`) inside `panel:properties`.
   - Committing executes the underlying `doc.*` command in 1 atomic undoable step and closes the card; kernel refusals keep the card open with visible refusal text; `Escape` (`ui.escape`) or `cancel` dismisses without mutating the document.

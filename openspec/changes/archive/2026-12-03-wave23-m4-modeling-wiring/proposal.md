# Change: Wave 23 M4 Modeling Wiring (Datums, Edge Blends, Draft/Sweep/Loft, General Fuse, Rust DSL & Shell UI)

## Why

The `cadio-kernel` M4 modeling engines already implement general B-Rep edge blending (`cadio_kernel::blend::{chamfer_edges, fillet_edges, propagate_tangent_chain}`), variable-radius edge fillets (`cadio_kernel::fillet_variable::fillet_edge_variable`), face drafting (`cadio_kernel::draft::draft_faces`), general curve sweeps and multi-section lofts (`cadio_kernel::loft::{sweep_along_curve, loft_sections}`), and cellular booleans (`cadio_kernel::fuse::general_fuse`). However, these kernel capabilities are not yet wired across `cadio-model`, `cadio-design`, and `cadio-app`:

1. **Named Construction Datums (`cadio-model`, `cadio-app`)**: Documents lack persisted, referenceable construction datum planes and datum axes (`doc.create_datum_plane`, `doc.create_datum_axis`), forcing downstream features (`doc.loft`, `doc.draft`, `doc.mirror`, `doc.create_profile`) to rely only on world `xy`/`xz`/`yz` literals or raw inline coordinates.
2. **General Edge-Chain Fillet, Chamfer & Variable Fillet (`cadio-model`, `cadio-app`)**: `doc.fillet` currently routes only through `fillet_vertical_edges`, and `doc.chamfer`, `doc.fillet_variable`, and read-only `observe.tangent_chain` do not exist.
3. **Draft, Curve Sweep & Loft (`cadio-model`, `cadio-app`)**: `doc.draft` and `doc.loft` are absent from the command vocabulary and session, and `doc.sweep` is wired only to legacy 2D polyline `sweep_along` rather than `cadio_kernel::loft::sweep_along_curve`.
4. **General Boolean Upgrade (`cadio-design`, `cadio-app`)**: `doc.boolean` and `Part::{union, subtract, intersect}` fail when the specialized analytic boolean path (`combine_bodies` / outline path) returns `KernelError::Unsupported`, instead of falling back cleanly to `cadio_kernel::fuse::general_fuse`.
5. **Rust DSL & Desktop Shell UX (`cadio-design`, `cadio-app`)**: `cadio-design` (`Part`, `eval_rust_dsl`, `lift_document`, `dsl_tokens`) lacks M4 builders and lifting/highlighting, and the desktop shell Ribbon (`Chamfer`, `Draft`, `Sweep`, `Loft`, `Datum`) and Property Panel (`task:chamfer`, `task:draft`, `task:loft`) do not yet expose interactive M4 authoring workflows.

## What Changes

- **Datum Planes & Axes (`cadio-model`, `cadio-app`)**:
  - Add `cadio_model::commands::{DATUM_PLANE, DATUM_AXIS}` (`doc.create_datum_plane`, `doc.create_datum_axis`), `DatumPlaneParams`, and `DatumAxisParams` (`#[serde(deny_unknown_fields)]`) with model-level validation.
  - Persist named construction datums canonically in `.cadio` Document Programs (preserving byte-identical Schema 2 output when no datums exist) without contributing solid mass/mesh closure, and resolve named datum references in `doc.loft`, `doc.draft`, `doc.mirror`, and `doc.create_profile`.
- **General Edge-Chain Fillet, Chamfer & Variable Fillet (`cadio-model`, `cadio-app`)**:
  - Add `cadio_model::commands::{CHAMFER, FILLET_VARIABLE}` (`doc.chamfer`, `doc.fillet_variable`), `ChamferParams`, and `FilletVariableParams` (`#[serde(deny_unknown_fields)]`).
  - Wire `doc.chamfer` to `cadio_kernel::blend::chamfer_edges`, `doc.fillet_variable` to `cadio_kernel::fillet_variable::fillet_edge_variable`, and upgrade `doc.fillet` (`FilletParams`) to accept arbitrary `edges` / `seed_edge` + `tangent_chain` via `cadio_kernel::blend::fillet_edges` with full backward-compatible fallback to `cadio_kernel::fillet::fillet_vertical_edges` for legacy vertical-edge records.
  - Register path-free read-only `.off_tile()` `observe.tangent_chain` wired to `cadio_kernel::blend::propagate_tangent_chain`.
- **Draft / Sweep / Loft (`cadio-model`, `cadio-app`)**:
  - Add `cadio_model::commands::{DRAFT, SWEEP, LOFT}` (`doc.draft`, `doc.sweep`, `doc.loft`), `DraftParams`, `SweepParams`, and `LoftParams` (`#[serde(deny_unknown_fields)]`), wired respectively to `cadio_kernel::draft::draft_faces`, `cadio_kernel::loft::sweep_along_curve` (preserving backward compatibility with legacy `{ on, path }` polyline records), and `cadio_kernel::loft::loft_sections`.
  - Persist all M4 operations in `.cadio` with deterministic replay, `doc.compare` / `doc.patch` support, and 1-step atomic `doc.undo` / `doc.redo`.
- **General Boolean Fallback (`cadio-design`, `cadio-app`)**:
  - Upgrade `doc.boolean` and `Part::{union, subtract, intersect}` evaluation so when the specialized analytic boolean path returns `KernelError::Unsupported`, evaluation invokes `cadio_kernel::fuse::general_fuse` before refusing.
- **Rust DSL Builders, Evaluator, Lifter & Tokenizer (`cadio-design`)**:
  - Add `Part::{datum_plane, datum_axis, chamfer, fillet_variable, draft, sweep, loft}` in `cadio-design`, evaluate them in `eval_rust_dsl` with `AstBindingMap` ownership and `rewrite_ast_binding`, lift M4 records cleanly in `lift_document` with `LiftedLineLink`/`LiftedLiteralLink` provenance, and classify M4 types/builders in `dsl_tokens`.
- **Desktop Shell Ribbon & Interactive Task Cards (`cadio-app`)**:
  - Keep all new M4 commands path-free `.off_tile()` (`#[serde(deny_unknown_fields)]`), preserving `the_scoped_commands_are_the_reviewed_ones`.
  - Pack Ribbon `Chamfer`, `Draft`, `Sweep`, `Loft`, and `Datum` cleanly into 2-row `stack` slots using curated inline SVG `CadioIcon` entries (zero `IconName`) fitting `1280×720`, `1440×900`, and `3840×2160` in dark and light themes with fixed `112 px` / `66 px` chrome.
  - Mount interactive `task:chamfer`, `task:draft`, and `task:loft` cards in `panel:properties` with selection/datum/numeric controls, `Escape` cancellation, refusal retention, and 1-step atomic undo/redo.

## Impact

- Affected specs: `cadio-architecture`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app` (consuming existing `cadio-kernel` M4 APIs without breaking `docs/architecture.md` dependency direction).
- Preserves zero new external crates (`--offline --locked`), `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, explicitly reviewed `scoped_commands`, byte-identical legacy `.cadio` serialization, and fixed chrome heights (`112 px` top token sum, `66 px` bottom).

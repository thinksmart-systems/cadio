# Tasks

## 1. cadio-kernel

- [x] 1.1 Move the NURBS-patch sheet builder out of `cadio-design` into its owning crate: add `pub fn sheet_body_from_surfaces(surfaces: &[NurbsSurface], tolerance: Tolerance) -> Result<Body, String>` in `crates/cadio-kernel/src/shell.rs`, building a `BodyKind::Sheet` with one four-sided face per patch, boundary loops taken at each patch's `u`/`v` domain, and pcurves restated by `crate::pcurve::fill_pcurves`.

## 2. cadio-model

- [x] 2.1 Add `CONCATENATE_SURFACES` and `FILL_N_SIDED` to `cadio_model::commands::NAMES` so the two commands a design source already lowers are part of the vocabulary the registry is checked against, and update the ledgers that pin `NAMES`' length (`crates/cadio-model/tests/commands.rs`, `crates/cadio-model/tests/mirror.rs`).

## 3. cadio-design

- [x] 3.1 Make `crates/cadio-design/src/part.rs`'s `nurbs_surfaces_to_sheet_body` delegate to `cadio_kernel::shell::sheet_body_from_surfaces`, so there is one sheet builder and it lives in the crate that owns geometric construction.
- [x] 3.2 Update the design fixtures (`fixtures/design/{flange,panel,recess,refused,round,tray}/src/lib.rs`) whose `BooleanParams` literals state the new `fuzzy_tolerance` and `tools` fields, so a fixture project compiles against the model's contract.

## 4. cadio-app session and commands

- [x] 4.1 Wire `Session::evaluate_clashes` and `Session::interfering_entities` to `cadio_kernel::interference::exact_interference`, and extend `ClashPair` additively with `overlap_volume: f64` and `fallback_used: bool` (both `#[serde(default)]`) while preserving `a`, `b`, `overlap`, `resolution` and `samples`.
- [x] 4.2 Route `Session::fillet_variable_feature` through `cadio_kernel::blend::fillet_edges_variable`, mapping `FilletRadiusLaw::{Linear,Smooth,Table}` onto `blend::RadiusLaw` and reading a record with no `law` as the linear law its own `r0`/`r1` state, with the canal-surface fallback for an open straight edge and an entity-naming refusal helper (`blend_refusal`) shared by `doc.fillet`, `doc.chamfer`, `doc.fillet_tritangent` and `doc.fillet_variable`.
- [x] 4.3 Add `Session::boolean_with(a, b, operation, fuzzy_tolerance, tools)` routing a stated fuzzy tolerance to `cadio_kernel::fuse::general_fuse_with_options` and named tool bodies to `cadio_kernel::fuse::general_fuse_many`, write both into the `doc.combine` record, and rebuild them in `build_with_datums` so replay and a live click agree.
- [x] 4.4 Wire `HealParams.preset` to `HealOptions::industrial()` / `HealOptions::default()` with a record's own parameters overriding the preset, and add `#[serde(default)] rule_stats: BTreeMap<String, HealRuleStatsSummary>` (with a `JsonSchema`-derived `HealRuleStatsSummary { checked, fixed, remaining }`) to `HealResult`.
- [x] 4.5 Carry the kernel's diagnostics: `sketch_constraints::SolveReport.conflicting_constraints: Vec<usize>` from `ConstraintStatus::Inconsistent`, reported by `sketch.solve` and `observe.sketch`, named in the `sketch.close` refusal, and shown beside the sketch status; heal rule statistics read by the inspector's `HEAL REPORT` block.
- [x] 4.6 Register `doc.concatenate_surfaces` and `doc.fill_n_sided` (both `#[serde(deny_unknown_fields)]`, `.off_tile()`, path-free, recorded) calling `cadio_kernel::nurbs_ops::{concatenate_surfaces_u, fill_n_sided_patch}` and pushing the resulting sheet in one undoable step, and add their `Part::` hover documentation to `crates/cadio-app/src/lsp.rs`.

## 5. cadio-app tests and docs

- [x] 5.1 Add `crates/cadio-app/tests/modeling/wave28_kernel_wiring.rs` (registered in `tests/modeling/main.rs`, no new top-level test file) covering exact clash volumes and the `fallback_used` flag, the radius law and its `r0`/`r1` fallback, fuzzy and multi-body booleans with record replay, heal presets and per-rule statistics, both surface operators with undo and replay, and the inspector's structured readouts.
- [x] 5.2 Extend `crates/cadio-app/tests/agent/command_contract_matrix.rs` with a contract for each of the two new commands (`flat_patch_spec` / `line_curve_spec` helpers, a valid invocation, a refusal with zero partial mutation, and a one-step undo) so the 100 % coverage gate stays the drift gate.
- [x] 5.3 Add `doc.concatenate_surfaces` and `doc.fill_n_sided` cases to `cases()` in `crates/cadio-app/tests/dsl/design_replay.rs`, and update `crates/cadio-app/tests/dsl/design_project.rs` where it asserts the interference finding's wording and the appended boolean statement.
- [x] 5.4 Sync the documented command count (250 → 252) in `docs/agent-workflow.md`, `docs/roadmap.md` and `skills/cadio/SKILL.md`.

## 6. Verification

- [x] 6.1 Run `cargo test -p cadio-app --test agent`, `--test dsl`, `--test modeling`, `cargo clippy -p cadio-app --all-targets -- -D warnings`, `just test-layout`, `just naming` and `just spec-check`, and record the pass counts, with no `#[ignore]`, no `unsafe`, no `HashMap`/`HashSet`, and no vendor identifiers.

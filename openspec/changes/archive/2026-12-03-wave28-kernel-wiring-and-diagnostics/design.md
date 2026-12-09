# Design: Wave 28 Kernel-to-App Wiring for Wave 27/28 operators and Structured Diagnostics

## 1. Exact interference (`crates/cadio-app/src/session/mod.rs`)

1. **One measurement, two shapes.** `cadio_kernel::interference::exact_interference` returns
   `ExactHit { overlap_volume, shared_body, fallback_used, resolution }`; the older `interference`
   returns `Hit { overlap, resolution, samples }`. `ClashPair` keeps every field of `Hit` and adds the
   two the exact route answers:
   - `overlap: f64` — the shared volume (equal to `overlap_volume`, kept so an existing reader sees the
     same key and the same units);
   - `resolution: f64` — the grid spacing on a fallback, or the tolerance the exact route measured at;
   - `samples: usize` — grid samples inside both bodies, `0` when the volume is exact;
   - `overlap_volume: f64` and `fallback_used: bool`, both `#[serde(default)]` so an older payload
     still deserializes and a reader can tell an exact number from an estimate.
2. **Both call sites move together.** `Session::evaluate_clashes` (`observe.clash`, `doc.fit` scope) and
   `Session::interfering_entities` (the highlight) read the same function, so the highlight and the
   report cannot disagree about which pair interferes. A pair is reported when `overlap_volume > 0.0`.

## 2. Radius law (`crates/cadio-app/src/session/m4.rs`)

1. **One entry point.** `Session::fillet_variable_feature` calls
   `cadio_kernel::blend::fillet_edges_variable(&body, &[edge_id], law, Tolerance::default())`, mapping
   `FilletRadiusLaw::{Linear{r0,r1}, Smooth{r0,r1}, Table{samples}}` onto
   `blend::RadiusLaw::{Linear{start,end}, Smooth{start,end}, Table}`. `None` is the linear law the
   record's own `r0`/`r1` state — the reading `cadio-design`'s `Part::eval` already makes, so the
   window and a design source cannot disagree about the same record.
2. **The open straight edge.** The ribbon skin rebuilds a closed blend and refuses an open straight
   edge it cannot part (the kernel's own tested shape is the closed rim). For a linear law that refusal
   is not the end of the answer: `fillet_variable::fillet_edge_variable` builds the canal surface the
   law's own path states exactly, so the command falls back to it, as `cadio-design` does. A `smooth`
   or `table` law has no such closed form and refuses in the kernel's words.
3. **Refusals name the entity.** `blend_refusal(error, entities)` appends `(entities 10)` to the
   kernel's sentence for `doc.fillet`, `doc.chamfer`, `doc.fillet_tritangent` and
   `doc.fillet_variable`, so a reader sees which edge or face was refused.

## 3. Boolean fuzzy tolerance and tool bodies (`crates/cadio-app/src/session/mod.rs`)

1. **`Session::boolean_with`.** A new entry point takes `(a, b, operation, fuzzy_tolerance, tools)`;
   `Session::boolean` delegates with neither. `doc.boolean` calls `boolean_with` with the record's own
   fields.
2. **Route by what the record states.**
   - Neither stated and both operands are drawn outlines on one plane and depth: the outline combine,
     unchanged.
   - Neither stated: the analytic pair with its `general_fuse` fallback, unchanged.
   - A fuzzy tolerance stated: `cadio_kernel::fuse::general_fuse_with_options` with
     `FuseOptions { fuzzy_tolerance, .. }` — fuzzy alignment is the general decomposition's work, and
     the analytic pair stays as the fallback when the decomposition refuses the pair.
   - Tool bodies named: `cadio_kernel::fuse::general_fuse_many(&[a, b, tools…], operation, options,
     tol)`.
3. **The record carries the set.** The written `doc.combine` recipe nests `a`, `b` and each tool's
   `{command, params}` and states `fuzzy_tolerance` when present. `Session::build_with_datums`'
   `doc.combine` branch rebuilds every operand from its recipe and routes through the same
   `combine_solids_with_bodies`, so replay and a live click produce the same body. Every combined
   source, tools included, is suppressed so one body survives.

## 4. Heal preset and per-rule statistics (`crates/cadio-app/src/session/m5.rs`)

1. **Preset first, record second.** `HealParams::preset` selects `HealOptions::industrial()` or
   `HealOptions::default()`. A parameter the record states *itself* overrides the preset; a value equal
   to `HealParams::default()`'s is the default rather than a decision, so it is compared against that
   rather than read as an override. Boolean fields can only be turned off (their default is `true`).
2. **`HealResult.rule_stats`.** `BTreeMap<String, HealRuleStatsSummary>` with
   `HealRuleStatsSummary { checked, fixed, remaining }`, derived from `JsonSchema` alongside the rest of
   `HealResult`, and `#[serde(default)]` so a result written before the field existed still reads. The
   map is `BTreeMap` — key order is the rule name's order, never a hash's.

## 5. Structured diagnostics

1. **Sketch conflicts.** `sketch_constraints::SolveReport` gains
   `conflicting_constraints: Vec<usize>`, taken from
   `KernelConstraintStatus::Inconsistent { conflicting_constraints, .. }` (QuickXplain's minimal
   conflicting subset) and empty for every other status. `sketch.solve` and `observe.sketch` report it;
   `sketch.close`'s refusal names the indices; the sketch toolbar shows them beside the status.
2. **Heal rules.** The inspector's `HEAL REPORT` block adds one line: how many rules ran, how much they
   fixed, and how much they left behind, naming the rules that left something.
3. **Blend entities.** Section 2.3's `blend_refusal` is the only place a blend refusal is formatted, so
   all four blend commands name their entities the same way.

## 6. Surface operators (`cadio-kernel`, `cadio-model`, `cadio-design`, `cadio-app`)

1. **The sheet builder belongs to the kernel.** `cadio_design::part::nurbs_surfaces_to_sheet_body`
   built a `BodyKind::Sheet` from NURBS patches with boundary loops and pcurves — geometric
   construction, which `docs/architecture.md` gives to the kernel. It moves to
   `cadio_kernel::shell::sheet_body_from_surfaces(surfaces, tolerance) -> Result<Body, String>`, and
   `cadio-design` delegates in one line, so there is one sheet builder rather than two.
2. **Two handlers.** `Session::concatenate_surfaces_feature` and `Session::fill_n_sided_feature`
   validate the record through `cadio_model::commands::validate_record`, convert the schema specs
   (`NurbsSurfaceSpec::to_nurbs_surface`, `NurbsCurveSpec::to_nurbs_curve`), call
   `nurbs_ops::concatenate_surfaces_u(patches, Continuity::{G1,G2}, tol)` or
   `nurbs_ops::fill_n_sided_patch(curves, tangents, tol)`, and push the sheet as one body feature with
   its recipe — so one `doc.undo` removes it and the document replays it.
3. **The vocabulary grows by two.** `CONCATENATE_SURFACES` and `FILL_N_SIDED` join
   `cadio_model::commands::NAMES`, the set of commands a design source writes as statements; both are
   already lowered by `cadio-design` and validated by the model, so a source could write a record the
   window could not replay. The LSP gains their `Part::` hover documentation.
4. **No new path.** Both commands take parameters, not files: they are `.off_tile()` and path-free, so
   `the_scoped_commands_are_the_reviewed_ones` is unchanged.

## 7. Verification

- `cadio-app`'s six domain suites (`agent`, `dsl`, `modeling`, `ui_ux`, `gpu_display`, `benchmarks`)
  stay the only top-level integration tests (`just test-layout`); the new coverage is
  `tests/modeling/wave28_kernel_wiring.rs`, registered in `tests/modeling/main.rs`.
- `command_contract_matrix` gains a contract for each new command (valid invocation, refusal with zero
  partial mutation, one-step undo) and its 100 % coverage check keeps the drift gate.
- `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check` and
  `cargo clippy --all-targets -- -D warnings` hold.

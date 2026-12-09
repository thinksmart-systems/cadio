# Change: Wave 28 Kernel-to-App Wiring for Wave 27/28 operators and Structured Diagnostics

## Why

Waves 27 and 28 landed a set of kernel and model capabilities that the desktop application and the
agent surface do not reach yet. Each one exists, is tested at the kernel boundary, and is invisible to
the person and the agent driving Cadio:

1. **Exact interference is unreachable from the window.** `cadio_kernel::interference::exact_interference`
   measures a pair's shared volume through the B-Rep intersection, states when it fell back to the ray
   grid, and says at what resolution. `cadio-app`'s `observe.clash`, `doc.fit` and the interference
   highlight still call the older `interference` entry point, so a pair is reported with a grid estimate
   and no reader can tell an exact number from an estimate.
2. **The radius law is dropped on the way to the blend.** `cadio_model::commands::FilletRadiusLaw` and
   `FilletVariableParams.law` are persisted and validated, and
   `cadio_kernel::blend::fillet_edges_variable` accepts a `RadiusLaw`, but
   `Session::fillet_variable_feature` still calls the older `fillet_variable::fillet_edge_variable` with
   two radii, so a `smooth` or `table` law a design states never reaches the geometry.
3. **A boolean's fuzzy alignment and tool bodies are ignored.** `BooleanParams.fuzzy_tolerance` and
   `BooleanParams.tools` are contract fields with validation, and
   `cadio_kernel::fuse::{general_fuse_with_options, general_fuse_many}` implement both, but
   `doc.boolean` reads neither: the window combines the analytic pair and silently drops the rest.
4. **The industrial repair preset and its per-rule statistics are dropped.** `HealParams.preset` is
   validated (`default` / `industrial`) and `cadio_kernel::heal::HealOptions::industrial()` exists, yet
   `doc.heal` builds a fixed `HealOptions`, and `HealReport.rule_stats` — which rules ran, what each
   checked, fixed and left behind — never reaches `HealResult` or the inspector.
5. **The kernel's diagnostics stop at the kernel boundary.** QuickXplain's minimal conflicting subset
   (`ConstraintStatus::Inconsistent { conflicting_constraints, .. }`) is computed for both sketch and
   assembly systems, `HealReport.rule_stats` is computed, and every blend refusal could name the entity
   it refused — but none of it reaches an agent's JSON or the desktop inspector, so "over-constrained"
   and "refused" are dead ends for the reader.
6. **Two commands in the model's vocabulary have no handler.** `CONCATENATE_SURFACES`
   (`doc.concatenate_surfaces`) and `FILL_N_SIDED` (`doc.fill_n_sided`) are lowered by
   `cadio-design` and implemented by `cadio_kernel::nurbs_ops::{concatenate_surfaces_u,
   fill_n_sided_patch}`, but the registry has no handler for either, so a design that writes one cannot
   be replayed by the window, and neither appears in the contract matrix, the palette or the ribbon.

## What Changes

- **Exact interference through `observe.clash` and `doc.fit` (`cadio-app`)**:
  - `Session::evaluate_clashes` and `Session::interfering_entities` call
    `cadio_kernel::interference::exact_interference` instead of `interference`.
  - `ClashPair` grows additively: `overlap_volume: f64` (the exact shared volume) and
    `fallback_used: bool`, both `#[serde(default)]`, so a reader of an older payload still parses,
    while `a`, `b`, `overlap`, `resolution` and `samples` keep their meaning (`samples` is `0` when
    the volume is exact rather than sampled).
- **The radius law reaches the blend (`cadio-app`)**:
  - `Session::fillet_variable_feature` unifies onto `cadio_kernel::blend::fillet_edges_variable`,
    mapping `FilletRadiusLaw::{Linear, Smooth, Table}` onto `blend::RadiusLaw` and treating a record
    with no law as the linear law its own `r0`/`r1` state (the same reading `cadio-design` already
    makes). A law the ribbon skin cannot part on an open straight edge falls back to the canal surface
    the law's own path states exactly; a law that states no valid radius refuses before the body moves.
- **Fuzzy tolerance and tool bodies in `doc.boolean` (`cadio-app`)**:
  - `Session::boolean_with(a, b, operation, fuzzy_tolerance, tools)` dials `general_fuse_with_options`
    for a stated fuzzy tolerance, `cadio_kernel::fuse::general_fuse_many` when tool bodies are named,
    and keeps the analytic pair with its `general_fuse` fallback when neither is stated.
  - The `doc.combine` record a boolean writes carries `fuzzy_tolerance` and the nested tool recipes, so
    `program::replay` rebuilds the same set without a session.
- **The heal preset and its rules reach the reader (`cadio-app`)**:
  - `Session::heal_feature` starts from `HealOptions::industrial()` or `HealOptions::default()`
    according to `HealParams.preset` and lets a parameter the record states itself override the preset.
  - `HealResult` gains `#[serde(default)] rule_stats: BTreeMap<String, HealRuleStatsSummary>` with a
    `JsonSchema`-derived summary matching `cadio_kernel::heal::HealRuleStats`; the inspector reads it.
- **Structured diagnostics in agent JSON and the inspector (`cadio-app`)**:
  - `Session::sketch_constraints::SolveReport` carries `conflicting_constraints: Vec<usize>` taken from
    `ConstraintStatus::Inconsistent`, surfaced by `sketch.solve` and `observe.sketch`, named in the
    `sketch.close` refusal, and shown beside the sketch status.
  - A blend refusal names the entities the kernel would not blend, so an operator sees which edge or
    face was refused rather than only that something was.
  - The inspector's `HEAL REPORT` section shows which rules ran and how much each fixed or left behind.
- **The two surface operators are registered (`cadio-app`)**:
  - `doc.concatenate_surfaces` and `doc.fill_n_sided` call
    `cadio_kernel::nurbs_ops::{concatenate_surfaces_u, fill_n_sided_patch}` and build their sheet body
    through `cadio_kernel::shell::sheet_body_from_surfaces` (the sheet builder `cadio-design` already
    used, moved into the kernel that owns body construction), in one undoable step, replayable from
    their records. Both are added to `cadio_model::commands::NAMES` — the vocabulary a design source
    writes — and to the LSP's method documentation.

## Impact

- Affected specs: `cadio-architecture`, `agent-operable-surface`, `cad-desktop-shell`.
- Affected crates: `cadio-kernel` (the sheet builder moves from `cadio-design` to `cadio-kernel`),
  `cadio-model` (the two surface commands join `NAMES`), `cadio-design` (its sheet builder delegates),
  `cadio-app` (session, commands, LSP, inspector), plus the design fixtures that state a boolean.
- Registry surface: 250 → 252 commands.
- Preserves `docs/architecture.md` dependency direction (the sheet builder moves *down* to the kernel,
  never up), zero new external crates (`--offline --locked`), `just naming`, `just ui-tokens`,
  `just ui-type`, `just ui-layering`, `the_scoped_commands_are_the_reviewed_ones` (no new path-taking
  command), deterministic collections only, and the fixed `112 px` / `66 px` shell chrome.

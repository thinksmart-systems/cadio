# Change: Wave 39 Stage 1 Sketch Closure and Mechanical Graduation Benchmarks

## Why

Waves 35–38 closed Stage 1's exchange, kernel, sub-assembly and drawing gaps. Two things were still
missing to call Stage 1 finished in a verifiable way:

1. **The last daily sketching tools.** A drawn outline could be trimmed, offset, mirrored and
   patterned, but a person could not *extend* an open segment to the next thing it meets, *round* a
   corner, or *bevel* it — the three edits a sketcher reaches for most. There was also no published
   live inference cue (what the cursor is about to snap to) and no read-back of the sketch's DOF and
   constraint state to check a loop is under-constrained before closing it.
2. **No single end-to-end measurement of Stage 1.** The benchmark suite held three manufacturable
   assembly documents. Nothing exercised a Stage 1 closure as one running part: a STEP round-trip, a
   curved boolean + tangent-chain fillet + curved shell, a linked external sub-assembly that reloads,
   a resolved production drawing sheet, or a sketch closed into a solid.

## What Changes

- **Sketch corner editing (`cadio-kernel::sketch_edit`, `cadio-app::shell::sketch`)**:
  - `extend_to_first_intersection` runs one end of an open segment along its own line to the nearest
    segment it meets, and refuses when nothing lies ahead.
  - `fillet_corner` rounds the corner where two segments meet with a tangent arc, `chamfer_corner`
    bevels it with two distances, both trim the two segments, and both refuse a radius or distance
    that does not fit the legs.
  - Corner edits renumber segments, so they drop the constraints that named the old indices rather
    than misreading them onto the new bevel, and undo restores the exact pre-edit loop.
- **Commands (`cadio-model::commands` IDs, `cadio-app::session::builtin` parameters)**:
  `sketch.extend`, `sketch.fillet` and `sketch.chamfer` are declared with closed parameter schemas,
  validated at the registry, and dispatched by the shell onto the drawn outline.
- **Live state (`cadio-app::shell`)**: `sketch_snap_preview` publishes the inference cue as one word,
  `sketch_dof` and `sketch_constraint_state` publish the solver's freedom and state, and the overlay,
  status bar and inspector read them through named handles.
- **Five Stage 1 graduation benchmarks (`crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs`)**:
  `stage1_step_interop_bracket_benchmark`, `stage1_unified_boolean_tangent_fillet_shell_benchmark`,
  `stage1_external_subassembly_bom_benchmark`, `stage1_production_drawing_sheet_benchmark`, and
  `stage1_sketch_closure_to_solid_benchmark` — each authored through the real command/session/shell
  layer and asserting on real geometry, BOM rows, or written files inside a `TempDir`.
- **Docs**: `docs/benchmarks.md` states the eight benchmarks and what each measures, and
  `docs/product/roadmap.md` states the Stage 1 graduation scorecard (264 commands, 8 benchmarks,
  `wave35`..`wave39`) with the capability boundaries and Stage 2 gaps that remain.

## Impact

- Affected specs: `cadio-architecture`.
- Affected crates: `cadio-kernel` (`sketch_edit`), `cadio-model` (`commands`), `cadio-app` (shell,
  session, integration tests).
- Preserves `docs/architecture.md` dependency direction, `BTreeMap`/`BTreeSet` K0 determinism,
  domain-native naming, zero `unsafe`, zero `#[ignore]`, and `docs/provenance.md` isolation:
  every benchmark fixture is authored in code or written to a temporary directory.
- Not delivered here: importing an existing drawing, full GD&T/MBD/PMI annotation sets, dirty-STEP
  healing at industrial corpus scale, and out-of-core large-assembly streaming — those are Stage 2+
  work stated as such in the roadmap.

## 1. OpenSpec & STEP `HYPERBOLA` Conic Closure

- [x] 1.1 Add `openspec/changes/support-step-hyperbola-conic/` (`proposal.md`, `design.md`, `tasks.md`, and `document-program` delta spec) and validate with `just spec-check`.
- [x] 1.2 Parse `HYPERBOLA` in `crates/cadio-exchange/src/step/part21_parse.rs` with strict positive finite semi-axis validation.
- [x] 1.3 Implement exact rational degree-2 NURBS conversion, sub-arc splitting, analytic point inversion, and generator range inference in `crates/cadio-exchange/src/step/hyperbola.rs`.
- [x] 1.4 Wire `CurveEntity::Hyperbola` across 3D `EDGE_CURVE` (`part21_shells.rs`), `TRIMMED_CURVE` / nested trims / `OFFSET_CURVE_3D` / 2D `PCURVE` (`basis_curves.rs`), and wire sets (`part21_build.rs`).

## 2. Refusal Contracts, Benchmark Harness & Evidence

- [x] 2.1 Switch synthetic unknown-entity refusal tests (`step.rs`, `assembly.rs`, `dirty_corpus/assembly_cases.rs`, `assemblies_diff_and_io.rs`) and `docs/architecture.md` from `HYPERBOLA` to `CLOTHOID` so `StepError::Unknown` refusal coverage remains intact.
- [x] 2.2 Add unit and integration tests for valid/reversed/subdivided/trimmed/2D-pcurve `HYPERBOLA` curves, invalid-parameter/off-curve refusals, and end-to-end `W05`, `H15`, and `H21` import, validation, watertightness, volume, HLR, and OCCT 7.9.3 readback.
- [x] 2.3 Improve Stage-2 `probe_edge_fillet` candidate edge ranking in `crates/cadio-exchange/examples/wild_step_bench.rs` for pre-filleted parts (`H02`, `H24`).
- [x] 2.4 Re-run the full 50-case `wild-step` and 24-case `open-hardware-step` OCCT 7.9.3 benchmarks and update `docs/evidence/wild-step-baseline.md`, `docs/evidence/open-hardware-step-baseline.md`, `docs/architecture.md`, and `docs/product/roadmap.md`.

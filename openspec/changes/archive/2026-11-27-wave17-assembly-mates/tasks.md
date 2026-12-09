# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave17-assembly-mates/` (`proposal.md`, `design.md`, `tasks.md`, `specs/document-program/spec.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. Parametric Mates & Closed-Form Tree Solver (`crates/cadio-model`)

- [x] 2.1 Add `MateKind`, `TopologyAnchor`, `MateError` (including `MateError::Cycle` and `MultipleParents`), and command schemas/constants (`doc.mate`, `doc.remove_mate`, `doc.set_mate_value`) in `crates/cadio-model/src/commands.rs` and `src/mate.rs`.
- [x] 2.2 Implement closed-form deterministic `solve_mate_tree` computing child `OccurrencePlacement` transforms from parent frames, single-joint `Revolute` (angle) and `Slider` (offset) DOF state, and automatic downstream re-alignment on upstream dimension/parameter changes.
- [x] 2.3 Add `crates/cadio-model/tests/mates.rs` covering all 9 `MateKind` variants, `TopologyAnchor` frame resolution, deterministic tree traversal, upstream parameter/dimension re-alignment, `MateError::Cycle` refusal, and `Revolute`/`Slider` DOF state.

## 3. Design Source Mate Builder, Lifter, and Evaluator (`crates/cadio-design`)

- [x] 3.1 Add `Assembly::mate(...)` fluent builder with `SourceLocation` tracking and `cadio-model` validation lowering to `doc.mate` records in `crates/cadio-design/src/assembly.rs`.
- [x] 3.2 Upgrade `crates/cadio-design/src/lift.rs` (`lift_document`) to emit `.mate(...)` chains with zero unlifted commands while preserving `LiftedLineLink` and `LiftedLiteralLink` provenance.
- [x] 3.3 Extend `crates/cadio-design/src/eval.rs` (`eval_rust_dsl`) to evaluate `.mate(...)` chains and populate `AstBindingMap` ownership for mate scalar arguments.
- [x] 3.4 Add public-interface tests in `crates/cadio-design/tests/` verifying `Assembly::mate`, `lift_document` zero-unlifted round-trips, `eval_rust_dsl` `.mate(...)` chains, and negative cycle/invalid-anchor controls.

## 4. Desktop Shell Commands, `inspector:mates`, and Single-Joint DOF Preview (`crates/cadio-app`)

- [x] 4.1 Integrate mate evaluation and automatic re-alignment into `Session` (`crates/cadio-app/src/session/`) with zero windowing imports (`just ui-layering`).
- [x] 4.2 Register closed-schema, `.off_tile()`, zero-path commands `doc.mate`, `doc.remove_mate`, `doc.set_mate_value`, and `observe.mates` in `crates/cadio-app/src/session/builtin.rs` preserving `the_scoped_commands_are_the_reviewed_ones`.
- [x] 4.3 Add `inspector:mates` rows in Browser/Inspector and interactive single-joint DOF drag/slider preview for `Revolute` (angle) and `Slider` (offset) mates committing atomically in 1 undo step (`doc.set_mate_value`), preserving `112 px` / `66 px` chrome.
- [x] 4.4 Add public-interface tests in `crates/cadio-app/tests/wave17_assembly_mates.rs` covering `doc.mate`/`doc.remove_mate`/`doc.set_mate_value`, `observe.mates`, `inspector:mates`, live DOF preview without mid-drag revision bumps, 1-step undo/redo, cycle refusal, and closed-schema/pathless policy checks.

## 5. Verification

- [x] 5.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and affected `cadio-model`, `cadio-design`, and `cadio-app` test suites.

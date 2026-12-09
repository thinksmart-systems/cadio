# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave15-parameters-and-sketch-arcs/` (`proposal.md`, `design.md`, `tasks.md`, `specs/document-program/spec.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. Document Parameters, Expression Evaluator, and Bindings (`crates/cadio-model`)

- [x] 2.1 Implement pure-Rust `crates/cadio-model/src/expression.rs` (recursive-descent math parser/evaluator, `pi`, all 17 math/trig/angle functions, topological dependency sort with cycle detection, and `apply_binding` path resolver) and export from `crates/cadio-model/src/lib.rs`.
- [x] 2.2 Extend `Document` in `crates/cadio-model/src/document.rs` with `parameters` (`! param <name> = <expr>`), `bindings` (`! bind <target> = <expr>`), non-empty-only canonical serialization preserving byte-identical `to_text()`/`digest()` when empty, `evaluate_parameters`, and `resolve_bindings`.
- [x] 2.3 Add `crates/cadio-model/tests/parameters.rs` covering empty-doc byte identity, expression precedence/functions, topological evaluation, cycle/divide-by-zero refusals, top-level and nested array/field bindings, and canonical round-trip parity.

## 3. Design Source Parameters, Sketch Radius, and Lifter (`crates/cadio-design`)

- [x] 3.1 Add `Part::param(name, expr)` and `Sketch` `ConstraintBuilder::radius(arc, value)` in `crates/cadio-design` lowering deterministically to `Document` parameters, bindings, and `doc.set_constraints`.
- [x] 3.2 Upgrade `crates/cadio-design/src/lift.rs` (`lift_document`) to emit `let <name>: f64 = <expr>;` declarations paired with bound expressions and `c.radius(...)` constraints while preserving `LiftedLineLink` and `LiftedLiteralLink` accuracy.
- [x] 3.3 Add public-interface tests in `crates/cadio-design/tests/` verifying `Part::param`, `ConstraintBuilder::radius`, bound expression lifting, negative cycle/invalid-radius controls, and round-trip parity.

## 4. Sketch Arc Radius, 3D Reference Projection, Commands, and Inspector (`crates/cadio-app`)

- [x] 4.1 Add `ConstraintKind::Radius { arc, value }` (`R{value:.1}` glyph, Jacobian DOF rank, circumcircle convergence, and validation refusals) in `crates/cadio-app/src/session/sketch_constraints.rs`.
- [x] 4.2 Implement `ProjectedReference` (`ProjectedSegment` / `ProjectedCircle`) 3D edge projection onto sketch planes plus segment trim and point-mirror utilities in `crates/cadio-app/src/shell/sketch.rs`, with tests in `crates/cadio-app/tests/sketch_arcs_and_projection.rs`.
- [x] 4.3 Register closed-schema `.off_tile()` zero-path commands `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, `observe.parameters`, and `sketch.project_reference` in `crates/cadio-app/src/session/builtin.rs` preserving `the_scoped_commands_are_the_reviewed_ones` and `just ui-layering`.
- [x] 4.4 Add `inspector:parameters` and bound-parameter formula badges in `crates/cadio-app/src/shell/properties.rs` and `Radius` + `Project 3D` controls on `sketch:bar` in `crates/cadio-app/src/shell/sketch.rs`, preserving `112 px` / `66 px` chrome and zero HUD overlap across `1280×720` and `3840×2160`.

## 5. Verification

- [x] 5.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and affected `cadio-model`, `cadio-design`, and `cadio-app` test suites.

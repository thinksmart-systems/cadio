# Change: Wave 15 First-Class Document Parameters, Sketch Arc Radius, and 3D Edge Reference Projection

## Why

Two modeling and parametric ergonomics gaps remain across Cadio's Document Program, Rust Design Source, and Desktop Shell:

1. **No first-class parameters, expressions, or bindings**: `Document` records currently persist only flat numeric literals. Engineers cannot declare reusable named parameters (`! param width = 40`), compose cycle-checked mathematical formulas (`! param pitch = width / 2`), or bind parameters to feature/constraint fields (`! bind h1.width = width`) with live inspection and formula badges in the Unified Inspector Dock.
2. **Incomplete arc constraint and 3D reference sketch tooling**: The 2D sketch solver (`session::sketch_constraints`) supports nine constraint kinds without a direct `Radius` constraint for circular arcs, lacks a typed `sketch.project_reference` workflow for projecting 3D linear and circular edges onto the active sketch plane, and lacks reusable segment trim and point-mirror sketch utilities.

## What Changes

- **Document Program (`crates/cadio-model`)**:
  - Add first-class `Document::parameters` (`! param <name> = <expr>`) and `Document::bindings` (`! bind <target> = <expr>`), serialized canonically in sorted order ONLY when non-empty so documents without parameters or bindings preserve byte-identical `to_text()` and `digest()` output.
  - Add a pure-Rust, topological cycle-checked mathematical expression evaluator supporting `+`, `-`, `*`, `/`, unary `-`, parentheses, `pi`, and `abs`, `min`, `max`, `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `floor`, `ceil`, `round`, `pow`, `to_rad`, and `to_deg`.
  - Resolve bindings to finite `f64` values on target `Record` fields (including nested array/field paths) prior to kernel evaluation.
- **Design Source (`crates/cadio-design`)**:
  - Add `Part::param(name, expr)` and `Sketch` `ConstraintBuilder::radius(arc, value)` lowering deterministically to `Document` parameters, bindings, and `doc.set_constraints`.
  - Upgrade `lift_document` to emit clean `let <name>: f64 = <expr>;` declarations paired with bound expressions and `c.radius(...)` constraints while preserving `LiftedLineLink` and `LiftedLiteralLink` provenance.
- **Desktop Shell & Sketch (`crates/cadio-app`)**:
  - Add `ConstraintKind::Radius { arc, value }` as the tenth 2D sketch constraint with `R{value:.1}` glyphs, Jacobian DOF accounting, and iterative circumcircle convergence.
  - Add `sketch.project_reference` (projecting 3D linear and circular edges onto the active sketch plane as dashed reference geometry) plus pure-Rust segment trim and point-mirror sketch utilities.
  - Register closed-schema, `.off_tile()`, zero-path `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, and `observe.parameters` commands.
  - Add `inspector:parameters` in the Unified Inspector Dock with formula badges on bound parameters, and add `Radius` and `Project 3D` controls on `sketch:bar` preserving `112 px` / `66 px` shell chrome invariants.

## Impact

- Affected specs: `document-program`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app`.
- Preserves `docs/architecture.md` crate dependency direction (`cadio-model` pure Rust with zero workspace dependencies; `cadio-app/src/session/` free of windowing dependencies), `the_scoped_commands_are_the_reviewed_ones`, fixed chrome heights (`112 px` top token sum, `66 px` bottom), and byte-identical Schema 2 serialization for parameter-free documents.

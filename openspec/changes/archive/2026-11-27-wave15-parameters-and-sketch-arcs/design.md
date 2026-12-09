# Design: Wave 15 Parameters, Expression Evaluator, Sketch Arc Radius, and 3D Edge Projection

## 1. Document Parameters, Expressions, and Bindings (`crates/cadio-model`)

1. **Canonical Schema 2 Representation (`crates/cadio-model/src/document.rs`)**:
   - `Document` adds `parameters: BTreeMap<String, String>` and `bindings: BTreeMap<String, String>`, both initialized empty in `Document::new`.
   - `Document::to_text()` keeps `SCHEMA = 2` and emits `! param <name> = <expr>` and `! bind <target> = <expr>` in sorted `BTreeMap` order **only when non-empty**. Any document without parameters or bindings emits byte-identical `to_text()` and `digest()` output to pre-Wave-15 Schema 2 documents.
   - `Document::parse()` parses `! param <name> = <expr>` and `! bind <target> = <expr>` directives, rejecting invalid identifier names, empty expressions, or malformed syntax with structured `DocumentError` errors.
2. **Pure-Rust Mathematical Expression Evaluator (`crates/cadio-model/src/expression.rs`)**:
   - Recursive-descent parser and evaluator over float literals, identifiers (`[A-Za-z_][A-Za-z0-9_]*`), unary `-`/`+`, binary `+ - * /` (standard precedence), parentheses, constant `pi`/`PI`, and functions `abs`, `min`, `max`, `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `floor`, `ceil`, `round`, `pow`, `to_rad`, and `to_deg`.
   - `evaluate_parameters` builds a dependency graph over `Document::parameters`, detects self-references and dependency cycles topologically, and rejects syntax errors, unknown identifiers, unknown functions, arity mismatches, division by zero, and non-finite results (`NaN`/`inf`) with typed `ExpressionError` variants.
3. **Binding Resolution (`Document::resolve_bindings`)**:
   - Binding targets address `<record_id>.<field_path>` (supporting top-level fields such as `h1.width` and nested array/object paths such as `h2.constraints[2].value` or `points[1][0]`).
   - Before kernel evaluation, `resolve_bindings` evaluates parameters, evaluates each binding expression to a finite `f64`, and writes the scalar into the target `Record` parameter JSON while refusing missing records, missing fields, or out-of-bounds indices without partial mutation.

## 2. Design Source Parameters, Radius Constraint, and Lifter (`crates/cadio-design`)

1. **DSL Authoring (`crates/cadio-design/src/part.rs`, `src/sketch.rs`)**:
   - `Part::param(name, expr)` declares named parameter expressions on a part and supports parameter-driven bindings that lower into `Document::parameters`, `Document::bindings`, and evaluated feature records.
   - `ConstraintBuilder::radius(arc, value)` adds the 10th constraint kind (`Radius`) to L2 `Sketch::constrain(|c| ...)`, lowering into `doc.set_constraints` with `{ "kind": "radius", "arc": ..., "value": ... }`.
2. **Lifter (`crates/cadio-design/src/lift.rs`)**:
   - `lift_document(&Document) -> LiftedDesign` emits concise `let <name>: f64 = <expr>;` declarations for document parameters, pairs bound targets with their parameter expressions on lifted feature/constraint calls, and emits `c.radius(...)` for `Radius` constraints inside cohesive `Sketch` blocks while maintaining `LiftedLineLink` and `LiftedLiteralLink` spans.

## 3. Sketch Arc Radius, 3D Reference Projection, Commands, and Inspector (`crates/cadio-app`)

1. **10th Constraint Kind & Solver (`crates/cadio-app/src/session/sketch_constraints.rs`)**:
   - Adds `ConstraintKind::Radius { arc: usize, value: f64 }` (`#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]`), keeping `crates/cadio-app/src/session/` free of windowing dependencies (`just ui-layering`).
   - Renders `R{value:.1}` glyph anchored at the arc's midpoint/`through` point, contributes radius residual and Jacobian rows for accurate DOF rank computation, and converges the 3-point circumcircle `(p_start, through, p_end)` to `value` while refusing non-positive/non-finite radii, non-arc indices, or impossible `2 * radius < chord` constraints with fixed endpoints.
2. **3D Reference Projection and Sketch Utilities (`crates/cadio-app/src/shell/sketch.rs`)**:
   - Adds `ProjectedReference` (`ProjectedSegment` / `ProjectedCircle`) projecting 3D linear edges and coplanar circular edges onto the active sketch plane via `sketch.project_reference` as dashed reference geometry usable for snapping and `Concentric` constraints without extruding solid walls.
   - Provides pure-Rust sketch editing utilities for trimming segments at intersections and mirroring points across a line.
3. **Closed-Schema Commands and Unified Inspector UI (`crates/cadio-app/src/session/builtin.rs`, `src/shell/{properties.rs,sketch.rs}`)**:
   - Registers `.off_tile()`, `#[serde(deny_unknown_fields)]`, zero-path commands `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter` (recorded, undoable), `observe.parameters` (read-only), and `sketch.project_reference`.
   - Adds `inspector:parameters` to the Unified Inspector Dock listing parameters, expressions, and evaluated `f64` values, and displays formula badges beside bound feature parameters.
   - Adds `Radius` and `Project 3D` controls to `sketch:bar` while preserving `112 px` top token sum, `66 px` bottom chrome, and zero pairwise HUD overlap across `1280×720`, `1440×900`, and `3840×2160`.

# Design: Wave 17 Parametric Assembly Mates and Single-Joint DOF Preview

## 1. Document Program Mates & Tree Solver (`crates/cadio-model`)

1. **Mate Vocabulary & Semantic Anchors (`crates/cadio-model/src/commands.rs`, `src/mate.rs`)**:
   - Define `MateKind` enum (`Coincident`, `Concentric`, `Parallel`, `Perpendicular`, `Distance`, `Angle`, `Fastened`, `Revolute`, `Slider`) serialized in `snake_case`.
   - Define `TopologyAnchor` addressing a placed occurrence (`occurrence: String`) and a semantic frame on its definition's evaluated topology (such as face/edge/axis/origin anchor selector + local frame offset/flip), resolving deterministically to an orthonormal frame `(origin, axis, reference)` in the occurrence's local coordinates.
   - Register canonical command names `doc.mate`, `doc.remove_mate`, and `doc.set_mate_value` with `#[serde(deny_unknown_fields)]` parameter structs carrying `id`, `parent`, `child` `TopologyAnchor`s, `kind: MateKind`, and scalar `value: Option<f64>` (distance/angle/DOF offset).

2. **Closed-Form Deterministic Tree Solver (`solve_mate_tree`)**:
   - Model mates as directed parent-to-child edges forming a forest rooted at unmated/ground occurrences.
   - `solve_mate_tree` performs topological traversal from roots to leaves, refusing cycles (`MateError::Cycle`), self-mates, missing occurrences, unresolvable `TopologyAnchor`s, or second-parent tree conflicts (`MateError::MultipleParents`) before mutating placements.
   - For each directed mate `(parent -> child)`, compute the child's world rigid frame in closed form from the parent's solved `OccurrencePlacement`, parent `TopologyAnchor` world frame, child `TopologyAnchor` local frame, `MateKind`, and scalar `value` (converting the resulting rigid transform back to canonical `OccurrencePlacement { x, y, z, spin, tilt, roll }`).
   - Whenever upstream feature dimensions, `Document::parameters`/`bindings`, or parent placements change, re-evaluating the program re-runs `solve_mate_tree` automatically so every downstream child occurrence re-aligns deterministically.

3. **Single-Joint `Revolute` & `Slider` DOF State**:
   - `Revolute` aligns the parent and child anchor frames coaxially and rotates the child about the shared joint axis by `value` (degrees, defaulting to `0.0`).
   - `Slider` aligns the parent and child anchor frames coaxially and translates the child along the shared joint axis by `value` (document length units, defaulting to `0.0`).
   - `doc.set_mate_value { id, value }` updates a mate's scalar value (`Distance`, `Angle`, `Revolute`, `Slider`) and re-solves the subtree deterministically, refusing non-finite values or non-scalar `MateKind`s.

## 2. Design Source Builder, Lifter, and Live DSL Evaluator (`crates/cadio-design`)

1. **`Assembly::mate(...)` Fluent Builder (`crates/cadio-design/src/assembly.rs`)**:
   - Add `Assembly::mate(&mut self / self, id, kind, parent_anchor, child_anchor, value) -> Result<Self, String>` validating mate parameters via `cadio_model::commands` and lowering deterministically to `doc.mate` records in `Assembly::lower()`.
   - Record `SourceLocation` on each `Mate` entry so findings and refusals point to the authoring statement.

2. **`lift_document` Support (`crates/cadio-design/src/lift.rs`)**:
   - Lift `doc.mate` records into `.mate(...)` calls on `Assembly` with typed `MateKind` and `TopologyAnchor` constructors, keeping `LiftedDesign::is_complete() == true` and `unlifted` empty for mated assemblies.
   - Record `LiftedLineLink` and `LiftedLiteralLink` entries for `doc.mate` scalar values (and parameter bindings from `! bind`) so literal scrubbing and click-to-jump remain consistent.

3. **`eval_rust_dsl` Support (`crates/cadio-design/src/eval.rs`)**:
   - Extend the `syn`-based subset evaluator to recognize `.mate(...)` method chains on `Assembly`, `MateKind::*`, and `TopologyAnchor::*` expressions, evaluating scalar expressions (`let` variables, math functions, literals), emitting `doc.mate` records, and classifying mate scalar inputs in `AstBindingMap` (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`).

## 3. Desktop Shell Commands, Inspector Rows, and DOF Preview (`crates/cadio-app`)

1. **Closed-Schema Commands (`crates/cadio-app/src/session/builtin.rs`)**:
   - Register `.off_tile()`, `#[serde(deny_unknown_fields)]`, zero-path commands:
     - `doc.mate` (recorded, undoable)
     - `doc.remove_mate` (recorded, undoable)
     - `doc.set_mate_value` (recorded, undoable)
     - `observe.mates` (read-only observation returning mate IDs, `MateKind`, parent/child occurrence IDs and anchors, solved `value`/DOF kind, and tree parent/root status).
   - Keep `Session` mate state and solver invocation in `crates/cadio-app/src/session/` free of windowing imports (`just ui-layering`) and preserve `the_scoped_commands_are_the_reviewed_ones`.

2. **Browser/Inspector `inspector:mates` & Single-Joint DOF Preview (`crates/cadio-app/src/shell/{browser.rs,properties.rs,canvas.rs}`)**:
   - Render `inspector:mates` rows in Browser/Inspector listing each mate's name, `MateKind`, parent/child anchors, current scalar value, and remove/edit actions within existing scrollable panels (`112 px` top / `66 px` bottom chrome invariant).
   - For `Revolute` (angle) and `Slider` (offset) mates, provide an interactive DOF slider/drag control that evaluates `solve_mate_tree` on a live scratch/preview state while dragging—updating the 3D viewport smoothly without mutating `Session::revision()`, `undo_depth()`, or `is_dirty()`—and commits `doc.set_mate_value` atomically as **1 undo step** on release (or reverts cleanly on `Escape`/cancel).

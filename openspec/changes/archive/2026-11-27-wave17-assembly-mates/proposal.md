# Change: Wave 17 Tree/Sequential Parametric Assembly Mates and Single-Joint DOF Preview

## Why

Cadio assemblies currently place instances with static `doc.occurrence` coordinates (`x, y, z, spin, tilt, roll`) and check static `doc.fit` clearances, leaving two core parametric assembly workflows unsupported:

1. **No parametric face/edge/axis mating or automatic upstream re-alignment**: Changing an upstream part's dimensions or parameters (Wave 15) leaves downstream mated occurrences stationary instead of recomputing child `OccurrencePlacement` transforms from semantic topology frames via a deterministic solver.
2. **No single-joint kinematic DOF preview**: Engineers cannot articulate `Revolute` (angle) or `Slider` (offset) mates interactively in the Browser/Inspector or viewport with live pre-commit preview and atomic 1-step undo.

This change introduces tree/sequential parametric assembly mates (`doc.mate`, `doc.remove_mate`, `doc.set_mate_value`), `TopologyAnchor` semantic frames, a closed-form deterministic `solve_mate_tree` solver in `cadio-model`, fluent `Assembly::mate(...)` / `lift_document` / `eval_rust_dsl` support in `cadio-design`, and `observe.mates` + `inspector:mates` + single-joint DOF preview in `cadio-app`.

## What Changes

- **Document Program (`crates/cadio-model`)**:
  - Add `MateKind` (`coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, `slider`), `TopologyAnchor` semantic frame references, `MateError` (including `MateError::Cycle`), and closed-form deterministic tree solver `solve_mate_tree` computing child `OccurrencePlacement` transforms from parent frames.
  - Add canonical `doc.mate`, `doc.remove_mate`, and `doc.set_mate_value` program records with automatic child re-alignment when upstream dimensions, parameters, or parent placements change, plus single-joint DOF state for `Revolute` and `Slider` mates.
- **Design Source (`crates/cadio-design`)**:
  - Add `Assembly::mate(...)` fluent builder lowering deterministically to `doc.mate` records.
  - Upgrade `lift_document` to emit `.mate(...)` chains with zero unlifted commands while preserving `LiftedLineLink` and `LiftedLiteralLink` provenance.
  - Extend `eval_rust_dsl` to evaluate `.mate(...)` chains in-process and record `AstBindingMap` ownership for mate scalar values.
- **Desktop Shell (`crates/cadio-app`)**:
  - Register closed-schema, `.off_tile()`, zero-path `doc.mate`, `doc.remove_mate`, `doc.set_mate_value`, and read-only `observe.mates` commands.
  - Add `inspector:mates` rows in Browser/Inspector displaying mate relationships, kinds, anchors, and single-joint `Revolute` (angle) / `Slider` (offset) interactive drag/slider preview committing atomically in 1 undo step.

## Impact

- Affected specs: `document-program`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app` (plus kernel/anchor frame extraction if needed in `cadio-kernel`).
- Preserves `docs/architecture.md` crate dependency direction (`cadio-model` pure Rust with zero workspace dependencies; `cadio-app/src/session/` free of windowing dependencies), `the_scoped_commands_are_the_reviewed_ones`, fixed chrome heights (`112 px` top token sum, `66 px` bottom), and byte-identical Schema 2 output for mate-free documents.

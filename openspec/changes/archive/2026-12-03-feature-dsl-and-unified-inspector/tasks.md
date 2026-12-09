# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/feature-dsl-and-unified-inspector/` (`proposal.md`, `design.md`, `tasks.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. Three-Layer Feature DSL and Lifter (`crates/cadio-design`)

- [x] 2.1 Implement L1 ergonomic feature builders on `Part` (`box_`, `cylinder`, `slot`, `revolve`, `fillet`, `fillet_edges`, `shell`, `cut_hole`, `union`, `subtract`, `intersect`, `place_body`, `place_feature`, `hide`, `dimension`) and L2 parametric `Sketch::on(Plane::...)` with `.closed_loop(...)` / `.points(...)`, `.arc(...)`, `.hole(...)`, `.constrain(|c| ...)` (all 9 constraint kinds), and `.extrude(...)` / `.extrude_symmetric(...)` while preserving L3 `.feature(id, Command)` and all existing public APIs.
- [x] 2.2 Upgrade `crates/cadio-design/src/lift.rs` to emit concise L1/L2 Rust DSL without raw JSON DTO boilerplate, coalesce `doc.create_profile` + `doc.set_constraints` into sketch blocks, lift `examples/benchmarks/nema17_bracket.cadio` with `is_complete() == true` (`unlifted.is_empty()`), and emit accurate `LiftedLineLink` and `LiftedLiteralLink` entries including constraint values/coordinates.
- [x] 2.3 Add/update public-interface tests in `crates/cadio-design/tests/` verifying L1/L2/L3 lowering, `nema17_bracket.cadio` complete lifting, literal/line link provenance, and round-trip parity.

## 3. Unified Right Inspector Dock (`crates/cadio-app`)

- [x] 3.1 Register closed-schema `.off_tile()` `ui.right_dock_split` in `crates/cadio-app/src/session/builtin.rs` preserving `ui.source_mode`, `ui.toggle_text`, and `the_scoped_commands_are_the_reviewed_ones`.
- [x] 3.2 Merge `Properties` and `Source` (`text:pane`) into the Unified Right Inspector Dock in `crates/cadio-app/src/shell/{mod.rs,panes.rs,properties.rs}` with segmented `[ Inspector | Rust DSL | Program ]` tabs (`inspector:tab:inspector`, `source:mode:rust`, `source:mode:program`), `Copy` (`source:copy_rust`), `Split` (`inspector:split`), persistent collapsible `Metrics` strip (`inspector:metrics`, `inspector:metrics_toggle`), and preserved refusal/task card, `split:properties`, and chrome height invariants.
- [x] 3.3 Add `crates/cadio-app/tests/unified_inspector_dock.rs` and verify existing shell/workbench test suites remain green.

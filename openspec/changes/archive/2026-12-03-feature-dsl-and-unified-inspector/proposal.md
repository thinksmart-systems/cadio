# Change: Three-Layer Ergonomic Feature DSL and Unified Right Inspector Dock

## Why

Building on `openspec/changes/upgrade-rust-dsl-workbench/`, two gaps remain between Cadio's Document Program, typed Rust Design Source, and Desktop Shell:

1. **Verbose L3-only lifting in `cadio-design`**: `lift_document` currently emits raw command DTO structs (`Command::CreateProfile(CreateProfileParams { ... arcs: Vec::new(), ... })` and `.expect("valid unique feature id")` on every line) and leaves shell-level feature commands (`doc.create_cylinder`, `doc.create_slot`, `doc.revolve`, `doc.cut_hole`, `doc.place`, `doc.set_hidden`, `doc.set_constraints`) unlifted (`// unlifted: ...`) on real benchmarks such as `examples/benchmarks/nema17_bracket.cadio`.
2. **Duplicated right-hand panels in `cadio-app`**: Opening `Source` (`text:pane`, `400 px`) alongside `Properties` (`~260 px`) places two separate panels beside the 3D viewport, shrinking viewport width and separating document metrics from code inspection.

## What Changes

- **Three-layer Rust DSL (`crates/cadio-design`)**:
  - **L1 ergonomic feature builders** on `Part` (`box_`, `cylinder`, `slot`, `revolve`, `fillet`, `fillet_edges`, `shell`, `cut_hole`, `union`, `subtract`, `intersect`, `place_body`, `place_feature`, `hide`, `dimension`) with deterministic lowering and preserved `Part::new`, `Part::feature`, `Part::body`, `Part::placement`, `Part::rule`, `body_command`, `Profile<Open>`, `Assembly`, and `Rule` APIs.
  - **L2 parametric `Sketch` builder** (`Sketch::on(Plane::...)` / `Sketch::xy()`, `.named(...)`, `.at(...)`, `.closed_loop(...)` / `.points(...)`, `.arc(...)`, `.hole(...)`, `.constrain(|c| ...)` covering all 9 constraint kinds: `fixed`, `horizontal`, `vertical`, `distance`, `parallel`, `perpendicular`, `equal`, `concentric`, `tangent`, and `.extrude(...)` / `.extrude_symmetric(...)`) lowering deterministically to `doc.create_profile` + `doc.set_constraints`.
  - **L3 escape hatch**: `.feature(id, Command)` preserved for full raw command coverage.
  - **Upgraded `lift_document(&Document) -> LiftedDesign`**: emits clean L1/L2 Rust DSL without raw JSON DTO boilerplate, pairs `doc.create_profile` + matching `doc.set_constraints` into cohesive sketch blocks, lifts `examples/benchmarks/nema17_bracket.cadio` completely (`is_complete() == true`, `unlifted.is_empty()`), and maintains accurate `LiftedLineLink` and `LiftedLiteralLink` mappings for every numeric parameter including constraint values and coordinates.
- **Unified Right Inspector Dock (`crates/cadio-app`)**:
  - Merges `Properties` and `Source` (`text:pane`) into one right dock (`panel:properties` / `split:properties`) by default (`right_dock_split == false`), freeing horizontal 3D viewport width when switching between Inspector and code.
  - Adds segmented header tabs `[ Inspector | Rust DSL | Program ]` (`inspector:tab:inspector`, `source:mode:rust`, `source:mode:program`), `Copy` (`source:copy_rust` in Rust mode) with completeness/status chip, and `Split` toggle (`inspector:split` via closed-schema `.off_tile()` `ui.right_dock_split`).
  - Adds a persistent collapsible read-only `Metrics` strip (`inspector:metrics`, `inspector:metrics_toggle`) displaying `Bodies`, `Faces`, `Edges`, `Volume`, and `Area` across all three tabs without duplicating parameter sliders in code tabs.
  - Preserves `text:pane`, `ui.toggle_text`, `split:properties`, active `outcome:refusal_card` / `panel:refusal`, and active `task:input:*` / `task:commit` contracts while allowing side-by-side `Inspector` + `Source` on demand via `Split`.

## Impact

- Affected crates: `crates/cadio-design`, `crates/cadio-app`.
- Core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`), `theme.rs`, `icons.rs`, `the_scoped_commands_are_the_reviewed_ones`, and fixed chrome heights (`112 px` top token sum, `66 px` bottom) remain unchanged.

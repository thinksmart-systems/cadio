# Design: Three-Layer Feature DSL and Unified Right Inspector Dock

## Three-Layer Rust DSL (`crates/cadio-design`)

1. **Layer 1 (Ergonomic Feature Builders on `Part`)**:
   - Chainable builders for `box_`, `cylinder`, `slot`, `revolve`, `fillet`, `fillet_edges`, `shell`, `cut_hole`, `union`, `subtract`, `intersect`, `place_body`, `place_feature`, `hide`, and `dimension` attach typed features without `.expect(...)` or raw parameter struct boilerplate on every statement.
   - Deterministic ID assignment and explicit-ID variants lower identically to `# cadio-document 2` records while preserving `Part::new`, `Part::feature`, `Part::body`, `Part::placement`, `Part::rule`, `cadio_design::body_command`, `Profile<Open>`, `Assembly`, and `Rule` backwards compatibility.
   - `crates/cadio-design/src/source.rs` (`locate_statements`) continues resolving feature statements cleanly across the generated Rust source.
2. **Layer 2 (Parametric `Sketch` Builder)**:
   - `Sketch::on(Plane::...)` (covering `XY`, `XZ`, `YZ`) with `.named(...)`, `.at(...)`, `.closed_loop(...)` / `.points(...)`, `.arc(...)`, `.hole(...)`, `.constrain(|c| ...)` (covering all 9 constraint kinds: `fixed`, `horizontal`, `vertical`, `distance`, `parallel`, `perpendicular`, `equal`, `concentric`, `tangent`), and `.extrude(...)` / `.extrude_symmetric(...)`.
   - When attached to a `Part`, a constrained `Sketch` lowers deterministically to `doc.create_profile` followed by `doc.set_constraints` referencing the created feature ID, preserving 1:1 replay parity with the Document Program.
3. **Layer 3 (Raw Command Escape Hatch)**:
   - `Part::feature(id, Command)` remains available alongside L1 and L2 builders so arbitrary `Command` variants compose seamlessly in the same part.

## Upgraded Lifter (`crates/cadio-design/src/lift.rs`)

- `lift_document(&Document) -> LiftedDesign` emits L1 and L2 DSL calls instead of verbose `Command::CreateProfile(CreateProfileParams { ... })` DTO literals, eliminating `Vec::new()`, `None`, and `.expect(...)` noise for lifted features.
- Adjacent or matching `doc.create_profile` and `doc.set_constraints` records targeting the same feature ID are paired into one cohesive `Sketch::on(...)` + `.constrain(|c| ...)` block.
- Lifting covers `doc.create_body`, `doc.create_profile`, `doc.set_constraints`, `doc.fillet`, `doc.shell`, `doc.boolean`, `doc.dimension`, `doc.create_cylinder`, `doc.create_slot`, `doc.revolve`, `doc.cut_hole`, `doc.place`, `doc.set_hidden`, `doc.occurrence`, and `doc.fit`, lifting `examples/benchmarks/nema17_bracket.cadio` completely (`is_complete() == true`, `unlifted.is_empty()`).
- Every emitted numeric parameter (including geometry dimensions, placement coordinates/rotations, and sketch constraint coordinates/values such as `fixed` `x`/`y` and `distance` `value`) records accurate `LiftedLiteralLink` byte spans (`record_index`, `json_key`) and `LiftedLineLink` entity mappings (`record_index`, `record_id`, `entity_ids`).

## Unified Right Inspector Dock (`crates/cadio-app`)

1. **Commands (`crates/cadio-app/src/session/builtin.rs`)**:
   - Registers closed-schema, `.off_tile()`, `#[serde(deny_unknown_fields)]`, path-free `ui.right_dock_split` toggling or setting `right_dock_split: bool` while preserving `ui.source_mode` (`program` | `rust`), `ui.toggle_text`, and `the_scoped_commands_are_the_reviewed_ones`.
2. **Unified vs. Split Layout (`crates/cadio-app/src/shell/{mod.rs,panes.rs,properties.rs}`)**:
   - `Shell` tracks `right_dock_split: bool` (default `false`) and `metrics_collapsed: bool` (default `false`).
   - When `right_dock_split == false` (default), `Shell` renders one right dock (`panel:properties`, resized via `split:properties`) containing:
     - **Segmented header bar**: `Inspector` (`inspector:tab:inspector`), `Rust DSL` (`source:mode:rust`), and `Program` (`source:mode:program`), plus right-side completeness/status chip and `Copy` (`source:copy_rust` when in Rust DSL) and `Split` (`inspector:split`).
     - **Persistent collapsible `Metrics` strip** (`inspector:metrics`, toggle `inspector:metrics_toggle`): renders read-only `Bodies`, `Faces`, `Edges`, `Volume`, and `Area` across all three tabs and updates live during `ui.source_scrub` previews without duplicating parameter sliders inside code tabs.
     - **Tab body**: renders the `Properties` inspector controls (`param:*`, Transform, Add body) when `Inspector` is active (`!text_open`), or embeds `text:pane` (`flex_1().min_h_0()` clamped inside viewport bounds so `source:preview_status` remains visible) when `Rust DSL` or `Program` is active (`text_open`). Active `outcome:refusal_card` / `panel:refusal` and active `task:input:*` / `task:commit` remain visible and operational regardless of tab.
   - When `right_dock_split == true`, `Shell` renders `text:pane` beside the 3D viewport (when `text_open`) and `panel:properties` on the right (`split:properties`), and merges back when `Split` is toggled off.
   - Fixed shell chrome heights (`112 px` top token sum, `66 px` bottom) remain invariant.

## ADDED Requirements

### Requirement: Three-layer Rust design DSL with L1 builders, L2 Sketch, and L3 escape hatch

`cadio-design` SHALL expose L1 ergonomic `Part` builders (`box_`, `cylinder`, `slot`, `revolve`, `fillet`/`fillet_edges`, `shell`, `cut_hole`, `union`/`subtract`/`intersect`, `place_body`/`place_feature`, `hide`, `dimension`), L2 parametric `Sketch::on(Plane::...)` with constraints and extrusions, and L3 `.feature(id, Command)` while preserving all existing public APIs.

#### Scenario: Author and lower L1 feature builders without DTO boilerplate

- **WHEN** a part uses L1 builders (`box_`, `cylinder`, `slot`, `revolve`, `fillet`, `fillet_edges`, `shell`, `cut_hole`, `union`, `subtract`, `intersect`, `place_body`, `place_feature`, `hide`, `dimension`)
- **THEN** statements chain cleanly without raw `CreateBodyParams` / `CreateProfileParams` structs or per-feature `.expect(...)` calls
- **AND** existing APIs (`Part::new`, `Part::feature`, `Part::body`, `Part::placement`, `Part::rule`, `body_command`, `Profile<Open>`, `Assembly`, `Rule`) remain intact and lowering produces deterministic Document Program records

#### Scenario: Author a parametric L2 Sketch with all nine constraint kinds and extrude it

- **WHEN** a part attaches `Sketch::on(Plane::...)` with `.closed_loop(...)` or `.points(...)`, optional `.arc(...)` and `.hole(...)`, `.constrain(|c| ...)` covering `fixed`, `horizontal`, `vertical`, `distance`, `parallel`, `perpendicular`, `equal`, `concentric`, and `tangent`, and `.extrude(...)` or `.extrude_symmetric(...)`
- **THEN** lowering emits the corresponding `doc.create_profile` record followed by a `doc.set_constraints` record targeting that profile's feature identity
- **AND** all nine constraint kinds serialize in the canonical `doc.set_constraints` schema

#### Scenario: Compose L3 raw Command features alongside L1 and L2 builders

- **WHEN** a `Part` mixes L1 feature builders, L2 `Sketch` extrusions, and `.feature(id, Command)` escape-hatch statements
- **THEN** all statements preserve unique feature identities, source locations, and deterministic lowering order

### Requirement: Concise L1/L2 lifting, sketch-constraint pairing, and complete benchmark coverage

`lift_document(&Document) -> LiftedDesign` SHALL emit concise L1/L2 Rust DSL without raw JSON DTO boilerplate, SHALL pair `doc.create_profile` and matching `doc.set_constraints` into cohesive `Sketch` blocks, SHALL lift `nema17_bracket.cadio` completely (`is_complete() == true`, `unlifted.is_empty()`), and SHALL preserve accurate `LiftedLineLink` and `LiftedLiteralLink` mappings for all numeric parameters.

#### Scenario: Lift a document cleanly without raw DTO boilerplate

- **WHEN** `lift_document` lifts a document containing boxes, cylinders, slots, revolves, fillets, shells, booleans, hole cuts, placements, visibility toggles, and dimensions
- **THEN** the generated `source` emits L1 builder calls without raw `Command::CreateProfile(CreateProfileParams { ... })`, `Vec::new()`, `None`, or `.expect(...)` boilerplate
- **AND** every lifted feature line emits accurate `LiftedLineLink` entity mappings and `LiftedLiteralLink` parameter spans

#### Scenario: Pair doc.create_profile and doc.set_constraints into a single Sketch block

- **WHEN** `lift_document` encounters a `doc.create_profile` record paired with a `doc.set_constraints` record targeting the created feature identity
- **THEN** the lifter emits one cohesive `Sketch::on(...)` chain with `.constrain(|c| ...)` instead of an unlifted comment or separate raw DTO records
- **AND** every numeric constraint scalar and coordinate (such as `distance` `value` and `fixed` `x`/`y`) carries a valid `LiftedLiteralLink` pointing to its owning `doc.set_constraints` record and parameter key

#### Scenario: Lift nema17_bracket benchmark completely

- **WHEN** `lift_document` is called on `examples/benchmarks/nema17_bracket.cadio`
- **THEN** `lifted.is_complete()` is `true` and `lifted.unlifted` is empty
- **AND** every numeric dimension, fillet radius, hole radius, placement transform, occurrence coordinate, and sketch constraint scalar is linked in `lifted.literal_links` and `lifted.line_links`

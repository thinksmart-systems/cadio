## ADDED Requirements

### Requirement: First-class open-source `.rs` DSL custom feature packages share unified persistence and replay

`cadio-app` SHALL support registering and evaluating readable, zero-compile `.rs` DSL custom feature packages declaring metadata and typed parameter schemas (`id`, `label`, `kind` in `length`/`angle`/`count`/`bool`, `min`, `max`, `default`, `unit`) evaluated via `cadio-design::eval_rust_dsl`, exposing their inspectable source text in `doc.list_custom_features` and lowering outputs into canonical `+` records paired with `! custom_feature <id> <json>` under `# cadio-document 2`.

#### Scenario: Bundled and custom `.rs` DSL packages apply, edit, persist, and replay portably

- **WHEN** the bundled `cadio.dsl/mounting_gusset` package or a dynamically registered `.rs` package (`doc.register_custom_feature`) is applied, edited via `doc.edit_custom_feature`, undone/redone, saved to `# cadio-document 2`, and replayed in a fresh session without the package loaded
- **THEN** repeated evaluations produce deterministic lowered `+` records, verified closed-form B-Rep volumes, and canonical `! custom_feature` metadata
- **AND** `doc.undo`/`doc.redo` revert and reapply edits atomically while portable replay reproduces exact geometry without requiring the authoring `.rs` package

### Requirement: Optional zero-import `.wasm` compute backend enforces strict sandbox isolation

`cadio-app` SHALL provide an optional pure-Rust `.wasm` compute backend (`wasmi`, confined strictly to `cadio-app` and excluded from all core crates) implementing zero-import ABI `cadio_cf_v1` sharing the unified `CustomFeatureSchema` contract, enforcing zero host imports, fuel caps, linear-memory caps, cooperative timeouts, output-size bounds, and closed-schema geometry recipe validation through `cadio-kernel`.

#### Scenario: Sandbox violations and malformed outputs refuse explicitly with zero partial mutation

- **WHEN** a `.wasm` compute module declares any host import, exhausts its fuel cap, exceeds its linear-memory limit, exceeds its execution timeout, reports an unsupported ABI version, returns malformed or out-of-bounds JSON/recipe output, or emits geometry refused by `cadio-kernel`
- **THEN** registration or execution returns an explicit typed refusal naming the violation cause
- **AND** the active document's features, program records, revision, and undo/redo history remain completely unchanged

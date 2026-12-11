# Design: Bidirectional Rust DSL Projection and Source Workbench

## Ownership & Architecture

- **`crates/cadio-design/src/lift.rs`** owns lifting `cadio_model::Document` into `cadio-design` Rust DSL source, project manifests (`Cadio.toml`), builder binary (`src/bin/design.rs`), line-to-entity provenance links, numeric literal links, and explicit `UnliftedRecord` reporting.
- **`crates/cadio-app/src/shell/panes.rs`** owns presenting the `Source` pane (`text:pane`) in either `Program` (default `.cadio`) or `Rust DSL` mode without breaking existing Wave 11 / Wave 13 workflows.

## Lifting Rules & Honesty

1. Supported typed `cadio-design` records (`doc.create_body`, `doc.create_profile`, `doc.boolean`, `doc.fillet`, `doc.dimension`, `doc.shell`) emit `Part::new(...)` chains grouped by qualified `<part>/<feature>` prefix or sanitized document default part function for flat IDs.
2. Assembly records (`doc.occurrence`, `doc.fit`) emit `Assembly::new("assembly")` calls (`place` with `Placement::at(...)` + optional `.turned`/`.tilted`/`.rolled` and `fit(...)`).
3. Shell-only commands (`doc.create_cylinder`, `doc.revolve`, `doc.cut_hole`, `doc.union_rod`, `doc.place`, `doc.set_constraints`, etc.) emit `UnliftedRecord` entries plus inline `// unlifted: <id> <command> <params>` comments carrying `LiftedLineLink` entity mappings so they are never silently dropped.

## Live Scrubbing, Picker & CLI

- Scrubbing `source:rust:literal:{line}:{nth}` maps `LiftedLiteralLink` (`record_index`, `json_key`) to the corresponding `SourceLiteralToken` in `text_buffer` and delegates to `TaskPreviewCache` (`Escape` revert, 1-step commit that immediately re-lifts the Rust DSL view). When a `Cadio.toml` project is open, `Rust DSL` mode renders its live `src/lib.rs` with `design.edit`.
- `ui.picker` offers `Choice::DesignProject(dir)` (`design.open`) whenever the query names `Cadio.toml` or a directory containing `Cadio.toml`.
- `cadio init [name] --from <document.cadio>` lifts `<document.cadio>` via `lift_document` and calls `write_project`.

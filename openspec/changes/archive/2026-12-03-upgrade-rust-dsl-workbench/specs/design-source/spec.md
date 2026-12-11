## ADDED Requirements

### Requirement: A document program lifts to typed Rust design source with explicit unlifted reporting

`cadio-design` SHALL expose `lift_document`, projecting any `Document` into typed `cadio-design` Rust source, `Cadio.toml`, `src/bin/design.rs`, line links, and literal links. Records in the `cadio-design` vocabulary SHALL emit statements parseable by `locate_statements`, and unsupported shell records SHALL be reported in `unlifted` and annotated inline rather than dropped.

#### Scenario: Lift a supported document into complete Rust design source

- **WHEN** `lift_document` is called on a document containing `doc.create_body`, `doc.fillet`, `doc.shell`, `doc.occurrence`, and `doc.fit`
- **THEN** `is_complete()` is `true` and `unlifted` is empty
- **AND** `locate_statements` discovers the emitted feature statements in the generated Rust source
- **AND** `write_project` writes `Cadio.toml`, `Cargo.toml`, `src/lib.rs`, and `src/bin/design.rs` without overwriting an existing `Cadio.toml`

#### Scenario: Lift a document containing shell-only records honestly

- **WHEN** `lift_document` is called on a document containing `doc.set_constraints` or `doc.cut_hole`
- **THEN** `is_complete()` is `false` and `unlifted` lists each unlifted record id and command name
- **AND** the generated Rust source retains supported features and annotates each unlifted record inline

#### Scenario: Scaffold a Rust design project from a saved document program via CLI

- **WHEN** `cadio init <dir> --from <part.cadio>` runs on a valid `.cadio` file
- **THEN** it creates `<dir>/Cadio.toml`, `<dir>/Cargo.toml`, `<dir>/src/lib.rs`, and `<dir>/src/bin/design.rs` from `lift_document`

## ADDED Requirements

### Requirement: Closed-schema doc.apply_rust_dsl and observe.ast_ownership commands

The registry SHALL expose `.off_tile()`, `#[serde(deny_unknown_fields)]`, zero-path commands `doc.apply_rust_dsl` (evaluating Rust DSL via `eval_rust_dsl`, replaying into `Session` in one atomic undo step, and preserving the user-authored Rust buffer and `AstBindingMap` across undo/redo) and read-only `observe.ast_ownership` returning ownership classifications and defining locations.

#### Scenario: Apply Rust DSL atomically in one undo step while preserving source buffer and ownership

- **WHEN** `doc.apply_rust_dsl { "source": ... }` executes valid Rust DSL and is followed by `observe.ast_ownership {}`, `doc.undo`, and `doc.redo`
- **THEN** geometry updates atomically in one undo step, `observe.ast_ownership` reports each parameter's classification and defining line, and `doc.undo` / `doc.redo` restore both prior geometry and the associated Rust buffer and `AstBindingMap`
- **AND** both commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields without modifying `the_scoped_commands_are_the_reviewed_ones`

#### Scenario: Refuse invalid Rust DSL without mutating Session geometry or undo history

- **WHEN** `doc.apply_rust_dsl` receives a Rust syntax error, unsupported DSL construct, or kernel-refused operation
- **THEN** it returns a structured error naming the diagnostic location and leaves existing 3D geometry, `Session::revision()`, `undo_depth()`, `is_dirty()`, and prior Rust buffer untouched

### Requirement: In-pane Rust DSL live editor with Apply and non-clobbering diagnostics

The Rust DSL view in `text:pane` SHALL provide an editable `source:rust:edit` buffer with Apply and `Ctrl+Enter` hot-reload via `doc.apply_rust_dsl`, surfacing inline parse/eval diagnostics with line/column locations on error without clobbering the active 3D geometry, `Session` revision, or undo history.

#### Scenario: Edit Rust DSL in-pane and hot-reload or surface inline diagnostics safely

- **WHEN** a user edits `source:rust:edit` in the `Rust DSL` tab and triggers Apply or `Ctrl+Enter`
- **THEN** valid edits invoke `doc.apply_rust_dsl` to update 3D geometry live in one undo step
- **AND** invalid edits keep the user's buffer open with an inline line/column diagnostic while preserving the previously valid 3D viewport geometry and `112 px` / `66 px` shell chrome

### Requirement: Strict AST ownership badges and click-to-jump across Inspector and Rust DSL tabs

Inspector parameter rows and Rust DSL source views SHALL surface read-only locked badges (`= <expr>` for `FormulaLocked` and `loop L<line>` for `LoopLocked`) enforcing Strict AST Ownership write-back rules, and clicking a locked badge or `SingleVar` binding SHALL jump to and highlight its defining line across Inspector and Rust DSL tabs.

#### Scenario: Display read-only formula and loop badges and jump to defining line on click

- **WHEN** a document evaluated via `doc.apply_rust_dsl` contains `DirectLiteral`, `SingleVar`, `FormulaLocked`, and `LoopLocked` inputs across `Inspector` and `Rust DSL` tabs
- **THEN** `FormulaLocked` inputs render read-only `= <expr>` badges and `LoopLocked` inputs render read-only `loop L<line>` badges that refuse direct scrub/edit write-back
- **AND** clicking a locked badge or `SingleVar` binding jumps to and highlights the defining `source:rust:line:{line}` in the `Rust DSL` tab while preserving `112 px` top / `66 px` bottom chrome

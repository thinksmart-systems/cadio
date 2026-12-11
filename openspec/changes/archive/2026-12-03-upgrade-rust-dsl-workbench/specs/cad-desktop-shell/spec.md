## ADDED Requirements

### Requirement: Source pane dual-mode Rust DSL preview, bidirectional highlight, and live literal scrubbing

`text:pane` SHALL default to `Program` mode and provide `source:mode:program`, `source:mode:rust`, and `ui.source_mode` to switch to live `Rust DSL` view without altering fixed chrome heights or path-scoped commands. `Rust DSL` mode SHALL show the active `src/lib.rs` or lifted `cadio-design` source, completeness badge, `source:copy_rust`, bidirectional `source:rust:line:{n}` linking, and live `source:rust:literal:{line}:{nth}` scrubbing.

#### Scenario: Switch Source pane to Rust DSL and bidirectionally link with the 3D viewport

- **WHEN** a user or agent invokes `ui.source_mode { "mode": "rust" }` on a document with geometry
- **THEN** `text:pane` renders the lifted `cadio-design` Rust DSL lines (`source:rust:line:{n}`)
- **AND** selecting a 3D feature highlights its corresponding Rust DSL lines while hovering a Rust DSL line preselects that 3D entity without mutating `Session`

#### Scenario: Scrub a numeric literal in Rust DSL mode

- **WHEN** a user scrubs a mapped numeric literal (`source:rust:literal:{line}:{nth}`) in `Rust DSL` mode
- **THEN** the 3D preview updates live without mutating `Session` until committed
- **AND** committing updates the underlying `.cadio` document in 1 undo step and re-lifts the Rust DSL view immediately

### Requirement: File picker opens Rust design project directories

The shell file picker (`ui.picker`) SHALL detect typed paths pointing to a `Cadio.toml` file or a directory containing `Cadio.toml` and SHALL offer a `DESIGN PROJECT` choice invoking `design.open`.

#### Scenario: Type a Rust design project path in the file picker

- **WHEN** a user types a directory path containing `Cadio.toml` into `ui.picker`
- **THEN** the picker presents a `DESIGN PROJECT` entry that invokes `design.open` for that directory

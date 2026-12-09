# Change: Upgrade Rust DSL Bidirectional Transpilation and Workbench

## Why

Cadio maintains both `# cadio-document 2` Document Programs and typed `cadio-design` Rust DSL projects (`Cadio.toml` + `src/lib.rs`), yet lowering is one-way (`Rust DSL -> .cadio`) and `Source` (`text:pane`) only shows `.cadio` text for GUI/document models. Users cannot inspect or scrub lifted Rust DSL inside the desktop shell, scaffold a Rust project from `.cadio`, or open `Cadio.toml` directories from `ui.picker`.

## What Changes

- Add `crates/cadio-design/src/lift.rs` (`lift_document`, `LiftedDesign`, `LiftedLineLink`, `LiftedLiteralLink`, `UnliftedRecord`, `LiftedDesign::write_project`) projecting `Document` into `cadio-design` Rust DSL while explicitly reporting shell-only unlifted records.
- Extend `cadio init [name] [--from <document.cadio>]` in `crates/cadio-app/src/main.rs`.
- Register closed-schema, path-free `observe.rust_dsl` and `ui.source_mode` commands in `crates/cadio-app/src/session/builtin.rs`.
- Upgrade `text_pane` in `crates/cadio-app/src/shell/panes.rs` & `shell/mod.rs` with `Program` / `Rust DSL` mode switching, `Copy`, completeness badge, bidirectional highlight/hover, and live numeric literal scrubbing.
- Extend `ui.picker` in `crates/cadio-app/src/shell/overlays.rs` to detect `Cadio.toml` paths/directories and launch `design.open`.

## Impact

- Affected crates: `crates/cadio-design`, `crates/cadio-app`.
- Core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`), `the_scoped_commands_are_the_reviewed_ones`, and fixed chrome heights remain untouched.

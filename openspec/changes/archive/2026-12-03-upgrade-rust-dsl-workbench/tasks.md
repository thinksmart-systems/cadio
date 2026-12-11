# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/upgrade-rust-dsl-workbench/` (`proposal.md`, `design.md`, `tasks.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. `cadio-design` Lifter (`crates/cadio-design`)

- [x] 2.1 Write failing public-interface tests in `crates/cadio-design/tests/lift.rs` covering lifting of `CreateBody`, `CreateProfile`, `Boolean`, `Fillet`, `Dimension`, `Shell`, `Occurrence`, `Fit`, `locate_statements`, line/literal links, `UnliftedRecord` reporting, and `write_project`.
- [x] 2.2 Implement `crates/cadio-design/src/lift.rs` and re-export from `crates/cadio-design/src/lib.rs`.

## 3. CLI & Session Commands (`crates/cadio-app`)

- [x] 3.1 Extend `cadio init [name] [--from <document.cadio>]` in `crates/cadio-app/src/main.rs`.
- [x] 3.2 Register closed-schema, path-free `observe.rust_dsl` and `ui.source_mode` commands in `crates/cadio-app/src/session/builtin.rs` while keeping `the_scoped_commands_are_the_reviewed_ones` unchanged.

## 4. Shell `Source` Dual-Mode & Picker (`crates/cadio-app/src/shell`)

- [x] 4.1 Upgrade `text_pane` (`crates/cadio-app/src/shell/panes.rs`) and `Shell` (`crates/cadio-app/src/shell/mod.rs`) with `source:mode:program`, `source:mode:rust`, `source:copy_rust`, completeness badge, bidirectional `source:rust:line:{n}` links, and live `source:rust:literal:{line}:{nth}` scrubbing.
- [x] 4.2 Extend `ui.picker` in `crates/cadio-app/src/shell/overlays.rs` to detect `Cadio.toml` files/directories and launch `design.open`.
- [x] 4.3 Add public-interface integration tests in `crates/cadio-app/tests/rust_dsl_workbench.rs` and verify static gates, `clippy -D warnings`, and affected test suites.

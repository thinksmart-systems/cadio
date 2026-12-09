# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave19-interactive-last-mile/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cad-desktop-shell/spec.md`, `specs/design-source/spec.md`) and validate with `just spec-check`.

## 2. Rust DSL Tokenizer (`crates/cadio-design`)

- [x] 2.1 Implement deterministic pure-Rust DSL tokenizer and highlight categories (`Keyword`, `TypeOrBuilder`, `Number`, `String`, `Comment`, `Operator`, `Identifier`, `Whitespace`) in `crates/cadio-design` preserving `AstBindingMap` literal/lock byte spans and Strict AST Ownership.
- [x] 2.2 Add public-interface tests in `crates/cadio-design/tests/` verifying contiguous span coverage, L1/L2/L3 token classification, comments/strings/numeric literals, and preservation of `AstBindingMap` / `rewrite_ast_binding`.

## 3. 3D Pick-to-Mate (`crates/cadio-app`)

- [x] 3.1 Implement `derive_topology_anchor` for B-Rep planar and cylindrical faces (with explicit refusals for unsupported/missing faces) and register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.mate_from_picks`.
- [x] 3.2 Implement `ui.mate_wizard` (2-pick interactive mode) and `inspector:mate_wizard` kind selector card in Properties/Inspector with clean `Escape`/cancel cleanup.
- [x] 3.3 Add public-interface tests in `crates/cadio-app/tests/` covering `derive_topology_anchor`, `doc.mate_from_picks`, `ui.mate_wizard`, 1-step undo/redo, and `the_scoped_commands_are_the_reviewed_ones`.

## 4. Sketch Toolbar Completion (`crates/cadio-app`)

- [x] 4.1 Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `sketch.trim`, `sketch.mirror`, and `sketch.project_picked` commands and wire `Trim` (`sketch:tool:trim`), `Mirror` (`sketch:tool:mirror`), and `Proj` (`sketch:project_pick`) controls onto `sketch:bar`.
- [x] 4.2 Support `=<expr>` formula strings (`=plate_w / 2`) in sketch dimension/radius inputs resolving via `evaluated_parameters` and recording `! bind` upon `sketch.close` in one undoable step.
- [x] 4.3 Add public-interface tests in `crates/cadio-app/tests/` covering `sketch.trim`, `sketch.mirror`, `sketch.project_picked`, formula `! bind` persistence, and `1280×720` / `3840×2160` zero HUD overlap + `112 px` / `66 px` fixed chrome.

## 5. Multi-Line Syntax-Highlighted Rust DSL Editor (`crates/cadio-app`)

- [x] 5.1 Upgrade `source:rust:edit` with UTF-8 safe `rust_cursor` + `rust_anchor` range selection, keyboard navigation (`Arrow*`, `Home/End`, `Shift+Arrow/Home/End`), `Backspace/Delete`, auto-indent `Enter`, `Tab` (4 spaces), `Ctrl+A/C/X/V`, `Ctrl+Enter` apply + hot reload, and click-to-position cursor.
- [x] 5.2 Render syntax-highlighted Rust DSL spans strictly via `Tokens` (zero hardcoded colors) while preserving `source:rust:*` literal/lock badges and Strict AST Ownership.
- [x] 5.3 Add public-interface tests in `crates/cadio-app/tests/` covering cursor/selection edits, clipboard/indent shortcuts, click-to-position, `Ctrl+Enter` hot reload, token colors, and AST lock badges.

## 6. Verification

- [x] 6.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and affected crate tests.

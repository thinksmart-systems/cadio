# Change: Wave 19 Interactive Last-Mile (3D Pick-to-Mate, Multi-Line Rust DSL Editor, and Sketch Toolbar Completion)

## Why

Waves 15–17 delivered the parametric engine (`doc.set_parameter`, `doc.bind_parameter`), the pure-Rust `cadio-design` L1/L2/L3 DSL evaluator with Strict AST Ownership (`doc.apply_rust_dsl`, `source:rust`), and parametric assembly mates (`doc.mate`, `solve_mate_tree`, `inspector:mates`). Three interactive last-mile gaps prevent engineers from driving those capabilities smoothly in the desktop shell:

1. **Manual assembly mate authoring**: Creating a mate currently requires raw `TopologyAnchor` origin/normal/ref-axis coordinates instead of picking two B-Rep faces directly in the 3D viewport (`derive_topology_anchor`, `doc.mate_from_picks`, and `ui.mate_wizard` / `inspector:mate_wizard`).
2. **Incomplete sketch toolbar & parametric sketch inputs**: Pure-Rust trim/mirror/projection helpers exist in `crates/cadio-app/`, but the sketch command surface and `sketch:bar` lack `sketch.trim`, `sketch.mirror`, `sketch.project_picked`, and `=expr` formula strings (`=plate_w / 2`) resolved via `evaluated_parameters` and persisted with `! bind`.
3. **Append-only Rust DSL text editing**: `source:rust:edit` currently appends/pops from the end of the buffer without cursor navigation, range selection, auto-indent, clipboard ops, click-to-position, or theme-tokenized syntax highlighting.

## What Changes

- **3D Pick-to-Mate (`crates/cadio-app`)**:
  - Add `derive_topology_anchor` extracting `TopologyAnchor` directly from B-Rep planar and cylindrical faces (refusing unsupported or missing faces clearly).
  - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `doc.mate_from_picks` (`{ id, parent_entity, parent_face, child_entity, child_face, kind }`) and `ui.mate_wizard` (2-pick interactive mode + `inspector:mate_wizard` kind selector card).
- **Sketch Toolbar Completion (`crates/cadio-app`)**:
  - Register path-free `.off_tile()` `#[serde(deny_unknown_fields)]` `sketch.trim`, `sketch.mirror`, and `sketch.project_picked` (projecting a picked 3D feature face/edge onto the active sketch plane).
  - Support `=<expr>` formula strings (such as `=plate_w / 2`) in sketch dimension/radius inputs resolving via `evaluated_parameters` and recording `! bind` on commit.
  - Add `Trim` (`sketch:tool:trim`), `Mirror` (`sketch:tool:mirror`), and `Proj` (`sketch:project_pick`) controls on `sketch:bar` preserving `1280×720` / `3840×2160` zero HUD overlap and `112 px` / `66 px` fixed chrome.
- **Multi-Line Syntax-Highlighted Rust DSL Editor (`crates/cadio-design`, `crates/cadio-app`)**:
  - Add a deterministic Rust DSL tokenizer and syntax-highlight category model in `cadio-design` for L1/L2/L3 source spans without weakening Strict AST Ownership or literal/lock spans.
  - Upgrade `source:rust:edit` with `rust_cursor` + `rust_anchor` range selection, keyboard navigation (`ArrowLeft/Right/Up/Down`, `Home/End`, `Shift+Arrow/Home/End`), `Backspace/Delete`, auto-indent `Enter`, `Tab` (4 spaces), `Ctrl+A/C/X/V`, `Ctrl+Enter` apply + hot reload, click-to-position cursor, and `Tokens`-only syntax highlighting preserving `source:rust:*` literal/lock badges.

## Impact

- Affected specs: `cad-desktop-shell`, `design-source`.
- Affected crates: `cadio-design`, `cadio-app`.
- Preserves `docs/architecture.md` dependency direction, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `the_scoped_commands_are_the_reviewed_ones`, and fixed chrome heights (`112 px` top token sum, `66 px` bottom).

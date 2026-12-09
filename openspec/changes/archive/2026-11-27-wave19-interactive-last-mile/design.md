# Design: Wave 19 Interactive Last-Mile

## 1. 3D Pick-to-Mate (`crates/cadio-app`)

1. **B-Rep Face Anchor Derivation (`derive_topology_anchor`)**:
   - Inspect the target body's evaluated B-Rep `Face` and underlying `SurfaceDef` in occurrence-local coordinates:
     - `SurfaceDef::Plane { origin, normal }`: emit `TopologyAnchor` with `origin`, normalized outward `normal`, deterministic orthonormal `ref_axis` perpendicular to `normal`, and face-tagged `label`.
     - `SurfaceDef::Cylinder { origin, axis, .. }`: emit `TopologyAnchor` with cylinder `origin`, normalized cylinder `axis` as `normal`, deterministic orthonormal `ref_axis`, and face-tagged `label`.
     - Other surface kinds (e.g. free-form/unsupported surfaces) or out-of-range face indices return a structured refusal naming the entity/face rather than fabricating an axis.
2. **Closed-Schema Commands & 2-Pick Wizard (`doc.mate_from_picks`, `ui.mate_wizard`)**:
   - `doc.mate_from_picks` (`#[serde(deny_unknown_fields)]`, `.off_tile()`, zero host paths) accepts `{ id, parent_entity, parent_face, child_entity, child_face, kind }`, derives both `TopologyAnchor`s via `derive_topology_anchor`, and executes the underlying `doc.mate` insertion atomically in 1 undo step.
   - `ui.mate_wizard` (`.off_tile()`, `#[serde(deny_unknown_fields)]`) manages the 2-pick interactive mate workflow (step 1: parent face pick, step 2: child face pick, step 3: `inspector:mate_wizard` kind selector card with `MateKind` choices + Confirm/Cancel) and cleanly restores prior selection/mode on cancel or `Escape`.

## 2. Sketch Toolbar Completion (`crates/cadio-app`)

1. **Interactive Sketch Commands (`sketch.trim`, `sketch.mirror`, `sketch.project_picked`)**:
   - Register closed-schema `.off_tile()`, path-free commands:
     - `sketch.trim`: trims a picked/indexed sketch segment against active sketch/projected intersections via `trim_segment_at_intersections` without mutating the document until `sketch.close`.
     - `sketch.mirror`: mirrors selected sketch geometry/points across a picked or indexed reference segment via `mirror_points_across_line`.
     - `sketch.project_picked`: projects a picked 3D body face (boundary edges/loops) or 3D edge onto the active sketch plane as dashed `ProjectedSegment`/`ProjectedCircle` snap and `Concentric` references without creating solid walls.
2. **Formula Strings in Sketch Inputs (`=expr` -> `evaluated_parameters` + `! bind`)**:
   - When `sketch.input` or `sketch:typed` receives a leading `=` formula string (e.g. `=plate_w / 2`), parse and resolve the expression deterministically against `Session::evaluated_parameters()` (using the shared expression evaluator), apply the evaluated `f64` distance/radius immediately to the active sketch constraint/dimension, and record the expression so `sketch.close` emits `! bind` targeting the created/edited profile parameter or constraint.
   - Unknown parameters, syntax errors, or non-finite/non-positive results refuse cleanly and preserve the open sketch untouched.
3. **`sketch:bar` Controls & Layout Invariants**:
   - Mount `Trim` (`sketch:tool:trim`), `Mirror` (`sketch:tool:mirror`), and `Proj` (`sketch:project_pick`) controls on `sketch:bar` alongside existing tools/projection pills.
   - Verify `1280×720` (`1×`) and `3840×2160` (`2×`) zero pairwise HUD overlap (`sketch:bar`, `viewport:compass`, `viewport:nav`) and invariant `112 px` top / `66 px` bottom chrome.

## 3. Rust DSL Tokenizer & Multi-Line Editor (`crates/cadio-design`, `crates/cadio-app`)

1. **Pure-Rust DSL Tokenizer (`crates/cadio-design`)**:
   - Provide a deterministic lexer/tokenizer over `cadio-design` L1/L2/L3 Rust DSL source classifying contiguous byte-span tokens into semantic highlight categories (`Keyword`, `TypeOrBuilder`, `Number`, `String`, `Comment`, `Operator`, `Identifier`, `Whitespace`).
   - Guarantee contiguous coverage (`0..source.len()`), deterministic output, and strict separation from `AstBindingMap` byte spans so `source:rust:literal:*` and `source:rust:lock:*` badges and Strict AST Ownership (`DirectLiteral`, `SingleVar`, `FormulaLocked`, `LoopLocked`) remain exact.
2. **Multi-Line Cursor/Selection Editor (`crates/cadio-app/src/shell/panes.rs`)**:
   - Track byte-safe UTF-8 `rust_cursor` and optional `rust_anchor` in `Shell` for `source:rust:edit`:
     - Navigation: `ArrowLeft`, `ArrowRight`, `ArrowUp`, `ArrowDown`, `Home`, `End`, and `Shift+` range selection variants.
     - Editing: `Backspace`, `Delete`, `Enter` (auto-matching leading whitespace indentation of the current line), `Tab` (inserting 4 spaces), `Ctrl+A` (select all), `Ctrl+C` (copy), `Ctrl+X` (cut), `Ctrl+V` (paste), and `Ctrl+Enter` (apply via `doc.apply_rust_dsl` hot reload).
     - Pointer interaction: click-to-position cursor at `(line, column)` on `source:rust:line:{n}`.
   - Render syntax-highlighted spans strictly from `Tokens` fields (`accent`, `accent_ink`, `ok`, `warning`, `dim`, `muted`, `ink`) with zero hardcoded color or font-size literals (`just ui-tokens`, `just ui-type`).
   - Keep `source:rust:literal:*` and `source:rust:lock:*` interactive badges intact in read/inspect mode and preserve Strict AST Ownership refusals on `FormulaLocked`/`LoopLocked` targets.

# Design: Interactive Human–Agent Co-Editing Loop

## Architecture & Dependency Direction

All changes strictly preserve `docs/architecture.md`:
- `cadio-model` & `cadio-design` remain pure Rust with zero windowing/GPU dependencies (`AstBindingMap`, `#[param(range = ...)]` metadata, and `rewrite_ast_binding` live in `cadio-design`).
- `cadio-app` owns GPU ID-buffer picking (`gpu/render.rs`), desktop shell UI (`shell_nsh/`), and the agent command surface (`session/builtin/observe.rs`, `agent/`).

## Key Design Decisions

### 1. GPU ID-Buffer Picking as Primary Topology Resolver
- Extend `gpu/render.rs`'s existing `encode_ids` pass to encode deterministic `(entity_index, face_index)` keys for all visible occurrences at assembly scale, eliminating CPU `pick_at` O(N) face projection overhead on large assemblies.
- Pin-to-Agent resolves a viewport click through the GPU ID buffer into `(entity_id, face_id)` and joins it against `AstBindingMap` / `SourceLocation` to attach the exact `.rs` file and line number alongside the user's comment.

### 2. Bidirectional `#[param(range)]` Sliders
- `cadio-design::eval` already validates and stores `range = lo..hi` on `#[param]` constants; persist the optional `(min, max)` range metadata on `Document` / `Session` parameter metadata so the desktop shell discovers slider bounds automatically.
- During drag (`on_change`), invoke `Session::try_set_motion_parameter` + `Window::viewport_event` (zero undo checkpoint spam, zero disk recovery writes, zero sidebar rebuild).
- On pointer release (`on_commit`), push one atomic undo checkpoint and invoke `rewrite_ast_binding` to update the literal in the `.rs` source if AST ownership is `DirectLiteral` or `SingleVar`; report `FormulaLocked` / `LoopLocked` explicitly if the parameter is non-rewritable.

### 3. `observe.review_sheet` Contact Sheet
- Implement `observe.review_sheet` as a read-only `observe.*` command sharing the existing offscreen `wgpu` renderer (`capture_styled`) and rule/clash evaluator.
- Render four deterministic views (`Iso`, `Top`, `Front`, `Right`) tiled into one 2×2 PNG plus optional section view, paired with a compact JSON summary (`body_count`, `clash_count`, `rule_failures`, `refusals`) so agents inspect geometry and metrics in one round-trip.

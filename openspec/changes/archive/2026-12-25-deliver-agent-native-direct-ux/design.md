# Design: Agent-Native Direct Manipulation, Ghost Preview, and Progressive Workspace

## Architecture & Dependency Direction

Strictly preserves `docs/architecture.md`:
- `cadio-design` remains pure Rust and owns `AstBindingMap` provenance and `rewrite_ast_binding` single-statement write-back.
- `cadio-kernel` / `cadio-model` own exact `doc.compare` volumetric/entity diffing and patch validation.
- `cadio-app` owns the on-canvas gizmos, Ghost Preview GPU overlay, Focus/Pro workspace layout switching, and the desktop `Share` popover reusing `eval_cli/gif.rs` and `gpu::capture_styled`.

## Key Design Decisions

### 1. Context-First On-Canvas Gizmos Backed by Parametric Source
- Face selection projects a 3D normal arrow handle in `shell_nsh/viewport.rs` using the same non-interrupting `on_mouse_down` / `on_mouse_move` / `on_mouse_up` drag lifecycle hardened for macOS `PRESS_SLOP`.
- Edge selection projects a single-axis drag handle whose sign distinguishes equal-radius fillet (`> 0`) from symmetric chamfer (`< 0`), previewing live and committing one typed command + AST write-back on release.
- When a selected face/edge belongs to a `FormulaLocked` or `LoopLocked` feature, the gizmo either appends an explicit downstream feature (e.g., `offset_faces` / `fillet_edges`) or reports read-only provenance explicitly rather than silently corrupting hand-authored control flow.

### 2. 3D Ghost Preview for Agent Patches
- When an agent proposes a `Patch` (`docs/adr/0029`), evaluate the candidate document in an isolated shadow `Session` without mutating the live document.
- Render unchanged geometry at normal opacity, added/modified positive delta in translucent green (`ok` semantic token tint), and removed delta in translucent red (`warning`/`danger` semantic token tint) in the GPU viewport pass, with an inline `Accept` / `Reject` / `Refine` action bar.
- Accepting applies the patch atomically as one undo step; rejecting discards the shadow session with zero side effects on live document revision or undo history.

### 3. Progressive `Focus` ↔ `Pro` Workspace
- Persist workspace mode (`Focus` | `Pro`) in desktop shell preferences without altering document bytes or command semantics.
- `Focus` collapses the Model tree, Code split, and low-level engineering diagnostics, surfacing only the 3D canvas, ranged parameter sliders, on-canvas context bar, and floating Agent command bar.
- `Pro` restores the full engineering workbench immediately with zero document reload.

### 4. Desktop `Share` Popover (Visual Media) vs. `Export` (CAD / Fabrication)
- Expose visual showcase presets (`Turntable 360° GIF`, `Motion Sweep GIF`, `Section Cutaway Motion GIF`, `Studio RT Still PNG`) in the top-bar `Share` popover, backed by the existing offscreen `wgpu` renderer and `eval_cli/gif.rs` encoder running off the UI thread so the desktop window stays responsive. Keep CAD and fabrication formats (`STEP`, `3MF`, `STL`, `DXF`) in the standard `Export` surface rather than mixing them into `Share`.

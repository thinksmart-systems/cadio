# Tasks: Agent-Native Direct Manipulation, Ghost Preview, and Progressive Workspace

## 1. Shapr3D-Style On-Canvas Direct Manipulation
- [x] Implement on-canvas face push/pull arrow gizmo and floating context bar (`Extrude`, `Offset`, `Sketch on Face`, `Ask Agent`) in `crates/cadio-app/src/shell_nsh/viewport/direct_gizmo.rs` and `adaptive_rail.rs` (`#360`, `#379`).
- [x] Implement on-canvas edge fillet/chamfer drag gizmo with live radius/distance readout and single-step commit (`#360`, `#379`).
- [x] Wire direct-drag commits to `AstBindingMap` / `rewrite_ast_binding` when writable, and append downstream features or report locked provenance explicitly for `FormulaLocked`/`LoopLocked` targets (`direct_gizmo.rs`, `tag_input.rs`).
- [x] Add headless `ui_ux` and `viewport` tests covering face push/pull commit, edge fillet/chamfer commit, and locked-feature negative control (`direct_gizmo_tests.rs`, `native_gizmo.rs`).

## 2. Canvas-Native Agent Bar & 3D Ghost Preview
- [x] Add floating on-canvas Agent command bar in `shell_nsh/agent_bar.rs` that automatically attaches active `(entity_id, face_id/edge_id, source_location)` selection context (`#359`).
- [x] Implement shadow-session `Patch` evaluation and GPU 3D Ghost Preview overlay (`gpu/ghost_preview.rs`, `review.rs`, translucent added vs removed volume + floating `Accept` / `Reject` / `Refine` bar) (`#359`).
- [x] Add integration tests verifying `Accept` applies atomically in one undo step, `Reject` leaves live document revision untouched, and refused patches surface typed `RefusalCard` diagnostics (`native_agent_bar_ghost.rs`).

## 3. Progressive `Focus` ↔ `Pro` Workspace Mode
- [x] Add `WorkspaceMode::{Focus, Pro}` toggle in top chrome preserving identical underlying document state with zero reload (`#358`, `#372`, `#378`, `#382`).
- [x] Ensure `Focus` mode surfaces full-bleed canvas, ranged parameter sliders, context gizmos, and floating Agent bar without exposing raw internal tree/debug chrome (`focus.rs`, `focus_panels.rs`).
- [x] Add `ui_ux` tests verifying mode toggle preserves selection, camera, and undo state (`native_focus.rs`).

## 4. Desktop One-Click Share (Visual Showcase)
- [x] Add top-bar `Share` popover in `shell_nsh/share.rs` and `share/render.rs` wiring `Turntable GIF`, `Motion Sweep GIF`, `Section Motion GIF`, and `Studio RT PNG` rendering off the main UI thread with progress feedback and cancellation (keeping `STEP` / `3MF` under the standard `Export` action) (`#357`).
- [x] Add headless test verifying animated GIF export from the shared desktop share controller produces a valid non-empty GIF89a without mutating document state (`share/render.rs`).

## 5. Verification Gates
- [x] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just clippy`, `just test-dsl`, `just test-ui`, `just test-agent`, and `just spec-check` (verified across `#357–#360`, `#366–#383`, and archive sync).

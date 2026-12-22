# Tasks: Agent-Native Direct Manipulation, Ghost Preview, and Progressive Workspace

## 1. Shapr3D-Style On-Canvas Direct Manipulation
- [ ] Implement on-canvas face push/pull arrow gizmo and floating context bar (`Extrude`, `Offset`, `Sketch on Face`, `Ask Agent`) in `crates/cadio-app/src/shell_nsh/viewport.rs` and `hud.rs`.
- [ ] Implement on-canvas edge fillet/chamfer drag gizmo with live radius/distance readout and single-step commit.
- [ ] Wire direct-drag commits to `AstBindingMap` / `rewrite_ast_binding` when writable, and append downstream features or report locked provenance explicitly for `FormulaLocked`/`LoopLocked` targets.
- [ ] Add headless `ui_ux` and `viewport` tests covering face push/pull commit, edge fillet/chamfer commit, and locked-feature negative control.

## 2. Canvas-Native Agent Bar & 3D Ghost Preview
- [ ] Add floating on-canvas Agent command bar in `shell_nsh/` that automatically attaches active `(entity_id, face_id/edge_id, source_location)` selection context.
- [ ] Implement shadow-session `Patch` evaluation and GPU 3D Ghost Preview overlay (translucent added vs removed volume + floating `Accept` / `Reject` / `Refine` bar).
- [ ] Add integration tests verifying `Accept` applies atomically in one undo step, `Reject` leaves live document revision untouched, and refused patches surface typed `RefusalCard` diagnostics.

## 3. Progressive `Focus` ↔ `Pro` Workspace Mode
- [ ] Add `WorkspaceMode::{Focus, Pro}` toggle in top chrome preserving identical underlying document state with zero reload.
- [ ] Ensure `Focus` mode surfaces full-bleed canvas, ranged parameter sliders, context gizmos, and floating Agent bar without exposing raw internal tree/debug chrome.
- [ ] Add `ui_ux` tests verifying mode toggle preserves selection, camera, and undo state.

## 4. Desktop One-Click Share (Visual Showcase)
- [ ] Add top-bar `Share` popover in `shell_nsh/` wiring `Turntable GIF`, `Motion Sweep GIF`, `Section Motion GIF`, and `Studio RT PNG` rendering off the main UI thread with progress feedback and cancellation (keeping `STEP` / `3MF` under the standard `Export` action).
- [ ] Add headless test verifying animated GIF export from the shared desktop share controller produces a valid non-empty GIF89a without mutating document state.

## 5. Verification Gates
- [ ] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just clippy`, `just test-dsl`, `just test-ui`, `just test-agent`, and `just spec-check`.

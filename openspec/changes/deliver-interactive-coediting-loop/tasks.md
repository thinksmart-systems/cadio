# Tasks: Interactive Human–Agent Co-Editing Loop

## 1. GPU ID-Buffer Picking & Pin-to-Agent
- [ ] Extend `gpu/render.rs` ID-buffer pass to resolve `(entity_id, face_id)` across all placed occurrences deterministically without CPU `pick_at` fallback on hit.
- [ ] Add `PinAnnotation { entity_id, face_id, source_location, comment }` payload and viewport Pin mode in `shell_nsh/`.
- [ ] Wire Pin submission to the Agent panel and Unix socket/MCP channel; refuse pins on empty background with a typed error.
- [ ] Add headless `gpu_display` and `ui_ux` tests covering positive face pin resolution, source-line join, and empty-space negative control.

## 2. Bidirectional `#[param(range)]` Live Sliders
- [ ] Carry optional `range: Option<(f64, f64)>` metadata from `#[param(range = lo..hi)]` in `cadio-design` into `Session` parameter inspection.
- [ ] Render ranged parameters as interactive sliders in `shell_nsh/` Inspector / Parameters panel using `try_set_motion_parameter` + `viewport_event` during drag.
- [ ] Commit single undo step + `rewrite_ast_binding` write-back on slider release; surface explicit read-only state for `FormulaLocked` / `LoopLocked` bindings.
- [ ] Add end-to-end test verifying slider drag -> `.rs` source write-back -> re-eval round-trip preserves exact parameter value and formatting.

## 3. Atomic Multi-View Review Sheet (`observe.review_sheet`)
- [ ] Implement `observe.review_sheet` in `cadio-app` (`session/builtin/observe.rs` + `mcp_facade.rs` + CLI) producing a 2×2 `(Iso, Top, Front, Right)` PNG + optional section + JSON rule/clash summary.
- [ ] Keep output deterministic across repeated runs and enforce `allow_paths` / token hygiene rules.
- [ ] Add integration test in `crates/cadio-app/tests/agent/` verifying `observe.review_sheet` on a multi-body assembly and negative control for invalid section axis.

## 4. Verification Gates
- [ ] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just clippy`, `just test-dsl`, `just test-ui`, `just test-agent`, and `just spec-check`.

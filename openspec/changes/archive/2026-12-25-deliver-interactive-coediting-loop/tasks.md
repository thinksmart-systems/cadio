# Tasks: Interactive Human–Agent Co-Editing Loop

## 1. GPU ID-Buffer Picking & Pin-to-Agent
- [x] Extend `gpu/render.rs` ID-buffer pass to resolve `(entity_id, face_id)` across all placed occurrences deterministically without CPU `pick_at` fallback on hit (`#395`, `crates/cadio-app/src/gpu/render.rs`, `crates/cadio-app/src/gpu.rs`, `crates/cadio-app/src/session/display.rs`).
- [x] Add `PinAnnotation { entity_id, face_id, source_location, comment }` payload and viewport Pin mode in `shell_nsh/` (`#395`, `crates/cadio-app/src/shell_nsh/state/pin.rs`, `crates/cadio-app/src/shell_nsh/viewport/pin.rs`).
- [x] Wire Pin submission to the Agent panel and Unix socket/MCP channel; refuse pins on empty background with a typed error (`#395`, `crates/cadio-app/src/shell_nsh/agent_bar.rs`, `crates/cadio-app/src/agent/mod.rs`, `crates/cadio-app/src/agent/host.rs`, `crates/cadio-app/tests/agent/agent_window.rs`).
- [x] Add headless `gpu_display` and `ui_ux` tests covering positive face pin resolution, source-line join, and empty-space negative control (`#395`, `crates/cadio-app/tests/gpu_display/occurrence_picking.rs`, `crates/cadio-app/tests/ui_ux/native_pin_to_agent.rs`).

## 2. Bidirectional `#[param(range)]` Live Sliders
- [x] Carry optional `range: Option<(f64, f64)>` metadata from `#[param(range = lo..hi)]` in `cadio-design` into `Session` parameter inspection (`#358`, `crates/cadio-design/src/eval/assembly_methods.rs`).
- [x] Render ranged parameters as interactive sliders in `shell_nsh/` Focus Parameters drawer using `try_set_motion_parameter` + fast-path preview during drag (`#358`, `#383`).
- [x] Commit single undo step + `rewrite_ast_binding` write-back on slider release; surface explicit read-only state for `FormulaLocked` / `LoopLocked` bindings (`#358`, `#383`).
- [x] Add end-to-end test verifying slider drag -> `.rs` source write-back -> re-eval round-trip preserves exact parameter value and formatting (`#358`, `#383`, `crates/cadio-app/tests/ui_ux/native_focus.rs`).

## 3. Atomic Multi-View Review Sheet (`observe.review_sheet`)
- [x] Implement `observe.review_sheet` in `cadio-app` (`session/builtin/observe.rs` + `mcp_facade.rs` + CLI) producing a 2×2 `(Iso, Top, Front, Right)` PNG + optional section + JSON rule/clash summary (`#394`, `crates/cadio-app/src/session/builtin/review_sheet.rs`, `crates/cadio-app/src/mcp.rs`, `crates/cadio-app/src/mcp_facade.rs`).
- [x] Keep output deterministic across repeated runs and enforce `allow_paths` / token hygiene rules (`#394`, `crates/cadio-app/src/session/command/tests.rs`, `crates/cadio-app/tests/agent/review_sheet.rs`).
- [x] Add integration test in `crates/cadio-app/tests/agent/` verifying `observe.review_sheet` on a multi-body assembly and negative control for invalid section axis (`#394`, `crates/cadio-app/tests/agent/review_sheet.rs`, `crates/cadio-app/tests/agent/command_contract_matrix/specs_system_io.rs`).

## 4. Verification Gates
- [x] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just clippy`, `just test-dsl`, `just test-ui`, `just test-agent`, and `just spec-check` (verified across `#358`, `#383`, `#394`, `#395`, and archive sync).

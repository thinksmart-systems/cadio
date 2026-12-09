# Tasks

Work is coordinated through three local Markdown tickets under
the change tasks. All executable behavior follows
public-interface TDD: write failing tests first, implement the smallest complete
slice, then refactor. Scope is strictly `crates/cadio-app/` with zero changes to
core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`) or
`crates/cadio-app/src/session/`.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-viewport-highlighting-and-picking/` (`.openspec.yaml`, `README.md`, `proposal.md`, `design.md`, `tasks.md`, and `specs/cad-desktop-shell/spec.md`).
- [x] 1.2 Author the change specification and task checklist and validate with `just spec-check`.

## 2. Issue 01 — GPU Multi-Highlight & Cached Pick (`crates/cadio-app/src/gpu.rs`, `tests/gpu_highlights_wave2.rs`)

- [x] 2.1 Write failing GPU tests in `crates/cadio-app/tests/gpu_highlights_wave2.rs` covering multi-highlight (`MAX_HIGHLIGHTS = 64`), individual edge `edge_id` highlight without illuminating adjacent faces, `SeeThrough` and `Wireframe` highlight rendering, occluded highlight preservation, `0` edge lines in unhighlighted `Shaded`, and cached `Renderer::pick` (`pick_passes()` invariant across stationary queries and invalidation on mesh/camera/size change).
- [x] 2.2 Add `MAX_HIGHLIGHTS = 64`, `HighlightKind::{Face, Edge, Entity}`, `Highlight`, `Renderer::set_highlights`, and compatibility wrapper `Renderer::set_highlight` in `crates/cadio-app/src/gpu.rs` within `wgpu::Limits::downlevel_defaults()`.
- [x] 2.3 Add `edge_id: u32` to `Vertex` (`48` bytes), `VERTEX_LAYOUT` (`@location(5)`), and `HOut`; update `GpuHighlight` (`32` bytes), `Uniforms` (`2176` bytes), `fs_highlight_face`, `fs_highlight_line`, and display-mode gating in `Renderer::render` with unit layout/pack assertions.
- [x] 2.4 Add `Mesh::generation` (`AtomicU64`), `pick_cache`, reusable `pick_readback` / `frame_readback` buffers, and `Renderer::pick_passes()` in `crates/cadio-app/src/gpu.rs`.

## 3. Issue 02 — Wave 1.5 Shell Interaction Polish (`crates/cadio-app/src/shell/mod.rs`, `tests/shell_ux_wave2.rs`)

- [x] 3.1 Write failing headless GPUI tests in `crates/cadio-app/tests/shell_ux_wave2.rs` covering: palette staying open with inline `picker:refusal` on unavailable command while closing for `confirm:open`; mutual exclusion between `Session::pending` (`Build body`) and `Shell::task`; clearing stale `doc.fillet` `edges` when `id` changes via `ui.task_param`; and isolating `task:input:{key}` from multi-char shortcuts (`tab`, `shift-delete`, `ctrl-z`).
- [x] 3.2 Add `refusal: Option<String>` on `Picker`, update `picker_open_selected` / `ui.palette_run` / `picker_overlay` to preserve the open palette with `picker:refusal` in `Tokens::warning` on unavailable commands while still closing when `confirm:open` opens over unsaved changes.
- [x] 3.3 Enforce mutual exclusion between `Session::pending` (`doc.begin_body` / `doc.begin_cylinder` / `doc.begin`) and `Shell::task` (`ui.task`), clear/re-sync `doc.fillet` `edges` when `id` changes via `ui.task_param`, isolate `task:input:{key}` from multi-char shortcuts in `on_action(RunCommand)`, and remove unused `Choice::Command.short`.

## 4. Issue 03 — Refusal & CheckFinding Viewport Highlighting (`crates/cadio-app/src/shell/mod.rs`, `tests/shell_ux_wave2.rs`)

- [x] 4.1 Write failing tests covering multi-selection, preselection, and `Tokens::warning` diagnostic highlights for failing `design:finding:*` rows and active command refusals (`panel:refusal`, `report:refusal:*`) on both GPU and CPU fallback (`sheet()`) paths, plus deterministic clearing on resolve, escape/cancel, and committed selection away.
- [x] 4.2 Wire `Shell::render_gpu` to `Renderer::set_highlights` with theme-token colours (`Tokens::accent`, `Tokens::preview_face`, `Tokens::warning`) for concurrent preselect, multi-pick, failing design findings, and active command refusals (`panel:refusal`, `report:refusal:*`, `pending.error`).
- [x] 4.3 Extend `SheetOptions` / `sheet()` CPU fallback rendering with `Tokens::warning` entity highlighting parity, publish `panel:refusal` and `report:refusal:*` handles, and wire deterministic clearing on resolved commands/findings, `ui.escape`/`ui.task_cancel`/`doc.cancel_body`, and committed `select.*` changes.

## 5. Final Verification

- [x] 5.1 Run `just spec-check` (`openspec validate --all --strict --no-interactive`) for the Wave 2 OpenSpec deliverable.
- [x] 5.2 Run `just spec-check`, `just ui-check`, `just fmt-check`, `just clippy`, and `just naming` after all Wave 2 implementation tickets land.

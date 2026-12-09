# Proposal

## Why

Waves 1–11 established Cadio's document program (`doc.save`, `doc.load_text`, `doc.patch`, `doc.apply_patch`), typed Rust design front end (`cadio-design` + `design_pane`), live non-mutating pre-commit and source-scrub previews (`TaskPreviewCache`), GPU studio shading and stencil-capped sectioning, and source-linked diff/agent/refusal workbenches. Two explicit baseline items in [`openspec/changes/deliver-gpui-cad-shell/tasks.md`](../2026-11-24-deliver-gpui-cad-shell/tasks.md) remain open (`3.7` and `6.2`), leaving two critical reliability and verification gaps:

1. **Synchronous Document Replay & Unverified Cancellation (`deliver-gpui-cad-shell` `3.7`):** Document program evaluation (`session::program::replay` / `read_records`) still runs synchronously on the UI thread without a monotonic generation guard, unstarted-request coalescing, cooperative cancellation (`Arc<AtomicBool>`), or status-surface progress telemetry. Rapid rebuild requests cannot supersede queued unstarted work, mid-flight evaluation cannot be cancelled cleanly while preserving the previous evaluated document and scene, and neither `observe.ui` nor the bottom status bar surfaces live rebuild progress (`status:rebuild` / `status:rebuild_stop`).
2. **Unverified Multi-Resolution Chrome/HUD Invariants, Large-Scene GPU Mesh Cache Reuse, & Live Smoke Provenance (`deliver-gpui-cad-shell` `6.2`):** Existing shell layout checks test default harness bounds without systematically verifying fixed chrome heights (`112 px` top token sum, `66 px` bottom), zero ribbon clipping or dock collapse, usable viewport height (`> 400 px`), and zero HUD overlap across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) in both dark and light themes, nor asserting `gpu::Mesh` generation reuse across camera orbit and hover updates on a 50-body scene without re-tessellating unchanged geometry. Live smoke verification also lacks a recorded `1280×720` and `3840×2160` QA record naming executed build, GPU, compositor, and both driver-driven and manual sessions.

## What Changes

Scope is strictly confined to `crates/cadio-app/` (`src/session/`, `src/shell/`, `src/gpu.rs`, `tests/`), `openspec/changes/upgrade-async-rebuild-and-multires-verification/`, `openspec/changes/deliver-gpui-cad-shell/tasks.md` (marking `3.7` and `6.2` closed once verified in Wave 12B and Wave 12 QA). Core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`), `crates/cadio-app/src/theme.rs`, `just ui-layering`, `just ui-tokens`, `just ui-type`, and fixed shell chrome token heights (`32 + 24 + 56 = 112 px` top, `38 + 28 = 66 px` bottom) remain untouched:

- **Async Background Rebuild Scheduler & Cancellation (`session::rebuild`, `session::builtin`, `shell/`):**
  - Add `crates/cadio-app/src/session/rebuild.rs` (`session::rebuild`) with zero `gpui`, `winit`, `wgpu`, or `raw_window` dependencies (`just ui-layering`), providing `RebuildScheduler`, `RebuildSink`, `RebuildProgress`, `RebuildPhase`, `RebuildError`, `EvaluatedDocument`, and `replay_document_cancellable`.
  - Use a monotonic `u64` generation counter to drop stale progress and stale completions so an older evaluation finishing after a newer submission or after cancellation never mutates document or scene state.
  - Provide cooperative `Arc<AtomicBool>` cancellation (`RebuildSink::is_cancelled()`) checked between steps and deterministic delay slices inside `replay_document_cancellable`, stopping mid-flight evaluation cleanly and preserving the prior evaluated document, features, 3D scene, revision, undo depth, and dirty state untouched.
  - Coalesce rapid submissions by overwriting any unstarted queued rebuild in a single-slot latest-wins pending slot rather than accumulating drag/burst backlogs.
  - Register closed-schema `.off_tile()` `Group::System` commands `ui.rebuild_async { text?: String, delay_ms?: u64 }` (deterministic `delay_ms` capped at `5000 ms` for testing and QA) and `ui.rebuild_cancel {}` with zero new path-taking schemas (preserving `the_scoped_commands_are_the_reviewed_ones`).
  - Surface `RebuildProgress` (`generation`, `phase`, `completed`, `total`, `active_feature`, `elapsed_ms`) through `UiSnapshot::rebuild` -> `observe.ui` (`UiInfo::rebuild`) and the shell's `status:rebuild` and `status:rebuild_stop` controls strictly within the existing `28 px` status bar (`t.status_bar_height + 8.`) with zero chrome height growth.
- **Multi-Resolution (`1280×720`, `1440×900`, `3840×2160`) & Large-Scene GPU Mesh-Cache Invariants (`gpu.rs`, `shell/`, `tests/`):**
  - Verify fixed chrome heights (`112 px` top token heights, `66 px` bottom), zero ribbon clipping or dock collapse (`>= 148 px`), usable viewport (`height > 400 px`), and zero HUD overlap across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) in both dark and light themes, fixing any narrow-viewport HUD or status-bar layout collisions revealed at `1280×720`.
  - Expose read-only `Mesh::generation(&self) -> u64` (`gpu.rs`) and `Shell::gpu_mesh_generation(&self) -> Option<u64>` (`shell/canvas.rs`) and verify that camera orbit (`view.orbit`) and hover preselection (`select.hover_at` / `select.hover_entity`) on a 50-body GPU scene reuse the uploaded `gpu::Mesh` without re-tessellating unchanged geometry, while geometry mutations advance `gpu_mesh_generation()`.
- **Traceability (`deliver-gpui-cad-shell` `3.7` & `6.2`):**
  - Wave 12A + Wave 12B close `openspec/changes/deliver-gpui-cad-shell/tasks.md` item `3.7` with automated tests (`tests/rebuild_scheduler.rs` and `tests/shell_ux_wave12.rs`).
  - Wave 12 QA closes `openspec/changes/deliver-gpui-cad-shell/tasks.md` item `6.2` with recorded `1280×720` and `3840×2160` live smoke QA covering one driver-driven session (`cadio agent`) and one manual interaction session plus executed build, GPU, and compositor provenance.

### Long-Term Boundary vs. Wave 12 Deliverable

Cadio's long-term architecture targets fine-grained DAG/parallel kernel feature evaluation across threads, shared persistent body caching across async workers, and multi-monitor layout persistence. Wave 12 delivers a bounded, deterministic slice strictly inside `cadio-app`: a single-worker coalescing `RebuildScheduler` with monotonic `u64` generation stale-dropping and cooperative `Arc<AtomicBool>` cancellation (`replay_document_cancellable`), closed-schema `ui.rebuild_async` / `ui.rebuild_cancel` commands with `observe.ui` and `status:rebuild` / `status:rebuild_stop` telemetry, automated multi-resolution and 50-body mesh-generation reuse tests, and recorded `1280×720` & `3840×2160` live smoke QA closing `deliver-gpui-cad-shell` `3.7` and `6.2`.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: Off-thread cancellable document rebuild scheduler (`session::rebuild::RebuildScheduler`, `replay_document_cancellable`, monotonic `u64` generation stale-drop, `Arc<AtomicBool>` cooperative cancel, unstarted-slot coalescing), closed-schema `.off_tile()` `ui.rebuild_async` / `ui.rebuild_cancel` commands, `UiInfo::rebuild` (`observe.ui`) and `status:rebuild` / `status:rebuild_stop` progress telemetry within existing `28 px` status bar tokens, multi-resolution (`1280×720` `1×`, `1440×900`, `3840×2160` `2×`) chrome/dock/ribbon/viewport/HUD invariants in dark and light themes, 50-body GPU mesh-generation reuse across orbit/hover updates, and closure traceability for `deliver-gpui-cad-shell` `3.7` and `6.2`.

## Impact

- Confined to `crates/cadio-app/` (`src/session/`, `src/shell/`, `src/gpu.rs`, `tests/`), `openspec/changes/upgrade-async-rebuild-and-multires-verification/`, `openspec/changes/deliver-gpui-cad-shell/tasks.md` (checkbox closure for `3.7` and `6.2` after Wave 12B and Wave 12 QA pass).
- Preserves `docs/architecture.md` dependency direction (`just ui-layering`), design-token/type-scale hygiene (`just ui-tokens`, `just ui-type`), `agent-surface` closed-schema parity (zero new path-taking commands, preserving `the_scoped_commands_are_the_reviewed_ones`), document program replay compatibility, fixed chrome heights (`112 px` top token sum, `66 px` bottom), and all existing Wave 1–11 handles and tests.

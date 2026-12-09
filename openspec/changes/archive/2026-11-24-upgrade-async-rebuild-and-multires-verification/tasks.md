# Tasks

Work is coordinated through OpenSpec tasks. Scope is strictly confined to `crates/cadio-app/` (`src/session/`, `src/shell/`, `src/gpu.rs`, `tests/`), `openspec/changes/upgrade-async-rebuild-and-multires-verification/`, `openspec/changes/deliver-gpui-cad-shell/tasks.md` (marking `3.7` and `6.2` closed upon verification), leaving `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`, `crates/cadio-app/src/theme.rs`, and fixed chrome heights (`32 + 24 + 56 = 112 px` top token sum, `38 + 28 = 66 px` bottom) untouched.

Behavioral work uses public-interface TDD: write the failing test first, implement the smallest complete slice, then refactor cleanly.

## 1. OpenSpec & Local Tracker

- [x] 1.1 Author OpenSpec change `openspec/changes/upgrade-async-rebuild-and-multires-verification/` (`proposal.md`, `design.md`, `specs/cad-desktop-shell/spec.md`, `tasks.md`) and validate with `just spec-check`.
- [x] 1.2 Author the change tasks (`README.md`, `map.md`, `spec.md`, `issues/01..03`).

## 2. Wave 12A — Async Rebuild Scheduler & Session Contracts (`session::rebuild`, `crates/cadio-app/tests/rebuild_scheduler.rs`)

- [x] 2.1 Write failing public-interface tests in `crates/cadio-app/tests/rebuild_scheduler.rs` covering:
  - Monotonic `u64` generation counter dropping stale progress and stale completions when a newer submission or cancel supersedes an in-flight rebuild.
  - Cooperative `Arc<AtomicBool>` cancellation (`RebuildSink::is_cancelled()`) stopping mid-flight `replay_document_cancellable` between steps/delay slices and preserving the prior evaluated document, scene, `revision()`, `undo_depth()`, and `is_dirty()` untouched.
  - Unstarted-request coalescing overwriting the single pending slot during rapid burst submissions instead of executing intermediate jobs sequentially.
  - Failed off-thread program evaluation preserving the prior valid session untouched.
  - Closed-schema `.off_tile()` registration, `delay_ms` capping at `5000 ms`, negative controls, and `scoped_commands` invariance in `crates/cadio-app/src/session/command/tests.rs` (zero new path-taking schemas, zero `gpui` in `session/`).
- [x] 2.2 Implement `crates/cadio-app/src/session/rebuild.rs` (`RebuildScheduler`, `RebuildSink`, `RebuildProgress`, `RebuildPhase`, `RebuildError`, `EvaluatedDocument`, `MAX_REBUILD_DELAY_MS = 5000`, `replay_document_cancellable`), extract shared `program::replay_record` helper in `crates/cadio-app/src/session/program.rs`, and add `Session::apply_evaluated` + `UiSnapshot::rebuild` in `crates/cadio-app/src/session/mod.rs` with zero `gpui`, `winit`, `wgpu`, or `raw_window` dependencies.
- [x] 2.3 Register closed-schema `.off_tile()` commands `ui.rebuild_async { text?: String, delay_ms?: u64 }` and `ui.rebuild_cancel {}` and expose `UiInfo::rebuild` on `observe.ui` in `crates/cadio-app/src/session/builtin.rs`.
- [x] 2.4 Verify `just ui-layering`, `just naming`, `cargo test -p cadio-app --test rebuild_scheduler --offline --locked`, and `cargo test -p cadio-app --lib --offline --locked`.

## 3. Wave 12B — Shell Async Progress, Multi-Resolution & Mesh-Cache Tests (`crates/cadio-app/src/{gpu.rs, shell/}`, `crates/cadio-app/tests/shell_ux_wave12.rs`, `deliver-gpui-cad-shell` `3.7`)

- [x] 3.1 Write failing GPUI + GPU integration tests in `crates/cadio-app/tests/shell_ux_wave12.rs` covering:
  - `ui.rebuild_async` streaming `RebuildProgress` (`generation`, `phase`, `completed`, `total`, `active_feature`, `elapsed_ms`) into `observe.ui["rebuild"]` and `status:rebuild` / `status:rebuild_stop` inside the `28 px` status bar, `status:rebuild_stop` (`ui.rebuild_cancel`) stopping mid-flight evaluation while keeping prior evaluated document/scene intact and returning the status bar to idle, stale generation dropping, and burst coalescing.
  - Multi-resolution invariants across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`, `1920×1080` logical at `scale = 2.0`) in both dark and light themes: `112 px` top token sum (`viewport.y == 122 px`), `66 px` bottom chrome (`history` `38 px` + `status_bar` `28 px`), zero ribbon tile clipping across `Model`/`View`/`Inspect`, zero dock collapse (`>= 148 px`), `viewport.height > 400 px`, non-overlapping status bar segments, and zero pairwise bounding-box overlap across active viewport HUD overlays (`viewport:compass`, `nav:*`, `section:bar`, `measure:bar`, `explode:bar`, `task:banner`, `patch:bar`, `sketch:bar`).
  - 50-body GPU scene mesh-generation reuse (`Shell::gpu_mesh_generation()` remaining identical across `view.orbit` and `select.hover_at` / `select.hover_entity` updates without re-tessellating unchanged geometry, advancing on body edit/addition, and returning `None` cleanly without a GPU adapter).
- [x] 3.2 Wire `RebuildScheduler` into `Shell` (`crates/cadio-app/src/shell/mod.rs`), pumping worker progress and completions in `Shell::render` / `pump_rebuild` (and scheduling `request_animation_frame` while active when `frame_pump` is enabled), and expose read-only `Mesh::generation` (`crates/cadio-app/src/gpu.rs`) + `Shell::gpu_mesh_generation` (`crates/cadio-app/src/shell/canvas.rs`).
- [x] 3.3 Render `status:rebuild` and `status:rebuild_stop` (`ui.rebuild_cancel`) inside `crates/cadio-app/src/shell/status_bar.rs` strictly within existing `28 px` status bar tokens (`theme.rs` untouched), and resolve any `1280×720` / `3840×2160` HUD overlap or status truncation found during testing.
- [x] 3.4 Mark `openspec/changes/deliver-gpui-cad-shell/tasks.md` item `3.7` completed (`[x]`) citing `tests/rebuild_scheduler.rs` and `tests/shell_ux_wave12.rs`, and pass `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and `just ui-check`.

## 4. Wave 12 QA — Live Multi-Resolution Smoke QA (`qa-wave12`, `deliver-gpui-cad-shell` `6.2`)

- [x] 4.1 Build `cadio` and execute live `CADIO_AGENT=1` desktop smoke sessions at `1280×720` (`1×`) and `3840×2160` (`2×`) in dark and light themes covering both:
  - A session driven entirely through `cadio agent` / Unix socket driver (including `ui.rebuild_async`, `status:rebuild_stop` / `ui.rebuild_cancel`, 50-body build + orbit/hover, `view.section`, and `doc.patch`), and
  - A manual-interaction session driven through window pointer and keyboard flows across both resolutions.
- [x] 4.2 Visually inspect captured `1280×720` and `3840×2160` PNGs confirming zero HUD overlap, zero ribbon clipping, zero dock collapse, usable viewport (`> 400 px`), and crisp `status:rebuild`/`status:rebuild_stop` rendering inside the `28 px` status bar.
- [x] 4.3 Record executed build SHA/profile, GPU adapter, compositor, driver/manual session transcripts, and visual QA measurements in the change tasks and test suites, and mark `openspec/changes/deliver-gpui-cad-shell/tasks.md` item `6.2` completed (`[x]`).

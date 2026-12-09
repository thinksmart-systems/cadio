# Cad desktop shell

## Purpose

Define observable Wave 12 async background rebuild scheduling, cooperative
cancellation, status/observation progress telemetry, multi-resolution
(`1280×720`, `1440×900`, `3840×2160`) dark/light layout invariants, and
50-body GPU mesh-generation cache reuse strictly scoped to `crates/cadio-app/`,
while closing `openspec/changes/deliver-gpui-cad-shell/tasks.md` items `3.7` and
`6.2` and preserving `docs/architecture.md` layering (`just ui-layering`),
`theme.rs` tokens (`just ui-tokens`, `just ui-type`), `agent-surface` schemas,
and fixed chrome heights (`112 px` top token sum, `66 px` bottom).

## ADDED Requirements

### Requirement: Off-thread cancellable document rebuild scheduler with monotonic generation and coalescing

`session::rebuild::RebuildScheduler` and `replay_document_cancellable` SHALL run
document evaluation off the UI thread with zero `gpui` imports in `session/`,
SHALL drop stale progress and completions via a monotonic `u64` generation
counter, SHALL stop mid-flight via `Arc<AtomicBool>` (`RebuildSink::is_cancelled()`)
preserving prior state untouched, and SHALL coalesce unstarted queued rebuilds.

#### Scenario: Monotonic generation counter drops stale completions and coalesces unstarted bursts

- **WHEN** an initial slow rebuild (generation `1`) is running off-thread and multiple newer rebuild requests (`2..=N`) arrive rapidly before the worker pops the next pending job
- **THEN** `RebuildScheduler` raises the running generation's cancellation flag, overwrites the single pending slot so intermediate unstarted requests (`2..N-1`) are coalesced rather than executed sequentially, drops any progress or completion belonging to superseded generations (`< N`), and applies only the final generation `N` cleanly

#### Scenario: Cooperative cancellation stops mid-flight replay and preserves prior evaluated state

- **WHEN** `replay_document_cancellable` is running an evaluation off-thread and `RebuildSink::is_cancelled()` becomes `true` (via `RebuildScheduler::cancel` or `ui.rebuild_cancel`) before completion
- **THEN** `replay_document_cancellable` aborts cleanly at the next record boundary or delay slice returning `RebuildError::Cancelled`, drops any stale worker completion for that generation, and leaves the active session's prior evaluated features, 3D scene, `revision()`, `undo_depth()`, and `is_dirty()` completely unchanged

#### Scenario: Failed off-thread evaluation preserves the prior valid document

- **WHEN** `RebuildScheduler` or `ui.rebuild_async` evaluates a syntactically valid program whose later record refuses in the kernel or triggers an identity mismatch
- **THEN** the background evaluation returns a structured failure without mutating the active session's prior evaluated features, 3D scene, `revision()`, or `undo_depth()`, and surfaces the refusal cleanly

### Requirement: Closed-schema async rebuild commands, observe.ui telemetry, and non-growing status bar controls

The registry SHALL expose closed-schema `.off_tile()` commands
`ui.rebuild_async { text?: String, delay_ms?: u64 }` (`delay_ms` capped at
`5000 ms`) and `ui.rebuild_cancel {}` with zero path parameters;
`RebuildProgress` (`generation`, `phase`, `completed`, `total`,
`active_feature`, `elapsed_ms`) SHALL surface via `observe.ui` (`UiInfo::rebuild`)
and `status:rebuild` / `status:rebuild_stop` inside the `28 px` status bar.

#### Scenario: Async rebuild reports progress to observe.ui and status:rebuild, and ui.rebuild_cancel stops via status:rebuild_stop

- **WHEN** `ui.rebuild_async` starts a multi-step rebuild with deterministic `delay_ms` (capped at `5000 ms` even when a larger integer is passed)
- **THEN** `observe.ui` reports `rebuild` telemetry (`generation`, `phase`, `completed`, `total`, `active_feature`, `elapsed_ms`), `status_bar` renders `status:rebuild` and `status:rebuild_stop` within the existing `28 px` status bar (`66 px` bottom chrome, `112 px` top token sum) without overlapping `status:unit`..`status:mode`
- **AND** activating `status:rebuild_stop` or invoking `ui.rebuild_cancel {}` cancels the in-flight rebuild, clears `status:rebuild` and `status:rebuild_stop` back to idle, and preserves the prior evaluated document and scene unchanged

#### Scenario: Async rebuild commands satisfy closed schemas, path policy, negative controls, and session layering

- **WHEN** `ui.rebuild_async` and `ui.rebuild_cancel` schemas, negative controls, and `just ui-layering` are checked
- **THEN** both commands declare `.off_tile()`, `Group::System`, non-recording, closed `params_schema` and `result_schema` (`additionalProperties: false`), and zero file-path parameters (preserving `scoped_commands`), blank/invalid `text` or unknown commands refuse before spawning background work, idle `ui.rebuild_cancel {}` returns `cancelled: false` without mutation, and `crates/cadio-app/src/session/` contains zero `gpui`, `winit`, `wgpu`, or `raw_window` references

### Requirement: Multi-resolution layout invariants across 1280x720, 1440x900, and 3840x2160 in dark and light themes

Across `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`) window
configurations in both dark and light themes, the desktop shell SHALL preserve
fixed top (`112 px` token sum) and bottom (`66 px`) chrome heights, zero ribbon
clipping or collapsed docks (`>= 148 px`), a usable viewport (`height > 400 px`),
non-overlapping status bar segments, and zero pairwise overlap across active
viewport HUD overlays.

#### Scenario: Chrome, docks, ribbon, viewport, and HUD overlays remain legible and non-overlapping across 1280x720, 1440x900, and 3840x2160

- **WHEN** the desktop shell renders at `1280×720` (`1×`), `1440×900` (`1×`), and `3840×2160` (`2×`, `1920×1080` logical at `scale = 2.0`) in both dark and light themes with `Model`/`View`/`Inspect` ribbon tabs and active viewport HUD bars (`viewport:compass`, `nav:*`, `section:bar`, `measure:bar`, `explode:bar`, `task:banner`, `patch:bar`, `sketch:bar`, and active `status:rebuild`/`status:rebuild_stop`)
- **THEN** top token heights remain `112 px` (`viewport.y == 122 px`), bottom chrome remains `66 px` (`history` `38 px` + `status_bar` `28 px`), `card:browser.width >= 148 px` and `panel:properties.width >= 148 px`, `viewport.height > 400 px`, ribbon sections fit vertically without clipping (`<= 56 px`), status bar handles stay left-to-right non-overlapping, and visible viewport HUD overlays have zero pairwise bounding-box overlap

### Requirement: Large-scene GPU mesh-generation reuse across camera orbit and hover updates

On a 50-body GPU scene, pure camera orbit (`view.orbit`) and hover preselection
(`select.hover_at` / `select.hover_entity`) updates SHALL reuse the uploaded
`gpu::Mesh` (`Shell::gpu_mesh_generation()` unchanged) without re-tessellating
unchanged geometry, while geometry mutations invalidate and advance
`gpu_mesh_generation()`.

#### Scenario: 50-body scene reuses GPU mesh generation across orbit and hover and invalidates on edit

- **WHEN** a 50-body document renders on a GPU-capable host and processes repeated `view.orbit` and `select.hover_at` / `select.hover_entity` updates vs. adding or modifying a body
- **THEN** `Shell::gpu_mesh_generation()` remains identical across orbit and hover frames (zero re-tessellation or re-upload of unchanged geometry), advances strictly when document geometry mutates, and returns `None` cleanly on hosts without a GPU adapter

### Requirement: Closure traceability for deliver-gpui-cad-shell tasks 3.7 and 6.2

Completing Wave 12 async rebuild scheduling/cancellation and multi-resolution
verification SHALL close `openspec/changes/deliver-gpui-cad-shell/tasks.md`
items `3.7` (backed by automated scheduler and shell tests) and `6.2` (backed by
recorded `1280×720` and `3840×2160` live smoke QA covering one driver-driven
session and one manual interaction session with executed build, GPU, and
compositor provenance).

#### Scenario: Automated tests and live multi-resolution smoke QA close baseline tasks 3.7 and 6.2

- **WHEN** Wave 12A (`tests/rebuild_scheduler.rs`), Wave 12B (`tests/shell_ux_wave12.rs`), and Wave 12 live smoke QA (`1280×720` and `3840×2160` driver and manual sessions) pass
- **THEN** `openspec/changes/deliver-gpui-cad-shell/tasks.md` items `3.7` and `6.2` are marked completed (`[x]`) with exact test names, executed build provenance, GPU adapter, and compositor recorded in the change tasks and test suites

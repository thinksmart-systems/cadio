# Design

## Architectural & Layering Boundaries

- **Crate & Module Ownership (`docs/architecture.md`, `just ui-layering`):**
  - `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, and `cadio-design` remain completely untouched in Wave 12.
  - `crates/cadio-app/src/session/rebuild.rs` (`session::rebuild`) uses only `std` + `cadio_model` + `serde` + `schemars` + `crate::session` types, with **zero** `gpui`, `winit`, `wgpu`, or `raw_window` imports (`just ui-layering`).
  - **Worker Thread Thread-Safety Boundary (`Registry` & `Session`):**
    - In `crates/cadio-app/src/session/command.rs`, `Execute` is `Box<dyn Fn(&mut CallCtx<'_>, Value) -> Result<Value, CommandError> + 'static>` (`!Send`), and `Session::scene_cache` (`crates/cadio-app/src/session/mod.rs`) holds `Rc<Vec<cadio_viewer::SceneEntity>>` (`!Send`).
    - Rather than relaxing `Send + Sync` bounds across every command closure or rewriting `Session::scene_cache`, `RebuildScheduler` spawns a dedicated background worker thread that constructs its own `Registry::new(super::builtin())` once on thread startup, evaluates each `cadio_model::Document` into a worker-local `Session` via `replay_document_cancellable`, and converts the finished `Session` into a `Send` `EvaluatedDocument` payload (`name`, `units`, `layout`, `source`, `features: Vec<Feature>` whose `Option<Arc<cadio_model::Body>>` handles are `Send + Sync`, `next_feature`, `program: Vec<cadio_model::Record>`).
    - On the UI/session thread, `Session::apply_evaluated(evaluated: EvaluatedDocument)` adopts the evaluated result in **one undoable step** via `checkpoint()`, updating `document` and `program`, setting `rollback = features.len()`, calling `prune_stale_view_refs()`, and invalidating `scene_cache`, `clash_cache`, and `clash_eval` without re-running kernel geometry on the UI thread.
  - `crates/cadio-app/src/gpu.rs` exposes only a read-only `pub fn generation(&self) -> u64` accessor on `Mesh`; `crates/cadio-app/src/shell/canvas.rs` exposes read-only `pub fn gpu_mesh_generation(&self) -> Option<u64>`.
- **Design Tokens & Fixed Chrome (`just ui-tokens`, `just ui-type`):**
  - `crates/cadio-app/src/theme.rs` remains untouched. Zero raw colour or font-size literals outside `theme.rs`.
  - Fixed shell chrome heights remain invariant (`32 + 24 + 56 = 112 px` top token heights / `122 px` viewport top offset with ribbon borders and padding; `38 + 28 = 66 px` bottom chrome across `history` and `status_bar`).
  - Both new Wave 12 commands (`ui.rebuild_async`, `ui.rebuild_cancel`) are `.off_tile()` (`Group::System`, non-recording), so `shell/ribbon.rs` adds zero overflow sections or tile rows.

## 1. Async Background Rebuild Scheduler & Cancellation (`session::rebuild`)

### Data Model & Public Surface (`crates/cadio-app/src/session/rebuild.rs`)

- **Delay Cap Constant:** `pub const MAX_REBUILD_DELAY_MS: u64 = 5000;`
- **Phase & Telemetry Types (`Serialize`, `Deserialize`, `JsonSchema`, `#[serde(deny_unknown_fields)]`):**
  ```rust
  #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
  #[serde(rename_all = "snake_case")]
  pub enum RebuildPhase {
      #[default]
      Idle,
      Queued,
      Replaying,
      Finalizing,
      Completed,
      Cancelled,
      Failed,
  }

  #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
  #[serde(deny_unknown_fields)]
  pub struct RebuildProgress {
      pub generation: u64,
      pub phase: RebuildPhase,
      pub completed: usize,
      pub total: usize,
      pub active_feature: Option<String>,
      pub elapsed_ms: u64,
  }
  ```
- **Error & Evaluation Result:**
  - `pub enum RebuildError { Cancelled { generation: u64 }, Program(ProgramError) }`
  - `pub struct EvaluatedDocument` (all fields `Send + Sync`): carries `DocumentSnapshot` fields (`name`, `units`, `layout`, `source`, `features: Vec<Feature>`, `next_feature`) and `program: Vec<cadio_model::Record>` extracted from the worker-local `Session`.
  - `pub struct RebuildCompletion { pub generation: u64, pub elapsed_ms: u64, pub outcome: Result<EvaluatedDocument, RebuildError> }`
- **Cooperative Sink (`RebuildSink`):**
  - Holds `generation: u64`, `cancelled: Arc<AtomicBool>`, `started: Instant`, `tx: Option<mpsc::Sender<RebuildEvent>>`, and optional `wake: Option<Arc<dyn Fn() + Send + Sync>>` (pure `std` callback; never names `gpui`).
  - `pub fn is_cancelled(&self) -> bool` reads `self.cancelled.load(Ordering::Acquire)`.
  - `pub fn generation(&self) -> u64` returns `self.generation`.
  - `pub fn report(&self, phase: RebuildPhase, completed: usize, total: usize, active_feature: Option<String>)`: returns immediately when `is_cancelled()` is true; otherwise computes `elapsed_ms = self.started.elapsed().as_millis() as u64`, sends `RebuildEvent::Progress(RebuildProgress { ... })`, and invokes `wake` if registered.
  - `RebuildSink::new_for_test(generation, cancelled)` / `RebuildSink::with_channel(...)` allows direct unit testing of `replay_document_cancellable`.

### Single-Slot Coalescing & Generation Stale-Drop (`RebuildScheduler`)

- **Internal State:**
  - `next_generation: u64` (starts at `0`; `submit` increments monotonically to `1, 2, 3, ...`)
  - `latest_generation: u64`
  - `dropped_through: u64` (set to `latest_generation` whenever `cancel()` runs, closing any race where the worker already pushed `Done(G)` onto `events_rx` just as `cancel()` was called)
  - `active_cancel: Option<Arc<AtomicBool>>`
  - `pending_slot: Arc<(Mutex<PendingSlot>, Condvar)>` where `PendingSlot { queued: Option<RebuildJob>, shutdown: bool }`
  - `events_rx: mpsc::Receiver<RebuildEvent>`
  - `latest_progress: Option<RebuildProgress>`
  - `active: bool`
  - `worker: Option<JoinHandle<()>>` (stopped and joined cleanly in `Drop`: sets `shutdown = true`, raises `active_cancel`, notifies `Condvar`)
- **Operations:**
  - `submit(&mut self, document: cadio_model::Document, delay_ms: u64) -> u64`:
    1. Caps `delay_ms = delay_ms.min(MAX_REBUILD_DELAY_MS)`.
    2. Increments `self.next_generation` -> `gen`; sets `self.latest_generation = gen`.
    3. If `let Some(prev) = self.active_cancel.take()`, stores `prev.store(true, Ordering::Release)` so an in-flight older evaluation exits cooperatively at its next checkpoint.
    4. Creates `cancel = Arc::new(AtomicBool::new(false))` and stores `self.active_cancel = Some(Arc::clone(&cancel))`.
    5. Locks `pending_slot` and **overwrites** `slot.queued = Some(RebuildJob { generation: gen, document, delay_ms, cancel })`, then `cvar.notify_one()`. Any older unstarted queued job is replaced immediately (coalesced) without ever running, preventing drag or burst backlogs.
    6. Sets `self.active = true` and `self.latest_progress = Some(RebuildProgress { generation: gen, phase: RebuildPhase::Queued, completed: 0, total, active_feature: None, elapsed_ms: 0 })`.
    7. Returns `gen`.
  - `cancel(&mut self) -> Option<u64>`:
    1. If `!self.active`, returns `None` cleanly without modifying anything.
    2. Sets `prev.store(true, Ordering::Release)` on `self.active_cancel.take()`.
    3. Locks `pending_slot` and clears `slot.queued = None` so a coalesced unstarted job never starts.
    4. Sets `self.dropped_through = self.dropped_through.max(self.latest_generation)`.
    5. Sets `self.active = false`; updates `self.latest_progress` (if `Some`) to `phase = RebuildPhase::Cancelled, active_feature = None`.
    6. Returns `Some(self.latest_generation)`.
  - `poll(&mut self) -> Option<RebuildCompletion>`:
    1. Drains all queued `RebuildEvent`s from `events_rx.try_recv()`.
    2. Drops any `Progress(p)` where `p.generation != self.latest_generation || p.generation <= self.dropped_through`.
    3. Drops any `Done(c)` where `c.generation != self.latest_generation || c.generation <= self.dropped_through` (stale completions from superseded or cancelled generations are never surfaced to callers).
    4. When the matching `Done(c)` arrives: sets `self.active = false`, clears `self.active_cancel` if same generation, updates `self.latest_progress` to `Completed` / `Cancelled` / `Failed` with final counts and `elapsed_ms`, and returns `Some(c)`.
  - `progress(&self) -> Option<&RebuildProgress>`, `is_active(&self) -> bool`, `latest_generation(&self) -> u64`.

### Off-Thread Cancellable Replay (`replay_document_cancellable`)

- Extract a shared step-execution helper `replay_record(registry: &Registry, session: &mut Session, ui: &UiSnapshot, record: &cadio_model::Record) -> Result<(), ProgramError>` in `session/program.rs` so `program::replay` and `replay_document_cancellable` share the exact same identity checking (`created`, `record.at`, `expect_id`, `statement_record`, `IdentityMismatch`) without duplicating logic.
- `pub fn replay_document_cancellable(registry: &Registry, document: &cadio_model::Document, sink: &RebuildSink, delay_ms: u64) -> Result<Session, RebuildError>`:
  1. Checks `if sink.is_cancelled() { return Err(RebuildError::Cancelled { generation: sink.generation() }); }`.
  2. Runs `super::program::validate(registry, document).map_err(RebuildError::Program)?`.
  3. Initializes worker-local `Session` (`recording = false`, `name`, `units`, `layout`) identically to `program::replay`.
  4. Computes per-step sleep budget from `delay_ms.min(MAX_REBUILD_DELAY_MS)` (for `total > 0`, splits `delay_ms` evenly across steps with remainder on the first/last steps, or applies `delay_ms` directly if `total == 0` when testing empty-program delay). Sleeps in `<= 10 ms` slices checking `sink.is_cancelled()` between slices so cancellation latency stays responsive even at `delay_ms = 5000`.
  5. For each `(idx, record)` in `document.program.iter().enumerate()`:
     - Checks `if sink.is_cancelled()` -> returns `Err(RebuildError::Cancelled { generation })`.
     - Calls `sink.report(RebuildPhase::Replaying, idx, total, Some(record.id.clone()))`.
     - Executes optional cancellable step delay slice.
     - Calls `super::program::replay_record(registry, &mut session, &ui, record).map_err(RebuildError::Program)?`.
     - Checks `if sink.is_cancelled()` -> returns `Err(RebuildError::Cancelled { generation })`.
  6. Reports `sink.report(RebuildPhase::Finalizing, total, total, None)`, checks `sink.is_cancelled()`, calls `session.merge_display_faces()`, and sets `session.set_recording(true)` + `session.set_program(document.program.clone())` so the resulting `EvaluatedDocument` preserves the authored program ready for `Session::apply_evaluated`.

## 2. Closed-Schema Commands, `observe.ui` Telemetry & Status-Bar Controls

- **Commands in `crates/cadio-app/src/session/builtin.rs`:**
  - Both commands are `.off_tile()`, `Group::System`, non-recording, closed `params_schema` and closed `result_schema` (`#[serde(deny_unknown_fields)]`), with zero file-path parameters (preserving `the_scoped_commands_are_the_reviewed_ones`):
    - `ui.rebuild_async`:
      - `RebuildAsyncParams`: `{ #[serde(default)] pub text: Option<String>, #[serde(default)] pub delay_ms: Option<u64> }`
      - `RebuildAsyncInfo`: `{ pub accepted: bool, pub generation: u64, pub total: usize, pub delay_ms: u64 }`
      - Validates `text` (when `Some(raw)`: refuses whitespace-only text with `"the text is empty: there is no document to read"`, parses via `cadio_model::Document::parse`, validates commands via `program::validate`) or clones `program::save(ctx.session)` when `None`. Clamps `delay_ms = params.delay_ms.unwrap_or(0).min(MAX_REBUILD_DELAY_MS)`.
      - Headless `Registry::call` validates without mutating `Session` and returns `accepted: true, generation: 0, total, delay_ms`. `Shell::call` submits the validated `Document` and clamped `delay_ms` to `self.rebuild_scheduler`, schedules a repaint (`frame_pump`), and returns the real monotonic `generation`.
    - `ui.rebuild_cancel`:
      - `NoParams` (`{}`) -> `RebuildCancelInfo`: `{ pub cancelled: bool, pub generation: Option<u64> }`
      - Headless `Registry::call` returns `{ cancelled: false, generation: None }` without mutating `Session`. `Shell::call` cancels `self.rebuild_scheduler`, sets `self.last_outcome = Some(Outcome::Done("rebuild cancelled".to_owned()))` if a rebuild was active, leaves `Session` untouched, and returns `{ cancelled: true, generation: Some(gen) }`.
- **`UiSnapshot::rebuild` & `UiInfo::rebuild`:**
  - Add `pub rebuild: Option<RebuildProgress>` to `UiSnapshot` (`session/mod.rs`, defaulting to `None` in `UiSnapshot::default()` and existing struct literals) and `pub rebuild: Option<RebuildProgress>` to `UiInfo` (`session/builtin.rs`).
  - `Shell::ui_snapshot` populates `rebuild: self.rebuild_scheduler.progress().cloned()`.
- **Shell Pump & Status Bar (`shell/mod.rs`, `shell/status_bar.rs`):**
  - `Shell` owns `rebuild_scheduler: RebuildScheduler` and calls `self.pump_rebuild(cx)` inside `Shell::render` (and exposes a thin `pub fn pump_rebuild(&mut self, cx: &mut App)` or `pump_rebuild_events(&mut self)` helper for headless GPUI test steps when `frame_pump` is disabled):
    - On `RebuildCompletion { outcome: Ok(evaluated), elapsed_ms, .. }`:
      - Calls `self.session.apply_evaluated(evaluated)` (one undoable step, preserving previous document in `undo` stack).
      - Clears `pending_patch`, `source_edit`, `source_edit_dragging`, `task_preview`, sets `self.text_dirty = false`, refreshes clean `text_buffer`, sets `self.needs_fit = true`, updates `last_outcome = Some(Outcome::Done(format!("rebuilt {} features ({elapsed_ms} ms)", ...)))`.
    - On `RebuildCompletion { outcome: Err(RebuildError::Program(err)), .. }`:
      - Leaves the previous evaluated `Session` completely intact; sets `Outcome::Refused` and `RefusalCard`.
    - While `self.rebuild_scheduler.is_active()` and `self.frame_pump`, `Shell::render` calls `window.request_animation_frame()` so worker progress ticks and final completion render promptly without blocking the UI thread.
  - **`status_bar.rs` Rendering:**
    - Status bar height remains strictly `px(t.status_bar_height + 8.)` (`28 px`), chips remain `h(px(18.))`, text stays `t.text_caption` (`theme.rs` untouched).
    - When `self.rebuild_scheduler.is_active()` and `let Some(progress) = self.rebuild_scheduler.progress()`, render after `status:sketch` and before the `div().flex_1()` spacer:
      - `hairline()`
      - `status:rebuild`: `h(px(18.))`, `px_2()`, `bg(t.accent_soft)`, `text_color(t.accent_ink)`, `.min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()`, displaying e.g. `"Rebuild {completed}/{total} · {feature}"` (or `"Rebuild queued"` / `"Rebuild finalizing"`).
      - `status:rebuild_stop`: `named_command("status:rebuild_stop", "ui.rebuild_cancel", json!({}), ...)` with `h(px(18.))`, `px_2()`, `bg(t.chip)`, `border_1()`, `border_color(t.rule)`, `IconName::Square` / stop glyph + `"Stop"`, firing `ui.rebuild_cancel` on click or `system.press`.
    - When idle (`!self.rebuild_scheduler.is_active()`), `status:rebuild` and `status:rebuild_stop` are omitted cleanly (matching `status:sketch`), returning the status bar to idle without cluttering `1280×720`.
    - Also ensure `status:message` carries `.overflow_hidden()` alongside `.min_w_0().whitespace_nowrap().text_ellipsis()` so long outcomes never push `status:mode` at `1280×720`.

## 3. Multi-Resolution Invariants & 50-Body GPU Mesh-Generation Cache

- **Target Resolution & Scale Matrix (`shell_ux_wave12.rs` & Live Smoke QA):**
  - `1280×720` (`scale = 1.0`) in dark and light themes
  - `1440×900` (`scale = 1.0`) in dark and light themes
  - `3840×2160` (`1920×1080` logical at `scale = 2.0`, matching 2× HiDPI desktop display scaling; also verified at `3840×2160` logical when relevant) in dark and light themes
- **Measured Layout Invariants:**
  - Top chrome: `app_bar (32) + ribbon tabs (24) + ribbon tiles (56) = 112 px` token sum (`viewport.y == 122.0 px` logical including ribbon borders and padding).
  - Bottom chrome: `history (38 px) + status_bar (28 px) = 66 px` (`history.y + 38 == status.y`, `status.y + 28 == window.height`).
  - Dock bounds: `card:browser.width >= 148 px`, `panel:properties.width >= 148 px` (never collapsed).
  - Ribbon clipping: every rendered `ribbon:section:*` and visible `toolbar:*` handle fits strictly within the ribbon tiles vertical bounds (`<= 56 px` tile strip) across `Model`, `View`, and `Inspect` tabs.
  - Viewport usability: `viewport.height > 400.0 px` (`532 px` at `1280×720`, `712 px` at `1440×900`, `892 px` at `1920×1080` @ `2×`) and `viewport.width >= 400.0 px` (`~818 px` at `1280×720`).
  - Status bar ordering & non-overlap: `status:unit`, `status:source`, `status:revision`, `status:agent`, `status:undo`, `status:filter`, optional `status:sketch` / `status:rebuild` / `status:rebuild_stop`, `status:message`, `status:mode` stay strictly left-to-right non-overlapping within the `28 px` bar.
  - Zero HUD overlap: check pairwise disjointness of simultaneously mounted viewport HUD handles (`viewport:compass`, `nav:*` strip, `viewport_hud_stack` (`section:bar`, `measure:bar`, `explode:bar`), and active `task:banner` / `patch:bar` / `sketch:bar`) across `1280×720`, `1440×900`, and `3840×2160`. Any overlap discovered at `1280×720` during Wave 12B testing is resolved cleanly in `shell/viewport_hud.rs` / `shell/sketch.rs` without changing `theme.rs`.
- **50-Body GPU Mesh-Generation Cache Reuse (`gpu.rs`, `shell/canvas.rs`):**
  - `crates/cadio-app/src/gpu.rs`: add `pub fn generation(&self) -> u64 { self.generation }` on `Mesh`.
  - `crates/cadio-app/src/shell/canvas.rs`: add `pub fn gpu_mesh_generation(&self) -> Option<u64>` on `Shell` reading `self.gpu.as_ref().and_then(|gpu| gpu.uploaded.as_ref().map(|(_, mesh)| mesh.generation()))`.
  - In `Shell::gpu_prepare`, `gpu.uploaded` is keyed by `(gpu_scene_key(), density)`. Pure camera orbit (`view.orbit`, which preserves camera distance and therefore `Renderer::density`) and hover preselection (`select.hover_at` / `select.hover_entity`) leave both `gpu_scene_key()` and `density` invariant, so on a 50-body scene (`50` bodies built via `doc.create_body` / `doc.create_cylinder`), `Shell::gpu_mesh_generation()` remains strictly identical across repeated orbit and hover frames while `gpu_pick_passes` or highlights update normally; adding or modifying a body changes `gpu_scene_key()` and increments `gpu_mesh_generation()`.

## 4. Error & Unsupported Boundaries

- Blank or unparsable `text` passed to `ui.rebuild_async` refuses cleanly (`CommandError::Refused` / `CommandError::InvalidParams`) without incrementing `RebuildScheduler` generation or cancelling an unrelated active rebuild unless valid work is submitted.
- Unknown commands in `ui.rebuild_async { text }` fail validation (`program::validate`) before spawning background execution.
- Kernel or identity-mismatch failures during off-thread `replay_document_cancellable` preserve the active `Session` (`features`, `scene`, `revision`, `undo_depth`, `dirty`) untouched and surface the refusal reason cleanly.
- `delay_ms` values exceeding `5000` are capped deterministically at `MAX_REBUILD_DELAY_MS` (`5000 ms`).
- On hosts without a GPU adapter (`Shell::gpu` is `None`), `gpu_mesh_generation()` returns `None` cleanly and GPU mesh-generation assertions follow the existing adapter-availability pattern (`tests/gpu_modes.rs`).

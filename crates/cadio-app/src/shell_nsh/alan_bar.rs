//! Lightweight `⌘K` Alan floating command bar state, unified `/mnt/cadio` `aP` window bridge,
//! and lazy `alan-app-sdk` runtime attach.
//!
//! When Cadio desktop starts, it exposes a concurrent multi-client `cadio.ap.sock` at
//! `channel::run_dir()/cadio.ap.sock` (or the workbench's configured `agent_directory`) backed
//! by the single shared [`CadioApFs`] engine so BOTH internal `⌘K` `AlanRuntime` AND external
//! `alan` / `cadio agent ap --stdio` clients can mount `/mnt/cadio` concurrently.

use std::cell::RefCell;
#[cfg(any(unix, test))]
use std::path::{Path, PathBuf};
use std::rc::Rc;
#[cfg(unix)]
use std::thread;

#[cfg(unix)]
use alan_app_sdk::{AlanRuntime, AlanRuntimeConfig, AppEvent, MountAccess};
use nsh_core::element::{Signal, cleanup, effect, spawn};
#[cfg(unix)]
use tokio::sync::mpsc;

use super::state::Workbench;
use crate::agent::AgentCore;
#[cfg(any(unix, test))]
use crate::agent::ap_fs::{CadioApBackend, CadioApFs, serialize_catalog_json};
#[cfg(unix)]
use crate::agent::ap_server::{AP_SOCKET_NAME, ApRpc, ApServer, ApServerHandle};
#[cfg(any(unix, test))]
use crate::agent::ap_wire::ErrorCode;
#[cfg(unix)]
use crate::agent::channel;
#[cfg(any(unix, test))]
use crate::agent::journal::Entry;
#[cfg(any(unix, test))]
use crate::agent::{Request, Response};

/// Lifecycle phase of the lightweight `⌘K` Alan command bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AlanBarPhase {
    #[default]
    Idle,
    Connecting,
    Running,
    Done,
    Error,
}

/// Incremental status event streamed from the background `AlanRuntime` worker to the UI thread.
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AlanBarUpdate {
    Connected,
    TextDelta(String),
    ToolStarted {
        name: String,
        title: String,
    },
    ToolFinished {
        name: String,
        status: String,
    },
    TurnFinished {
        status: String,
        error: Option<String>,
    },
    Error(String),
}

/// UI-agnostic state for the `⌘K` floating Alan command bar (zero permanent viewport loss).
#[derive(Clone, Debug, Default)]
pub(super) struct AlanBarState {
    pub phase: AlanBarPhase,
    pub prompt: String,
    pub status_line: String,
    pub output_preview: String,
    pub pre_prompt_revision: Option<u64>,
    pub pre_prompt_undo_depth: Option<usize>,
    pub last_applied_revision: Option<u64>,
    pub target_origin: Option<(u64, u64)>,
    alan_undo_steps: usize,
    expected_revision: Option<u64>,
    human_intervened: bool,
    pending_submit: Option<String>,
    pending_stop: bool,
}

impl AlanBarState {
    /// Queue a natural-language intent for Alan, snapshotting the originating document,
    /// pre-prompt revision, and undo depth.
    pub(super) fn request_submit(
        &mut self,
        prompt: &str,
        current_revision: u64,
        undo_depth: usize,
        origin: (u64, u64),
    ) -> bool {
        if self.is_busy() {
            return false;
        }
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.phase = AlanBarPhase::Connecting;
        self.prompt = trimmed.to_owned();
        self.status_line = format!("Alan: preparing \"{}\"…", truncate(trimmed, 48));
        self.output_preview.clear();
        self.pre_prompt_revision = Some(current_revision);
        self.pre_prompt_undo_depth = Some(undo_depth);
        self.last_applied_revision = None;
        self.target_origin = Some(origin);
        self.alan_undo_steps = 0;
        self.expected_revision = Some(current_revision);
        self.human_intervened = false;
        self.pending_stop = false;
        self.pending_submit = Some(trimmed.to_owned());
        true
    }

    /// Record a mutation actually applied by Alan over `/mnt/cadio`. If unrelated edits
    /// intervened before this mutation, bulk rollback is disabled so human edits are preserved.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn record_alan_mutation(
        &mut self,
        before_revision: u64,
        after_revision: u64,
        before_undo_depth: usize,
        after_undo_depth: usize,
    ) {
        if self.expected_revision != Some(before_revision) {
            self.human_intervened = true;
            return;
        }
        if after_revision > before_revision && after_undo_depth > before_undo_depth {
            self.alan_undo_steps = self
                .alan_undo_steps
                .saturating_add(after_undo_depth.saturating_sub(before_undo_depth));
            self.expected_revision = Some(after_revision);
            self.last_applied_revision = Some(after_revision);
        }
    }

    pub(super) fn matches_origin(&self, current_origin: (u64, u64)) -> bool {
        self.target_origin == Some(current_origin)
    }

    /// Whether `/mnt/cadio` operations are currently permitted against `current_origin`.
    ///
    /// While an in-window `⌘K` turn is actively running (`is_busy()`), switching to another
    /// document tab blocks in-flight reads/writes from mutating the wrong tab. Once the turn
    /// finishes, `target_origin` is still retained for undo tracking (`matches_origin`), while
    /// external `alan` clients mounting `cadio.ap.sock` may again operate on any active document.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn allows_ap_origin(&self, current_origin: (u64, u64)) -> bool {
        if !self.is_busy() {
            return true;
        }
        self.target_origin
            .is_none_or(|pinned| pinned == current_origin)
    }

    pub(super) fn take_pending_submit(&mut self) -> Option<String> {
        self.pending_submit.take()
    }

    pub(super) fn request_stop(&mut self) {
        if matches!(self.phase, AlanBarPhase::Connecting | AlanBarPhase::Running) {
            self.pending_stop = true;
            self.status_line = "Alan: stopping…".to_owned();
        }
    }

    pub(super) fn take_pending_stop(&mut self) -> bool {
        std::mem::replace(&mut self.pending_stop, false)
    }

    pub(super) fn is_busy(&self) -> bool {
        matches!(self.phase, AlanBarPhase::Connecting | AlanBarPhase::Running)
    }

    /// Apply one streamed runtime event onto the compact command-bar state.
    pub(super) fn apply_update(&mut self, update: AlanBarUpdate, current_revision: u64) {
        match update {
            AlanBarUpdate::Connected => {
                if self.phase == AlanBarPhase::Connecting {
                    self.phase = AlanBarPhase::Running;
                    self.status_line = "Agent: planning patch…".to_owned();
                }
            }
            AlanBarUpdate::TextDelta(chunk) => {
                if self.phase == AlanBarPhase::Connecting {
                    self.phase = AlanBarPhase::Running;
                }
                self.output_preview.push_str(&chunk);
                if self.output_preview.len() > 240 {
                    let keep_from = self
                        .output_preview
                        .char_indices()
                        .rev()
                        .nth(200)
                        .map_or(0, |(idx, _)| idx);
                    self.output_preview.drain(..keep_from);
                }
            }
            AlanBarUpdate::ToolStarted { name, title } => {
                self.phase = AlanBarPhase::Running;
                let detail = if title.is_empty() { name } else { title };
                self.status_line = format!("Alan: {}…", truncate(&detail, 56));
            }
            AlanBarUpdate::ToolFinished { name, status } => {
                self.status_line = format!("Alan: {name} ({status})");
            }
            AlanBarUpdate::TurnFinished { status, error } => {
                if let Some(err) = error {
                    self.phase = AlanBarPhase::Error;
                    self.status_line = format!("Alan error: {}", truncate(&err, 72));
                } else if status == "cancelled" {
                    self.phase = AlanBarPhase::Idle;
                    self.status_line = "Alan: stopped".to_owned();
                } else {
                    self.phase = AlanBarPhase::Done;
                    if self.expected_revision != Some(current_revision) {
                        self.human_intervened = true;
                    }
                    if let Some(before) = self.pre_prompt_revision
                        && let Some(applied) = self.last_applied_revision
                        && applied > before
                    {
                        self.status_line =
                            format!("Alan applied changes (rev {before} → {applied})");
                    } else {
                        self.status_line = "Alan finished (no document changes)".to_owned();
                    }
                }
            }
            AlanBarUpdate::Error(message) => {
                self.phase = AlanBarPhase::Error;
                self.status_line = format!("Alan: {}", truncate(&message, 80));
            }
        }
    }

    /// Whether one-click Undo Alan is available (turn has completed, Alan actually produced edits
    /// on the originating document, and no unrelated human edit intervened).
    pub(super) fn can_undo(
        &self,
        current_revision: u64,
        current_undo_depth: usize,
        current_origin: (u64, u64),
    ) -> bool {
        if self.is_busy()
            || self.human_intervened
            || self.alan_undo_steps == 0
            || !self.matches_origin(current_origin)
        {
            return false;
        }
        let Some(target_depth) = self.pre_prompt_undo_depth else {
            return false;
        };
        current_undo_depth == target_depth.saturating_add(self.alan_undo_steps)
            && self.last_applied_revision == Some(current_revision)
    }

    /// Number of Alan-owned undo steps to roll back.
    pub(super) fn rollback_steps(
        &self,
        current_revision: u64,
        current_undo_depth: usize,
        current_origin: (u64, u64),
    ) -> usize {
        if !self.can_undo(current_revision, current_undo_depth, current_origin) {
            return 0;
        }
        self.alan_undo_steps
    }

    pub(super) fn mark_undone(&mut self, restored_revision: u64) {
        self.phase = AlanBarPhase::Idle;
        self.pre_prompt_revision = None;
        self.pre_prompt_undo_depth = None;
        self.last_applied_revision = None;
        self.target_origin = None;
        self.alan_undo_steps = 0;
        self.expected_revision = None;
        self.human_intervened = false;
        self.status_line = format!("Undid Alan changes (rev {restored_revision})");
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let single_line: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if single_line.chars().count() <= max_chars {
        single_line
    } else {
        let prefix: String = single_line.chars().take(max_chars).collect();
        format!("{prefix}…")
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
enum WorkerCommand {
    Submit {
        prompt: String,
        revision: u64,
    },
    Stop,
    #[cfg(unix)]
    Shutdown,
}

/// Live `Workbench` backend adapter for the single shared [`CadioApFs`].
#[cfg(any(unix, test))]
struct WindowApBackend {
    workbench: Rc<RefCell<Workbench>>,
    core: Rc<RefCell<AgentCore>>,
}

#[cfg(any(unix, test))]
impl WindowApBackend {
    fn new(workbench: Rc<RefCell<Workbench>>, core: Rc<RefCell<AgentCore>>) -> Self {
        Self { workbench, core }
    }
}

#[cfg(any(unix, test))]
impl CadioApBackend for WindowApBackend {
    fn revision(&self) -> u64 {
        self.workbench.borrow().session().revision()
    }

    fn undo_depth(&self) -> usize {
        self.workbench.borrow().session().undo_depth()
    }

    fn journal_sequence(&self) -> u64 {
        self.core
            .borrow()
            .journal()
            .first()
            .map_or(0, |entry| entry.sequence)
    }

    fn journal_chronological(&self) -> Vec<Entry> {
        let mut entries = self.core.borrow().journal();
        entries.reverse();
        entries
    }

    fn observe(&mut self, id: &str, params: serde_json::Value) -> Response {
        match self.workbench.borrow_mut().call(id, params) {
            Ok(out) => Response::ok(out.result),
            Err(err) => Response::error(err.to_json()),
        }
    }

    fn call(&mut self, request: Request) -> Response {
        let mut core = self.core.borrow_mut();
        self.workbench.borrow_mut().answer_agent(&mut core, request)
    }

    fn commands_catalog_json(&self) -> Result<Vec<u8>, ErrorCode> {
        let wb = self.workbench.borrow();
        serialize_catalog_json(&wb.registry)
    }

    fn fallback_allow_paths(&self) -> Vec<PathBuf> {
        let wb = self.workbench.borrow();
        wb.session()
            .path()
            .and_then(|path| Path::new(path).parent().map(Path::to_path_buf))
            .into_iter()
            .collect()
    }

    fn origin_read_allowed(&self) -> bool {
        let wb = self.workbench.borrow();
        wb.alan_bar.allows_ap_origin(wb.document_origin())
    }

    fn origin_stale_response(&self) -> Option<Response> {
        let wb = self.workbench.borrow();
        if wb.alan_bar.allows_ap_origin(wb.document_origin()) {
            None
        } else {
            Some(Response::refused(
                "stale_document",
                "active document tab changed since Alan prompt started; nothing was applied",
            ))
        }
    }

    fn on_write_completed(&mut self, before_rev: u64, before_undo: usize, ok: bool) {
        if !ok {
            return;
        }
        let mut wb = self.workbench.borrow_mut();
        let after_rev = wb.session().revision();
        let after_undo = wb.session().undo_depth();
        wb.alan_bar
            .record_alan_mutation(before_rev, after_rev, before_undo, after_undo);
    }
}

#[cfg(unix)]
struct AlanWorker {
    /// Fallback per-window socket listener when the shared `cadio.ap.sock` could not be bound.
    /// Dropped BEFORE joining `thread` so in-flight `/mnt/cadio` calls unblock immediately instead
    /// of stalling UI shutdown for 5 seconds.
    ap_listener: Option<ApServerHandle>,
    cmd_tx: async_channel::Sender<WorkerCommand>,
    thread: Option<thread::JoinHandle<()>>,
}

#[cfg(not(unix))]
struct AlanWorker {
    cmd_tx: async_channel::Sender<WorkerCommand>,
}

#[cfg(not(unix))]
impl AlanWorker {
    fn spawn(_update_tx: async_channel::Sender<AlanBarUpdate>) -> std::io::Result<Self> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "embedded Alan host runtime is currently available on Unix only; use `cadio agent` or `cadio mcp` on Windows",
        ))
    }
}

#[cfg(unix)]
impl AlanWorker {
    fn spawn(
        ap_socket: PathBuf,
        owned_listener: Option<ApServerHandle>,
        update_tx: async_channel::Sender<AlanBarUpdate>,
    ) -> std::io::Result<Self> {
        let (cmd_tx, cmd_rx) = async_channel::bounded::<WorkerCommand>(16);
        let thread = thread::Builder::new()
            .name("cadio-alan-runtime".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                else {
                    let _ = update_tx.send_blocking(AlanBarUpdate::Error(
                        "failed to initialize async runtime".to_owned(),
                    ));
                    return;
                };
                rt.block_on(async move {
                    let mut config = AlanRuntimeConfig::for_app("cadio")
                        .with_mount("/mnt/cadio", &ap_socket, MountAccess::ReadWrite)
                        .with_ephemeral(true);
                    if let Some(bundled) = bundled_alan_path() {
                        config = config.with_bundled_alan(bundled);
                    }
                    let runtime = match AlanRuntime::spawn(config).await {
                        Ok(rt) => rt,
                        Err(err) => {
                            let _ = update_tx.try_send(AlanBarUpdate::Error(format!(
                                "could not start alan host serve: {err}"
                            )));
                            return;
                        }
                    };
                    let _ = update_tx.try_send(AlanBarUpdate::Connected);
                    let mut stream = match runtime.client().event_stream().await {
                        Ok(stream) => stream,
                        Err(err) => {
                            let _ = update_tx.try_send(AlanBarUpdate::Error(format!(
                                "could not attach event stream: {err}"
                            )));
                            let _ = runtime.shutdown().await;
                            return;
                        }
                    };
                    loop {
                        tokio::select! {
                            cmd = cmd_rx.recv() => {
                                match cmd {
                                    Ok(WorkerCommand::Submit { prompt, revision }) => {
                                        let framed = format!(
                                            "Cadio live session is mounted at /mnt/cadio (current revision {revision}). \
                                             Inspect /mnt/cadio/doc/tree.json, /mnt/cadio/doc/report.json, or \
                                             /mnt/cadio/commands/catalog.json and apply changes via /mnt/cadio/plan/run \
                                             or /mnt/cadio/ctl with if_revision={revision}.\n\nUser request: {prompt}"
                                        );
                                        if let Err(err) = runtime.client().submit_text(&framed).await {
                                            let _ = update_tx.try_send(AlanBarUpdate::Error(
                                                format!("submit failed: {err}"),
                                            ));
                                        }
                                    }
                                    Ok(WorkerCommand::Stop) => {
                                        let _ = runtime.client().interrupt(None).await;
                                    }
                                    Ok(WorkerCommand::Shutdown) | Err(_) => break,
                                }
                            }
                            ev_res = stream.next_event() => {
                                let ev = match ev_res {
                                    Ok(ev) => ev,
                                    Err(err) => {
                                        let _ = update_tx.try_send(AlanBarUpdate::Error(format!(
                                            "event stream disconnected: {err}"
                                        )));
                                        break;
                                    }
                                };
                                let mapped = match ev {
                                    AppEvent::TextDelta { chunk, .. } if !chunk.is_empty() => {
                                        Some(AlanBarUpdate::TextDelta(chunk))
                                    }
                                    AppEvent::ToolStarted { name, title, .. } => {
                                        Some(AlanBarUpdate::ToolStarted { name, title })
                                    }
                                    AppEvent::ToolFinished { name, status, .. } => {
                                        Some(AlanBarUpdate::ToolFinished { name, status })
                                    }
                                    AppEvent::TurnFinished { status, error, .. } => {
                                        Some(AlanBarUpdate::TurnFinished { status, error })
                                    }
                                    AppEvent::Error { message, .. } => {
                                        Some(AlanBarUpdate::Error(message))
                                    }
                                    _ => None,
                                };
                                if let Some(update) = mapped {
                                    let _ = update_tx.try_send(update);
                                }
                            }
                        }
                    }
                    let _ = runtime.shutdown().await;
                });
            })?;
        Ok(Self {
            ap_listener: owned_listener,
            cmd_tx,
            thread: Some(thread),
        })
    }
}

#[cfg(unix)]
impl Drop for AlanWorker {
    fn drop(&mut self) {
        // Close any owned aP socket listener FIRST so in-flight `/mnt/cadio` RPCs immediately
        // terminate and cannot deadlock the UI thread while joining `AlanWorker::thread`.
        drop(self.ap_listener.take());
        let _ = self.cmd_tx.try_send(WorkerCommand::Shutdown);
        self.cmd_tx.close();
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(unix)]
fn spawn_ap_pump(
    mut rpc_rx: mpsc::Receiver<ApRpc>,
    ap_fs: Rc<RefCell<CadioApFs<WindowApBackend>>>,
    changed: Signal<u64>,
) {
    let _task = spawn(async move {
        while let Some(rpc) = rpc_rx.recv().await {
            let result = ap_fs.borrow_mut().handle(rpc.request);
            let _ = rpc.reply.send(result);
            changed.update(|v| *v = v.wrapping_add(1));
        }
    });
}

#[cfg(unix)]
fn open_fallback_window_ap(
    ap_fs: Rc<RefCell<CadioApFs<WindowApBackend>>>,
    changed: Signal<u64>,
) -> std::io::Result<(PathBuf, ApServerHandle)> {
    static NEXT_FALLBACK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT_FALLBACK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = Path::new("/tmp").join(format!("cadio-ap-win-{}-{seq}", std::process::id()));
    let (handle, rpc_rx) = ApServer::spawn_channel_in(&dir)?;
    let handle = handle.with_owned_dir(dir);
    let socket = handle.socket().to_path_buf();
    spawn_ap_pump(rpc_rx, ap_fs, changed);
    Ok((socket, handle))
}

/// Mount Cadio's discoverable `/mnt/cadio` `aP` FileServer (`cadio.ap.sock`) and lazy `⌘K` Alan
/// bridge onto the NSH workbench, sharing the window's `AgentCore`.
pub(super) fn mount(
    workbench: Rc<RefCell<Workbench>>,
    core: Rc<RefCell<AgentCore>>,
    changed: Signal<u64>,
) {
    let (update_tx, update_rx) = async_channel::unbounded::<AlanBarUpdate>();
    let worker: Rc<RefCell<Option<AlanWorker>>> = Rc::new(RefCell::new(None));
    #[cfg(not(unix))]
    let _ = core;
    #[cfg(unix)]
    let ap_fs = Rc::new(RefCell::new(CadioApFs::with_backend(WindowApBackend::new(
        workbench.clone(),
        core,
    ))));

    // Expose the live desktop window at `channel::run_dir()/cadio.ap.sock` (or the test
    // workbench's isolated `agent_directory`) by default so external `alan` and internal `⌘K`
    // can share `/mnt/cadio` concurrently.
    #[cfg(unix)]
    let shared_listener: Rc<RefCell<Option<ApServerHandle>>> = Rc::new(RefCell::new(None));
    #[cfg(unix)]
    {
        let ap_dir = workbench
            .borrow()
            .agent_directory
            .clone()
            .or_else(|| channel::run_dir().ok());
        if let Some(dir) = ap_dir {
            match ApServer::spawn_channel_in(&dir) {
                Ok((handle, rpc_rx)) => {
                    spawn_ap_pump(rpc_rx, ap_fs.clone(), changed);
                    *shared_listener.borrow_mut() = Some(handle);
                }
                Err(err) => {
                    tracing::warn!(
                        target: "cadio::alan_bar",
                        path = %dir.join(AP_SOCKET_NAME).display(),
                        %err,
                        "could not bind discoverable cadio.ap.sock on startup"
                    );
                }
            }
        }
    }

    // Pump streamed Alan runtime events onto `workbench.alan_bar`.
    let wb_upd = workbench.clone();
    let _upd_task = spawn(async move {
        while let Ok(update) = update_rx.recv().await {
            let mut wb = wb_upd.borrow_mut();
            let rev = wb.session().revision();
            wb.alan_bar.apply_update(update, rev);
            drop(wb);
            changed.update(|v| *v = v.wrapping_add(1));
        }
    });

    // CRITICAL shutdown ordering (Finding #4): shut down the shared `aP` listener FIRST so any
    // in-flight `/mnt/cadio` request unblocks immediately before `AlanWorker::drop` joins.
    #[cfg(unix)]
    let close_shared = shared_listener.clone();
    let close_worker = worker.clone();
    cleanup(move || {
        #[cfg(unix)]
        close_shared.borrow_mut().take();
        close_worker.borrow_mut().take();
    });

    let attach = std::cell::Cell::new(std::env::var("CADIO_ALAN").as_deref() == Ok("1"));
    if attach.get() {
        let mut wb = workbench.borrow_mut();
        wb.alan_bar.target_origin = Some(wb.document_origin());
    }
    effect(move || {
        changed.get();
        let (pending_submit, pending_stop, revision) = {
            let mut wb = workbench.borrow_mut();
            (
                wb.alan_bar.take_pending_submit(),
                wb.alan_bar.take_pending_stop(),
                wb.session().revision(),
            )
        };
        if attach.replace(false) || pending_submit.is_some() {
            let mut slot = worker.borrow_mut();
            // Drop any dead worker whose async startup failed so the next submission retries cleanly.
            if slot.as_ref().is_some_and(|w| w.cmd_tx.is_closed()) {
                *slot = None;
            }
            if slot.is_none() {
                #[cfg(unix)]
                let spawned = {
                    let target = if let Some(shared) = shared_listener.borrow().as_ref() {
                        Ok((shared.socket().to_path_buf(), None))
                    } else {
                        open_fallback_window_ap(ap_fs.clone(), changed)
                            .map(|(sock, handle)| (sock, Some(handle)))
                    };
                    target
                        .and_then(|(sock, owned)| AlanWorker::spawn(sock, owned, update_tx.clone()))
                };
                #[cfg(not(unix))]
                let spawned = AlanWorker::spawn(update_tx.clone());
                match spawned {
                    Ok(w) => *slot = Some(w),
                    Err(err) => {
                        let mut wb = workbench.borrow_mut();
                        let rev = wb.session().revision();
                        wb.alan_bar
                            .apply_update(AlanBarUpdate::Error(err.to_string()), rev);
                        return;
                    }
                }
            }
            if let Some(prompt) = pending_submit
                && let Some(w) = slot.as_ref()
                && w.cmd_tx
                    .try_send(WorkerCommand::Submit { prompt, revision })
                    .is_err()
            {
                *slot = None;
                let mut wb = workbench.borrow_mut();
                let rev = wb.session().revision();
                wb.alan_bar.apply_update(
                    AlanBarUpdate::Error("Alan worker disconnected; retry submission".to_owned()),
                    rev,
                );
            }
        }
        if pending_stop {
            let mut slot = worker.borrow_mut();
            if let Some(w) = slot.as_ref()
                && w.cmd_tx.try_send(WorkerCommand::Stop).is_err()
            {
                *slot = None;
            }
        }
    });
}

#[cfg(unix)]
fn bundled_alan_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
    bundled_alan_path_for_exe(&resolved)
}

#[cfg(any(unix, test))]
fn bundled_alan_path_for_exe(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    let contents_dir = macos_dir.parent()?;
    Some(contents_dir.join("Resources").join("bin").join("alan"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::ap_wire::{ApRequest, ApResponse, Fid, OpenMode};
    use serde_json::json;

    #[test]
    fn alan_bar_state_tracks_submission_streaming_and_one_click_undo() {
        let origin = (1, 1);
        let mut bar = AlanBarState::default();
        assert!(!bar.request_submit("   ", 0, 0, origin));
        assert!(bar.request_submit("create a 20x10x10 plate", 0, 0, origin));
        assert_eq!(bar.phase, AlanBarPhase::Connecting);
        assert_eq!(
            bar.take_pending_submit().as_deref(),
            Some("create a 20x10x10 plate")
        );

        bar.apply_update(AlanBarUpdate::Connected, 0);
        assert_eq!(bar.phase, AlanBarPhase::Running);

        bar.apply_update(
            AlanBarUpdate::ToolStarted {
                name: "plan.run".to_owned(),
                title: "Run modeling plan".to_owned(),
            },
            0,
        );
        assert!(bar.status_line.contains("Run modeling plan"));

        // Alan explicitly applies a 2-step mutation (rev 0 -> 2, undo 0 -> 2).
        bar.record_alan_mutation(0, 2, 0, 2);
        // Undo Alan must stay disabled while the turn is still running.
        assert!(!bar.can_undo(2, 2, origin));
        assert_eq!(bar.rollback_steps(2, 2, origin), 0);

        bar.apply_update(
            AlanBarUpdate::TurnFinished {
                status: "completed".to_owned(),
                error: None,
            },
            2,
        );
        assert_eq!(bar.phase, AlanBarPhase::Done);
        assert!(bar.can_undo(2, 2, origin));
        assert_eq!(bar.rollback_steps(2, 2, origin), 2);

        // Switching tabs disables undo on a different document origin.
        assert!(!bar.can_undo(2, 2, (2, 1)));
        assert_eq!(bar.rollback_steps(2, 2, (2, 1)), 0);

        // If the human makes a newer edit (rev -> 3), Alan one-click undo must not clobber it.
        assert!(!bar.can_undo(3, 3, origin));
        assert_eq!(bar.rollback_steps(3, 3, origin), 0);

        bar.mark_undone(0);
        assert_eq!(bar.phase, AlanBarPhase::Idle);
        assert!(!bar.can_undo(0, 0, origin));
    }

    #[test]
    fn intervening_human_edit_during_turn_disables_bulk_alan_undo() {
        let origin = (1, 1);
        let mut bar = AlanBarState::default();
        assert!(bar.request_submit("add a hole", 0, 0, origin));
        bar.apply_update(AlanBarUpdate::Connected, 0);

        // Human edits while Alan is running (rev 0 -> 1); Alan makes no mutation (refused).
        bar.apply_update(
            AlanBarUpdate::TurnFinished {
                status: "completed".to_owned(),
                error: None,
            },
            1,
        );
        assert!(!bar.can_undo(1, 1, origin));
        assert_eq!(bar.rollback_steps(1, 1, origin), 0);

        // Even if Alan later mutated after an intervening human edit, bulk undo stays disabled.
        assert!(bar.request_submit("add fillet", 1, 1, origin));
        bar.record_alan_mutation(2, 3, 2, 3);
        bar.apply_update(
            AlanBarUpdate::TurnFinished {
                status: "completed".to_owned(),
                error: None,
            },
            3,
        );
        assert!(!bar.can_undo(3, 3, origin));
    }

    #[test]
    fn tab_switch_rejects_in_flight_alan_document_reads_and_writes() {
        let wb = Rc::new(RefCell::new(Workbench::at_start()));
        let origin_a = wb.borrow().document_origin();
        assert!(
            wb.borrow_mut()
                .alan_bar
                .request_submit("make a box", 0, 0, origin_a)
        );

        // Open a second tab so active document origin changes to B.
        wb.borrow_mut()
            .call("ui.new_tab", json!({}))
            .expect("new tab");
        assert_ne!(wb.borrow().document_origin(), origin_a);

        let mut ap = CadioApFs::with_backend(WindowApBackend::new(
            wb.clone(),
            Rc::new(RefCell::new(AgentCore::new())),
        ));
        let rev_fid = Fid(10);
        ap.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: rev_fid,
            names: vec!["doc".to_owned(), "revision".to_owned()],
        })
        .expect("walk rev");
        assert_eq!(
            ap.handle(ApRequest::Open {
                fid: rev_fid,
                mode: OpenMode::Read,
            }),
            Err(ErrorCode::NoAccess)
        );

        let ctl_fid = Fid(11);
        ap.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: ctl_fid,
            names: vec!["ctl".to_owned()],
        })
        .expect("walk ctl");
        ap.handle(ApRequest::Open {
            fid: ctl_fid,
            mode: OpenMode::ReadWrite,
        })
        .expect("open ctl");
        ap.handle(ApRequest::Write {
            fid: ctl_fid,
            offset: 0,
            data: br#"{"id":"doc.create_body","params":{"width":10,"height":10,"below":5,"above":5},"if_revision":0}"#.to_vec(),
        })
        .expect("write ctl");
        let ApResponse::Read { data } = ap
            .handle(ApRequest::Read {
                fid: ctl_fid,
                offset: 0,
                count: 4096,
            })
            .expect("read ctl refusal")
        else {
            unreachable!();
        };
        let resp: serde_json::Value = serde_json::from_slice(&data).expect("json");
        assert_eq!(resp["ok"], false);
        assert_eq!(resp["error"]["kind"], "stale_document");
        assert_eq!(wb.borrow().session().revision(), 0);
    }

    #[test]
    fn request_submit_rejects_overlapping_submission_while_busy() {
        let origin_a = (1, 1);
        let origin_b = (2, 1);
        let mut bar = AlanBarState::default();
        assert!(bar.request_submit("first prompt", 0, 0, origin_a));
        assert_eq!(bar.target_origin, Some(origin_a));

        // Second submission while Connecting/Running must be rejected without overwriting origin_a.
        assert!(!bar.request_submit("second prompt", 0, 0, origin_b));
        assert_eq!(bar.target_origin, Some(origin_a));
        assert_eq!(bar.prompt, "first prompt");

        bar.apply_update(AlanBarUpdate::Connected, 0);
        assert!(!bar.request_submit("third prompt", 0, 0, origin_b));
        assert_eq!(bar.target_origin, Some(origin_a));
    }

    #[cfg(unix)]
    #[test]
    fn alan_worker_drop_closes_ap_listener_before_joining_thread_and_removes_temp_dir() {
        let dir = Path::new("/tmp").join(format!("cadio-ap-drop-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (handle, _rpc_rx) = ApServer::spawn_channel_in(&dir).expect("spawn ap");
        let sock = handle.socket().to_path_buf();
        let handle = handle.with_owned_dir(dir.clone());
        assert!(sock.exists());

        // Simulate a worker thread blocked on an active client reading from `sock`.
        let sock_for_worker = sock.clone();
        let (cmd_tx, _cmd_rx) = async_channel::bounded::<WorkerCommand>(4);
        let thread = thread::spawn(move || {
            let mut client = crate::agent::ApClient::connect(&sock_for_worker).expect("connect");
            // This read blocks until the listener shuts down; if `AlanWorker::drop` joined
            // before dropping `ap_listener`, this would deadlock!
            let _ = client.call(ApRequest::Stat { fid: Fid::ROOT });
        });
        // Give the client a moment to connect and queue its RPC.
        thread::sleep(std::time::Duration::from_millis(40));

        let started = std::time::Instant::now();
        let worker = AlanWorker {
            ap_listener: Some(handle),
            cmd_tx,
            thread: Some(thread),
        };
        drop(worker);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "AlanWorker::drop must close ap_listener before joining thread (no 5s deadlock)"
        );
        assert!(!sock.exists(), "socket must be unlinked on drop");
        assert!(!dir.exists(), "empty temp socket directory must be removed");
    }

    #[test]
    fn bundled_alan_path_resolves_app_bundle_resources_bin() {
        let exe = PathBuf::from("/Applications/Cadio.app/Contents/MacOS/cadio");
        assert_eq!(
            bundled_alan_path_for_exe(&exe),
            Some(
                PathBuf::from("/Applications/Cadio.app/Contents")
                    .join("Resources")
                    .join("bin")
                    .join("alan")
            )
        );
    }

    #[test]
    fn ap_origin_pin_only_restricts_during_active_in_window_turn() {
        let tab_a = (1, 10);
        let tab_b = (2, 20);
        let mut bar = AlanBarState::default();
        assert!(bar.allows_ap_origin(tab_a));
        assert!(bar.allows_ap_origin(tab_b));

        assert!(bar.request_submit("add rib", 0, 0, tab_a));
        assert!(bar.is_busy());
        assert!(bar.allows_ap_origin(tab_a));
        assert!(
            !bar.allows_ap_origin(tab_b),
            "active in-window turn on tab A must reject tab B"
        );

        bar.record_alan_mutation(0, 1, 0, 1);
        bar.apply_update(
            AlanBarUpdate::TurnFinished {
                status: "completed".to_owned(),
                error: None,
            },
            1,
        );
        assert!(!bar.is_busy());
        assert!(
            bar.matches_origin(tab_a),
            "completed turn must retain target_origin for undo"
        );
        assert!(
            bar.allows_ap_origin(tab_b),
            "external aP clients on tab B must not stay blocked after tab A turn finishes"
        );
    }
}

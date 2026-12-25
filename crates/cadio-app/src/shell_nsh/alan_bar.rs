//! Lightweight `⌘K` Alan floating command bar state, live `/mnt/cadio` `aP` window bridge,
//! and lazy `alan-app-sdk` runtime attach (Phase 2 of `expose-cadio-ap-fileserver`).
//!
//! By default `cadio.ap.sock` and `AlanRuntime`
//! (`alan host serve --app-id cadio --mount /mnt/cadio=<sock>:rw`) start lazily on the
//! first user intent submitted from the `⌘K` floating command bar and tear down cleanly
//! when the window closes. `CADIO_ALAN=1` opens the same mount at startup
//! for typed commands without submitting a prompt.

use std::cell::RefCell;
use std::collections::BTreeMap;
#[cfg(unix)]
use std::io::BufReader;
#[cfg(unix)]
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::rc::Rc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
#[cfg(unix)]
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::thread;
#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use alan_app_sdk::{AlanRuntime, AlanRuntimeConfig, AppEvent, MountAccess};
use nsh_core::element::{Signal, cleanup, effect, spawn};
use serde_json::json;

use super::state::Workbench;
#[cfg(unix)]
use crate::agent::LocalStream;
use crate::agent::ap_fs::{
    CtlRequest, DEFAULT_CAPTURE_HEIGHT, DEFAULT_CAPTURE_WIDTH, MAX_READ_CHUNK_BYTES,
};
#[cfg(unix)]
use crate::agent::ap_server::ApServer;
use crate::agent::ap_wire::{
    ApRequest, ApResponse, ErrorCode, Fid, FileKind, MAX_WIRE_FRAME_BYTES, OpenMode, Qid, Stat,
};
#[cfg(unix)]
use crate::agent::ap_wire::{WireResponseFrame, read_request_frame, write_response_frame};
use crate::agent::policy::intersect_allow_paths;
use crate::agent::{AgentCore, Request, Response};
use crate::session::plan::Plan;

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

#[cfg_attr(not(unix), allow(dead_code))]
enum ApMessage {
    Call {
        request: ApRequest,
        reply: mpsc::Sender<Result<ApResponse, ErrorCode>>,
    },
    #[cfg(unix)]
    Reset,
}

#[cfg(unix)]
struct WindowApListener {
    socket: PathBuf,
    active: Arc<AtomicBool>,
    active_stream: Arc<Mutex<Option<LocalStream>>>,
    thread: Option<thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl WindowApListener {
    fn open(sender: async_channel::Sender<ApMessage>) -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("cadio-ap-win-{}", std::process::id()));
        let server = ApServer::open_in(&dir)?;
        let socket = server.socket().to_path_buf();
        let active = Arc::new(AtomicBool::new(true));
        let active_stream = Arc::new(Mutex::new(None::<LocalStream>));
        let running = active.clone();
        let stream_slot = active_stream.clone();
        let thread = thread::Builder::new()
            .name("cadio-window-ap".into())
            .spawn(move || {
                while running.load(Ordering::Acquire) {
                    let Ok(mut stream) = server.accept() else {
                        break;
                    };
                    if !running.load(Ordering::Acquire) {
                        let _ = stream.shutdown(Shutdown::Both);
                        break;
                    }
                    let Ok(clone) = stream.try_clone() else {
                        continue;
                    };
                    if let Ok(shutdown_handle) = stream.try_clone() {
                        *stream_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(shutdown_handle);
                    }
                    let mut reader = BufReader::new(clone);
                    while running.load(Ordering::Acquire) {
                        let Ok(Some(frame)) = read_request_frame(&mut reader) else {
                            break;
                        };
                        let (reply_tx, reply_rx) = mpsc::channel();
                        if sender
                            .send_blocking(ApMessage::Call {
                                request: frame.request,
                                reply: reply_tx,
                            })
                            .is_err()
                        {
                            break;
                        }
                        let result = loop {
                            if !running.load(Ordering::Acquire) {
                                break None;
                            }
                            match reply_rx.recv_timeout(Duration::from_millis(25)) {
                                Ok(res) => break Some(res),
                                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                            }
                        };
                        let Some(result) = result else {
                            break;
                        };
                        let response = WireResponseFrame::from_result(frame.tag, result);
                        if write_response_frame(&mut stream, &response).is_err() {
                            break;
                        }
                    }
                    *stream_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let _ = sender.send_blocking(ApMessage::Reset);
                }
                server.close();
            })?;
        Ok(Self {
            socket,
            active,
            active_stream,
            thread: Some(thread),
        })
    }
}

#[cfg(unix)]
impl Drop for WindowApListener {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        if let Some(stream) = self
            .active_stream
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
        let _ = LocalStream::connect(&self.socket);
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

#[cfg(unix)]
struct AlanWorker {
    _ap_listener: WindowApListener,
    cmd_tx: async_channel::Sender<WorkerCommand>,
    thread: Option<thread::JoinHandle<()>>,
}

#[cfg(not(unix))]
struct AlanWorker {
    cmd_tx: async_channel::Sender<WorkerCommand>,
}

#[cfg(not(unix))]
impl AlanWorker {
    fn spawn(
        _ap_tx: async_channel::Sender<ApMessage>,
        _update_tx: async_channel::Sender<AlanBarUpdate>,
    ) -> std::io::Result<Self> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "embedded Alan host runtime is currently available on Unix only; use `cadio agent` or `cadio mcp` on Windows",
        ))
    }
}

#[cfg(unix)]
impl AlanWorker {
    fn spawn(
        ap_tx: async_channel::Sender<ApMessage>,
        update_tx: async_channel::Sender<AlanBarUpdate>,
    ) -> std::io::Result<Self> {
        let ap_listener = WindowApListener::open(ap_tx)?;
        let ap_socket = ap_listener.socket.clone();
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
                                             Inspect /mnt/cadio/doc/tree.json or /mnt/cadio/doc/report.json and apply changes \
                                             via /mnt/cadio/plan/run or /mnt/cadio/ctl with if_revision={revision}.\n\nUser request: {prompt}"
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
            _ap_listener: ap_listener,
            cmd_tx,
            thread: Some(thread),
        })
    }
}

#[cfg(unix)]
impl Drop for AlanWorker {
    fn drop(&mut self) {
        let _ = self.cmd_tx.try_send(WorkerCommand::Shutdown);
        self.cmd_tx.close();
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

/// UI-thread `/mnt/cadio` `aP` state dispatching directly against the live `Workbench`.
struct WindowApState {
    core: Rc<RefCell<AgentCore>>,
    root_allow: Vec<PathBuf>,
    fids: BTreeMap<Fid, WindowFidState>,
    last_ctl: Vec<u8>,
    last_plan: Vec<u8>,
    state_generation: u32,
    last_seen_revision: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeId {
    Root,
    DocDir,
    DocRevision,
    DocTree,
    DocReport,
    ViewDir,
    ViewCapture,
    PlanDir,
    PlanRun,
    Ctl,
    Journal,
}

impl NodeId {
    fn path_num(self) -> u64 {
        match self {
            Self::Root => 0,
            Self::DocDir => 1,
            Self::DocRevision => 2,
            Self::DocTree => 3,
            Self::DocReport => 4,
            Self::ViewDir => 5,
            Self::ViewCapture => 6,
            Self::PlanDir => 7,
            Self::PlanRun => 8,
            Self::Ctl => 9,
            Self::Journal => 10,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Root => "",
            Self::DocDir => "doc",
            Self::DocRevision => "revision",
            Self::DocTree => "tree.json",
            Self::DocReport => "report.json",
            Self::ViewDir => "view",
            Self::ViewCapture => "capture.png",
            Self::PlanDir => "plan",
            Self::PlanRun => "run",
            Self::Ctl => "ctl",
            Self::Journal => "journal",
        }
    }

    fn kind(self) -> FileKind {
        match self {
            Self::Root | Self::DocDir | Self::ViewDir | Self::PlanDir => FileKind::Dir,
            _ => FileKind::File,
        }
    }

    fn is_writable(self) -> bool {
        matches!(self, Self::Ctl | Self::PlanRun)
    }

    fn children(self) -> Option<&'static [(&'static str, NodeId)]> {
        match self {
            Self::Root => Some(&[
                ("ctl", Self::Ctl),
                ("doc", Self::DocDir),
                ("journal", Self::Journal),
                ("plan", Self::PlanDir),
                ("view", Self::ViewDir),
            ]),
            Self::DocDir => Some(&[
                ("report.json", Self::DocReport),
                ("revision", Self::DocRevision),
                ("tree.json", Self::DocTree),
            ]),
            Self::ViewDir => Some(&[("capture.png", Self::ViewCapture)]),
            Self::PlanDir => Some(&[("run", Self::PlanRun)]),
            _ => None,
        }
    }

    fn child(self, name: &str) -> Result<NodeId, ErrorCode> {
        let Some(entries) = self.children() else {
            return Err(ErrorCode::NotDirectory);
        };
        entries
            .iter()
            .find_map(|(entry_name, id)| (*entry_name == name).then_some(*id))
            .ok_or(ErrorCode::NotFound)
    }

    fn dir_listing(self) -> Option<Vec<u8>> {
        let entries = self.children()?;
        let names: Vec<&str> = entries.iter().map(|(n, _)| *n).collect();
        Some(names.join("\n").into_bytes())
    }
}

struct WindowFidState {
    node: NodeId,
    mode: Option<OpenMode>,
    snapshot_qid: Option<Qid>,
    read_buf: Vec<u8>,
    write_buf: Vec<u8>,
    committed: bool,
    write_failed: bool,
}

impl WindowFidState {
    fn at(node: NodeId) -> Self {
        Self {
            node,
            mode: None,
            snapshot_qid: None,
            read_buf: Vec::new(),
            write_buf: Vec::new(),
            committed: false,
            write_failed: false,
        }
    }
}

impl WindowApState {
    fn new(core: Rc<RefCell<AgentCore>>) -> Self {
        let mut fids = BTreeMap::new();
        fids.insert(Fid::ROOT, WindowFidState::at(NodeId::Root));
        Self {
            core,
            root_allow: Vec::new(),
            fids,
            last_ctl: Vec::new(),
            last_plan: Vec::new(),
            state_generation: 0,
            last_seen_revision: 0,
        }
    }

    fn effective_ceiling(&self, wb: &Workbench) -> Vec<PathBuf> {
        if !self.root_allow.is_empty() {
            return self.root_allow.clone();
        }
        wb.session()
            .path()
            .and_then(|path| Path::new(path).parent().map(Path::to_path_buf))
            .into_iter()
            .collect()
    }

    #[cfg(unix)]
    fn reset_fids(&mut self) {
        self.fids.clear();
        self.fids
            .insert(Fid::ROOT, WindowFidState::at(NodeId::Root));
    }

    fn sync_revision(&mut self, wb: &Workbench) {
        let rev = wb.session().revision();
        if rev != self.last_seen_revision {
            self.state_generation = self.state_generation.wrapping_add(1);
            self.last_seen_revision = rev;
        }
    }

    fn qid(&self, node: NodeId) -> Qid {
        let version = match node {
            NodeId::DocRevision | NodeId::DocTree | NodeId::DocReport | NodeId::ViewCapture => {
                self.state_generation
            }
            NodeId::Journal => self
                .core
                .borrow()
                .journal()
                .first()
                .map_or(0, |e| e.sequence as u32),
            _ => 0,
        };
        Qid {
            kind: node.kind(),
            version,
            path: node.path_num(),
        }
    }

    fn handle(&mut self, wb: &mut Workbench, request: ApRequest) -> Result<ApResponse, ErrorCode> {
        self.sync_revision(wb);
        match request {
            ApRequest::Walk { fid, newfid, names } => {
                if newfid == Fid::ROOT || self.fids.contains_key(&newfid) {
                    return Err(ErrorCode::BadRequest);
                }
                let mut node = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?.node;
                for name in &names {
                    node = node.child(name)?;
                }
                self.fids.insert(newfid, WindowFidState::at(node));
                Ok(ApResponse::Walk {
                    qid: self.qid(node),
                })
            }
            ApRequest::Open { fid, mode } => {
                let (node, already_open) = {
                    let s = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
                    (s.node, s.mode.is_some())
                };
                if already_open {
                    return Err(ErrorCode::BadRequest);
                }
                if !node.is_writable() && !matches!(mode, OpenMode::Read) {
                    return Err(ErrorCode::NoAccess);
                }
                let read_buf = if matches!(mode, OpenMode::Read) {
                    self.materialize_read(wb, node)?
                } else {
                    Vec::new()
                };
                let qid = self.qid(node);
                let s = self.fids.get_mut(&fid).ok_or(ErrorCode::NotFound)?;
                s.mode = Some(mode);
                s.snapshot_qid =
                    (!node.is_writable() && matches!(mode, OpenMode::Read)).then_some(qid);
                s.read_buf = read_buf;
                Ok(ApResponse::Open { qid })
            }
            ApRequest::Read { fid, offset, count } => {
                let (node, mode, needs_commit, pending) = {
                    let s = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
                    if !matches!(s.mode, Some(OpenMode::Read | OpenMode::ReadWrite)) {
                        return Err(ErrorCode::NoAccess);
                    }
                    if s.write_failed {
                        return Err(ErrorCode::BadRequest);
                    }
                    let commit = s.node.is_writable()
                        && matches!(s.mode, Some(OpenMode::ReadWrite))
                        && !s.committed
                        && !s.write_buf.is_empty();
                    let buf = if commit {
                        s.write_buf.clone()
                    } else {
                        Vec::new()
                    };
                    (s.node, s.mode, commit, buf)
                };
                if needs_commit {
                    let out = self.commit_write(wb, node, &pending)?;
                    let s = self.fids.get_mut(&fid).ok_or(ErrorCode::NotFound)?;
                    s.read_buf = out;
                    s.committed = true;
                } else if node.is_writable()
                    && matches!(mode, Some(OpenMode::ReadWrite))
                    && self
                        .fids
                        .get(&fid)
                        .is_some_and(|s| s.read_buf.is_empty() && s.write_buf.is_empty())
                {
                    let last = match node {
                        NodeId::Ctl => self.last_ctl.clone(),
                        NodeId::PlanRun => self.last_plan.clone(),
                        _ => Vec::new(),
                    };
                    if let Some(s) = self.fids.get_mut(&fid) {
                        s.read_buf = last;
                    }
                }
                let s = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
                let cap = (count as usize).min(MAX_READ_CHUNK_BYTES);
                let start = (offset as usize).min(s.read_buf.len());
                let end = s.read_buf.len().min(start.saturating_add(cap));
                Ok(ApResponse::Read {
                    data: s.read_buf[start..end].to_vec(),
                })
            }
            ApRequest::Write { fid, offset, data } => {
                let s = self.fids.get_mut(&fid).ok_or(ErrorCode::NotFound)?;
                if !s.node.is_writable()
                    || !matches!(
                        s.mode,
                        Some(OpenMode::Write | OpenMode::WriteExclusive | OpenMode::ReadWrite)
                    )
                {
                    return Err(ErrorCode::NoAccess);
                }
                if offset == 0 && s.committed && matches!(s.mode, Some(OpenMode::ReadWrite)) {
                    s.write_buf.clear();
                    s.read_buf.clear();
                    s.committed = false;
                    s.write_failed = false;
                }
                let start = usize::try_from(offset).map_err(|_| ErrorCode::BadRequest)?;
                let end = start.checked_add(data.len()).ok_or(ErrorCode::BadRequest)?;
                if end > MAX_WIRE_FRAME_BYTES {
                    s.write_failed = true;
                    return Err(ErrorCode::BadRequest);
                }
                if end > s.write_buf.len() {
                    s.write_buf.resize(end, 0);
                }
                s.write_buf[start..end].copy_from_slice(&data);
                let written = u32::try_from(data.len()).map_err(|_| ErrorCode::BadRequest)?;
                Ok(ApResponse::Write { count: written })
            }
            ApRequest::Stat { fid } => {
                let (node, opened_len, is_open, snapshot_qid) = {
                    let s = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
                    (
                        s.node,
                        s.read_buf.len() as u64,
                        s.mode.is_some(),
                        s.snapshot_qid,
                    )
                };
                let length = if is_open && !node.is_writable() {
                    opened_len
                } else {
                    match node {
                        NodeId::DocRevision => {
                            format!("{}\n", wb.session().revision()).len() as u64
                        }
                        NodeId::Ctl => self.last_ctl.len() as u64,
                        NodeId::PlanRun => self.last_plan.len() as u64,
                        _ => node.dir_listing().map_or(0, |b| b.len() as u64),
                    }
                };
                Ok(ApResponse::Stat {
                    stat: Stat {
                        name: node.name().to_owned(),
                        qid: snapshot_qid.unwrap_or_else(|| self.qid(node)),
                        length,
                        executable: false,
                        writable: node.is_writable(),
                    },
                })
            }
            ApRequest::Create { .. } | ApRequest::Remove { .. } => Err(ErrorCode::Unsupported),
            ApRequest::Clunk { fid } => {
                if fid == Fid::ROOT {
                    return Err(ErrorCode::BadRequest);
                }
                let s = self.fids.remove(&fid).ok_or(ErrorCode::NotFound)?;
                let should_commit = s.node.is_writable()
                    && !s.committed
                    && !s.write_failed
                    && matches!(
                        s.mode,
                        Some(OpenMode::Write | OpenMode::WriteExclusive | OpenMode::ReadWrite)
                    )
                    && !s.write_buf.is_empty();
                if should_commit {
                    let _ = self.commit_write(wb, s.node, &s.write_buf)?;
                }
                Ok(ApResponse::Clunk)
            }
        }
    }

    fn materialize_read(&mut self, wb: &mut Workbench, node: NodeId) -> Result<Vec<u8>, ErrorCode> {
        if let Some(listing) = node.dir_listing() {
            return Ok(listing);
        }
        if matches!(
            node,
            NodeId::DocRevision | NodeId::DocTree | NodeId::DocReport | NodeId::ViewCapture
        ) && !wb.alan_bar.matches_origin(wb.document_origin())
        {
            return Err(ErrorCode::NoAccess);
        }
        match node {
            NodeId::DocRevision => Ok(format!("{}\n", wb.session().revision()).into_bytes()),
            NodeId::DocTree => observe_wb_json(wb, "observe.document"),
            NodeId::DocReport => observe_wb_json(wb, "observe.report"),
            NodeId::ViewCapture => {
                let out = wb
                    .call(
                        "view.capture",
                        json!({"width": DEFAULT_CAPTURE_WIDTH, "height": DEFAULT_CAPTURE_HEIGHT}),
                    )
                    .map_err(|_| ErrorCode::Unsupported)?;
                let data = out
                    .result
                    .get("data")
                    .and_then(serde_json::Value::as_str)
                    .ok_or(ErrorCode::Io)?;
                decode_base64(data).ok_or(ErrorCode::Io)
            }
            NodeId::Journal => {
                let mut entries = self.core.borrow().journal();
                entries.reverse();
                let mut out = Vec::new();
                for e in entries {
                    if let Ok(line) = serde_json::to_vec(&e) {
                        out.extend_from_slice(&line);
                        out.push(b'\n');
                    }
                }
                Ok(out)
            }
            NodeId::Ctl => Ok(self.last_ctl.clone()),
            NodeId::PlanRun => Ok(self.last_plan.clone()),
            _ => Err(ErrorCode::Unsupported),
        }
    }

    fn commit_write(
        &mut self,
        wb: &mut Workbench,
        node: NodeId,
        payload: &[u8],
    ) -> Result<Vec<u8>, ErrorCode> {
        if !wb.alan_bar.matches_origin(wb.document_origin()) {
            let refused = crate::agent::Response::refused(
                "stale_document",
                "active document tab changed since Alan prompt started; nothing was applied",
            );
            let mut bytes = serde_json::to_vec(&refused).map_err(|_| ErrorCode::Io)?;
            bytes.push(b'\n');
            match node {
                NodeId::Ctl => self.last_ctl = bytes.clone(),
                NodeId::PlanRun => self.last_plan = bytes.clone(),
                _ => return Err(ErrorCode::NoAccess),
            }
            return Ok(bytes);
        }
        match node {
            NodeId::Ctl => {
                let ctl: CtlRequest =
                    serde_json::from_slice(payload).map_err(|_| ErrorCode::BadRequest)?;
                let ceiling = self.effective_ceiling(wb);
                let before_rev = wb.session().revision();
                let before_undo = wb.session().undo_depth();
                let resp = match intersect_allow_paths(&ceiling, &ctl.allow_paths) {
                    Ok(allow_paths) => wb.answer_agent(
                        &mut self.core.borrow_mut(),
                        Request {
                            id: ctl.id,
                            params: ctl.params,
                            token: String::new(),
                            if_revision: ctl.if_revision,
                            allow_paths,
                        },
                    ),
                    Err(message) => Response::refused("path_refused", message),
                };
                if resp.ok {
                    let after_rev = wb.session().revision();
                    let after_undo = wb.session().undo_depth();
                    wb.alan_bar.record_alan_mutation(
                        before_rev,
                        after_rev,
                        before_undo,
                        after_undo,
                    );
                    self.state_generation = self.state_generation.wrapping_add(1);
                    self.last_seen_revision = after_rev;
                }
                let mut bytes = serde_json::to_vec(&resp).map_err(|_| ErrorCode::Io)?;
                bytes.push(b'\n');
                self.last_ctl = bytes.clone();
                Ok(bytes)
            }
            NodeId::PlanRun => {
                let plan: Plan =
                    serde_json::from_slice(payload).map_err(|_| ErrorCode::BadRequest)?;
                let params = serde_json::to_value(&plan).map_err(|_| ErrorCode::BadRequest)?;
                let before_rev = wb.session().revision();
                let before_undo = wb.session().undo_depth();
                let ceiling = self.effective_ceiling(wb);
                let resp = wb.answer_agent(
                    &mut self.core.borrow_mut(),
                    Request {
                        id: "plan.run".to_owned(),
                        params,
                        token: String::new(),
                        if_revision: None,
                        allow_paths: ceiling,
                    },
                );
                if resp.ok {
                    let after_rev = wb.session().revision();
                    let after_undo = wb.session().undo_depth();
                    wb.alan_bar.record_alan_mutation(
                        before_rev,
                        after_rev,
                        before_undo,
                        after_undo,
                    );
                    self.state_generation = self.state_generation.wrapping_add(1);
                    self.last_seen_revision = after_rev;
                }
                let body = if resp.ok {
                    resp.result.unwrap_or(serde_json::Value::Null)
                } else {
                    serde_json::to_value(&resp).map_err(|_| ErrorCode::Io)?
                };
                let mut bytes = serde_json::to_vec(&body).map_err(|_| ErrorCode::Io)?;
                bytes.push(b'\n');
                self.last_plan = bytes.clone();
                Ok(bytes)
            }
            _ => Err(ErrorCode::NoAccess),
        }
    }
}

fn observe_wb_json(wb: &mut Workbench, id: &str) -> Result<Vec<u8>, ErrorCode> {
    let out = wb.call(id, json!({})).map_err(|_| ErrorCode::Io)?;
    let mut bytes = serde_json::to_vec(&out.result).map_err(|_| ErrorCode::Io)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let (chunks, rem) = bytes.as_chunks::<4>();
    if !rem.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(chunks.len() * 3);
    for chunk in chunks {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        } else if chunk[3] != b'=' {
            return None;
        }
    }
    Some(out)
}

/// Mount the lazy `⌘K` Alan bridge onto the NSH workbench, sharing the window's `AgentCore`.
pub(super) fn mount(
    workbench: Rc<RefCell<Workbench>>,
    core: Rc<RefCell<AgentCore>>,
    changed: Signal<u64>,
) {
    let (ap_tx, ap_rx) = async_channel::bounded::<ApMessage>(32);
    let (update_tx, update_rx) = async_channel::unbounded::<AlanBarUpdate>();
    let worker: Rc<RefCell<Option<AlanWorker>>> = Rc::new(RefCell::new(None));
    let ap_state = Rc::new(RefCell::new(WindowApState::new(core)));

    // Pump /mnt/cadio aP requests and connection resets in strict FIFO order on the UI thread.
    let wb_ap = workbench.clone();
    let _ap_task = spawn(async move {
        while let Ok(msg) = ap_rx.recv().await {
            match msg {
                ApMessage::Call { request, reply } => {
                    let result = ap_state
                        .borrow_mut()
                        .handle(&mut wb_ap.borrow_mut(), request);
                    let _ = reply.send(result);
                    changed.update(|v| *v = v.wrapping_add(1));
                }
                #[cfg(unix)]
                ApMessage::Reset => {
                    ap_state.borrow_mut().reset_fids();
                }
            }
        }
    });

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

    let close_worker = worker.clone();
    cleanup(move || {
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
                match AlanWorker::spawn(ap_tx.clone(), update_tx.clone()) {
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
                    .send_blocking(WorkerCommand::Submit { prompt, revision })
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
                && w.cmd_tx.send_blocking(WorkerCommand::Stop).is_err()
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
fn bundled_alan_path_for_exe(exe: &std::path::Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    let contents_dir = macos_dir.parent()?;
    Some(contents_dir.join("Resources").join("bin").join("alan"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut wb = Workbench::at_start();
        let origin_a = wb.document_origin();
        assert!(wb.alan_bar.request_submit("make a box", 0, 0, origin_a));

        // Open a second tab so active document origin changes to B.
        wb.call("ui.new_tab", json!({})).expect("new tab");
        assert_ne!(wb.document_origin(), origin_a);

        let mut ap = WindowApState::new(Rc::new(RefCell::new(AgentCore::new())));
        let rev_fid = Fid(10);
        ap.handle(
            &mut wb,
            ApRequest::Walk {
                fid: Fid::ROOT,
                newfid: rev_fid,
                names: vec!["doc".to_owned(), "revision".to_owned()],
            },
        )
        .expect("walk rev");
        assert_eq!(
            ap.handle(
                &mut wb,
                ApRequest::Open {
                    fid: rev_fid,
                    mode: OpenMode::Read,
                },
            ),
            Err(ErrorCode::NoAccess)
        );

        let ctl_fid = Fid(11);
        ap.handle(
            &mut wb,
            ApRequest::Walk {
                fid: Fid::ROOT,
                newfid: ctl_fid,
                names: vec!["ctl".to_owned()],
            },
        )
        .expect("walk ctl");
        ap.handle(
            &mut wb,
            ApRequest::Open {
                fid: ctl_fid,
                mode: OpenMode::ReadWrite,
            },
        )
        .expect("open ctl");
        ap.handle(
            &mut wb,
            ApRequest::Write {
                fid: ctl_fid,
                offset: 0,
                data: br#"{"id":"doc.create_body","params":{"width":10,"height":10,"below":5,"above":5},"if_revision":0}"#.to_vec(),
            },
        )
        .expect("write ctl");
        let ApResponse::Read { data } = ap
            .handle(
                &mut wb,
                ApRequest::Read {
                    fid: ctl_fid,
                    offset: 0,
                    count: 4096,
                },
            )
            .expect("read ctl refusal")
        else {
            unreachable!();
        };
        let resp: serde_json::Value = serde_json::from_slice(&data).expect("json");
        assert_eq!(resp["ok"], false);
        assert_eq!(resp["error"]["kind"], "stale_document");
        assert_eq!(wb.session().revision(), 0);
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
}

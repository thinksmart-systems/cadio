//! `CadioApFs`: Cadio's unified `/mnt/cadio` `aP` FileServer parameterized over any
//! [`CadioApBackend`] (shared by headless [`Host`] and the live desktop `Workbench`).
//!
//! Fixed synthetic tree:
//! - `/commands/catalog.json` (RO) full `CadioCatalogAdapter` command descriptors JSON
//! - `/doc/revision`          (RO) decimal revision + `\n`
//! - `/doc/tree.json`         (RO) `observe.document` JSON
//! - `/doc/report.json`       (RO) `observe.report` Model Report JSON
//! - `/view/capture.png`      (RO) raw PNG bytes from deterministic `view.capture`
//! - `/plan/run`              (RW) JSON `Plan` -> `PlanReport` (with `if_revision` & rollback)
//! - `/ctl`                   (RW) JSON `CtlRequest` -> `Response` (single registry command)
//! - `/journal`               (RO) chronological JSONL audit stream (one `Entry` per line)

use std::collections::BTreeMap;
use std::path::PathBuf;

use nsh_ui_agent::catalog::CommandCatalog as _;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::mcp_facade::CadioCatalogAdapter;
use crate::session::plan::Plan;

use super::ap_wire::{
    ApRequest, ApResponse, ErrorCode, Fid, FileKind, MAX_WIRE_FRAME_BYTES, Offset, OpenMode, Qid,
    Stat,
};
use super::journal::Entry;
use super::policy::{intersect_allow_paths, normalize_ceiling};
use super::{Host, Request, Response, decode_base64};

/// Default viewport capture dimensions for `/view/capture.png`.
pub const DEFAULT_CAPTURE_WIDTH: u32 = 640;
pub const DEFAULT_CAPTURE_HEIGHT: u32 = 480;

/// Maximum raw bytes returned per `Read` response so JSON byte-array encoding
/// (`[255,...]`, up to 4x expansion plus envelope) always fits within `MAX_WIRE_FRAME_BYTES`.
pub const MAX_READ_CHUNK_BYTES: usize = MAX_WIRE_FRAME_BYTES / 8;

/// Control payload written to `/mnt/cadio/ctl`.
///
/// When `allow_paths` is omitted (`None`), the server's configured `allow_paths` ceiling is
/// inherited unchanged (staying empty when no ceiling is configured). When `Some(paths)`, the
/// paths must narrow the server ceiling (fail-closed on widening or relative paths).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CtlRequest {
    pub id: String,
    #[serde(default)]
    pub params: serde_json::Value,
    #[serde(default)]
    pub if_revision: Option<u64>,
    #[serde(default)]
    pub allow_paths: Option<Vec<PathBuf>>,
}

/// Execution backend powering [`CadioApFs`], shared between headless [`Host`] sessions and the
/// live desktop `Workbench`.
pub trait CadioApBackend {
    /// Current document revision.
    fn revision(&self) -> u64;

    /// Current undo stack depth (for live desktop Alan undo tracking).
    fn undo_depth(&self) -> usize {
        0
    }

    /// Monotonic total journal sequence number (advances past ring capacity).
    fn journal_sequence(&self) -> u64;

    /// Journal entries in chronological order (oldest first).
    fn journal_chronological(&self) -> Vec<Entry>;

    /// Execute a read-only observation command without writing to the audit journal.
    fn observe(&mut self, id: &str, params: serde_json::Value) -> Response;

    /// Execute a gated command request (enforcing revision, path policy, and journaling).
    fn call(&mut self, request: Request) -> Response;

    /// Serialize the authoritative command catalog for `/commands/catalog.json`.
    fn commands_catalog_json(&self) -> Result<Vec<u8>, ErrorCode>;

    /// Optional dynamic fallback `allow_paths` ceiling when no explicit `root_allow` is set
    /// (for example, the active saved document's parent folder in the desktop shell).
    fn fallback_allow_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Whether reads of document/view nodes are permitted for the current active tab origin.
    fn origin_read_allowed(&self) -> bool {
        true
    }

    /// Optional stale-document refusal response when a live window switched tabs mid-prompt.
    fn origin_stale_response(&self) -> Option<Response> {
        None
    }

    /// Notification invoked after a `/ctl` or `/plan/run` write completes.
    fn on_write_completed(&mut self, _before_rev: u64, _before_undo: usize, _ok: bool) {}
}

impl CadioApBackend for Host {
    fn revision(&self) -> u64 {
        self.session().revision()
    }

    fn undo_depth(&self) -> usize {
        self.session().undo_depth()
    }

    fn journal_sequence(&self) -> u64 {
        Host::journal_sequence(self)
    }

    fn journal_chronological(&self) -> Vec<Entry> {
        Host::journal_chronological(self)
    }

    fn observe(&mut self, id: &str, params: serde_json::Value) -> Response {
        Host::observe(self, id, params)
    }

    fn call(&mut self, request: Request) -> Response {
        Host::call(self, request)
    }

    fn commands_catalog_json(&self) -> Result<Vec<u8>, ErrorCode> {
        serialize_catalog_json(self.registry())
    }
}

/// Serialize a [`crate::session::Registry`] into `/commands/catalog.json` bytes via
/// [`CadioCatalogAdapter`].
pub fn serialize_catalog_json(registry: &crate::session::Registry) -> Result<Vec<u8>, ErrorCode> {
    let adapter = CadioCatalogAdapter::from_registry(registry);
    let mut bytes = serde_json::to_vec(&adapter.descriptors()).map_err(|_| ErrorCode::Io)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NodeId {
    Root,
    CommandsDir,
    CommandsCatalog,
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
            Self::CommandsDir => 11,
            Self::CommandsCatalog => 12,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Root => "",
            Self::CommandsDir => "commands",
            Self::CommandsCatalog => "catalog.json",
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
            Self::Root | Self::CommandsDir | Self::DocDir | Self::ViewDir | Self::PlanDir => {
                FileKind::Dir
            }
            Self::CommandsCatalog
            | Self::DocRevision
            | Self::DocTree
            | Self::DocReport
            | Self::ViewCapture
            | Self::PlanRun
            | Self::Ctl
            | Self::Journal => FileKind::File,
        }
    }

    fn is_writable(self) -> bool {
        matches!(self, Self::Ctl | Self::PlanRun)
    }

    fn children(self) -> Option<&'static [(&'static str, NodeId)]> {
        match self {
            Self::Root => Some(&[
                ("commands", Self::CommandsDir),
                ("ctl", Self::Ctl),
                ("doc", Self::DocDir),
                ("journal", Self::Journal),
                ("plan", Self::PlanDir),
                ("view", Self::ViewDir),
            ]),
            Self::CommandsDir => Some(&[("catalog.json", Self::CommandsCatalog)]),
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
        let names: Vec<&str> = entries.iter().map(|(name, _)| *name).collect();
        Some(names.join("\n").into_bytes())
    }
}

struct FidState {
    node: NodeId,
    mode: Option<OpenMode>,
    snapshot_qid: Option<Qid>,
    read_buf: Vec<u8>,
    write_buf: Vec<u8>,
    committed: bool,
    write_failed: bool,
}

impl FidState {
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

/// Cadio's unified `/mnt/cadio` `aP` FileServer backed by any [`CadioApBackend`].
pub struct CadioApFs<B: CadioApBackend = Host> {
    backend: B,
    root_allow: Vec<PathBuf>,
    fids: BTreeMap<Fid, FidState>,
    last_ctl_response: Vec<u8>,
    last_plan_response: Vec<u8>,
    catalog_cache: Option<Vec<u8>>,
    capture_width: u32,
    capture_height: u32,
    state_generation: u32,
    last_seen_revision: u64,
}

impl CadioApFs<Host> {
    /// Wrap a headless Cadio `Host` in an `aP` FileServer.
    pub fn new(host: Host) -> Self {
        Self::with_backend(host)
    }

    /// Access the underlying `Host` (for inspection or co-edit simulation in tests).
    pub fn host(&self) -> &Host {
        &self.backend
    }

    /// Mutably access the underlying `Host` (for simulating concurrent human edits in tests).
    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.backend
    }
}

impl<B: CadioApBackend> CadioApFs<B> {
    /// Wrap any [`CadioApBackend`] (headless `Host` or live desktop `Workbench`) in an `aP`
    /// FileServer.
    pub fn with_backend(backend: B) -> Self {
        let initial_revision = backend.revision();
        let mut fids = BTreeMap::new();
        fids.insert(Fid::ROOT, FidState::at(NodeId::Root));
        Self {
            backend,
            root_allow: Vec::new(),
            fids,
            last_ctl_response: Vec::new(),
            last_plan_response: Vec::new(),
            catalog_cache: None,
            capture_width: DEFAULT_CAPTURE_WIDTH,
            capture_height: DEFAULT_CAPTURE_HEIGHT,
            state_generation: 0,
            last_seen_revision: initial_revision,
        }
    }

    /// Configure the server-side `allow_paths` ceiling that `/ctl` and `/plan/run` may narrow
    /// (never widen).
    pub fn with_allow_paths(mut self, allow: Vec<PathBuf>) -> Self {
        self.root_allow = normalize_ceiling(&allow);
        self
    }

    /// Release all non-root fids when a client connection closes.
    pub fn reset_fids(&mut self) {
        self.fids.clear();
        self.fids.insert(Fid::ROOT, FidState::at(NodeId::Root));
    }

    /// Execute one `aP` operation against this server.
    pub fn handle(&mut self, request: ApRequest) -> Result<ApResponse, ErrorCode> {
        self.sync_external_revision();
        match request {
            ApRequest::Walk { fid, newfid, names } => self.walk(fid, newfid, &names),
            ApRequest::Open { fid, mode } => self.open(fid, mode),
            ApRequest::Read { fid, offset, count } => self.read(fid, offset, count),
            ApRequest::Write { fid, offset, data } => self.write(fid, offset, &data),
            ApRequest::Stat { fid } => self.stat(fid),
            ApRequest::Create { .. } | ApRequest::Remove { .. } => Err(ErrorCode::Unsupported),
            ApRequest::Clunk { fid } => self.clunk(fid),
        }
    }

    fn effective_ceiling(&self) -> Vec<PathBuf> {
        if !self.root_allow.is_empty() {
            return self.root_allow.clone();
        }
        let fallback = self.backend.fallback_allow_paths();
        if fallback.is_empty() {
            Vec::new()
        } else {
            normalize_ceiling(&fallback)
        }
    }

    fn sync_external_revision(&mut self) {
        let current = self.backend.revision();
        if current != self.last_seen_revision {
            self.state_generation = self.state_generation.wrapping_add(1);
            self.last_seen_revision = current;
        }
    }

    fn bump_state_generation(&mut self) {
        self.state_generation = self.state_generation.wrapping_add(1);
        self.last_seen_revision = self.backend.revision();
    }

    fn qid(&self, node: NodeId) -> Qid {
        let version = match node {
            NodeId::DocRevision | NodeId::DocTree | NodeId::DocReport | NodeId::ViewCapture => {
                self.state_generation
            }
            NodeId::Journal => self.backend.journal_sequence() as u32,
            _ => 0,
        };
        Qid {
            kind: node.kind(),
            version,
            path: node.path_num(),
        }
    }

    fn walk(&mut self, fid: Fid, newfid: Fid, names: &[String]) -> Result<ApResponse, ErrorCode> {
        if newfid == Fid::ROOT || self.fids.contains_key(&newfid) {
            return Err(ErrorCode::BadRequest);
        }
        let mut node = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?.node;
        for name in names {
            node = node.child(name)?;
        }
        self.fids.insert(newfid, FidState::at(node));
        Ok(ApResponse::Walk {
            qid: self.qid(node),
        })
    }

    fn open(&mut self, fid: Fid, mode: OpenMode) -> Result<ApResponse, ErrorCode> {
        let (node, already_open) = {
            let state = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
            (state.node, state.mode.is_some())
        };
        if already_open {
            return Err(ErrorCode::BadRequest);
        }
        if !node.is_writable() && !matches!(mode, OpenMode::Read) {
            return Err(ErrorCode::NoAccess);
        }

        let read_buf = if matches!(mode, OpenMode::Read) {
            self.materialize_read(node)?
        } else {
            Vec::new()
        };

        let qid = self.qid(node);
        let state = self.fids.get_mut(&fid).ok_or(ErrorCode::NotFound)?;
        state.mode = Some(mode);
        state.snapshot_qid = (!node.is_writable() && matches!(mode, OpenMode::Read)).then_some(qid);
        state.read_buf = read_buf;
        Ok(ApResponse::Open { qid })
    }

    fn read(&mut self, fid: Fid, offset: Offset, count: u32) -> Result<ApResponse, ErrorCode> {
        let (node, mode, needs_commit, pending_write) = {
            let state = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
            if !matches!(state.mode, Some(OpenMode::Read | OpenMode::ReadWrite)) {
                return Err(ErrorCode::NoAccess);
            }
            if state.write_failed {
                return Err(ErrorCode::BadRequest);
            }
            let needs_commit = state.node.is_writable()
                && matches!(state.mode, Some(OpenMode::ReadWrite))
                && !state.committed
                && !state.write_failed
                && !state.write_buf.is_empty();
            let pending = if needs_commit {
                state.write_buf.clone()
            } else {
                Vec::new()
            };
            (state.node, state.mode, needs_commit, pending)
        };

        if needs_commit {
            match self.commit_write(node, &pending_write) {
                Ok(response_bytes) => {
                    let state = self.fids.get_mut(&fid).ok_or(ErrorCode::NotFound)?;
                    state.read_buf = response_bytes;
                    state.committed = true;
                }
                Err(code) => {
                    if let Some(state) = self.fids.get_mut(&fid) {
                        state.write_failed = true;
                    }
                    return Err(code);
                }
            }
        } else if node.is_writable()
            && matches!(mode, Some(OpenMode::ReadWrite))
            && self
                .fids
                .get(&fid)
                .is_some_and(|s| s.read_buf.is_empty() && s.write_buf.is_empty())
        {
            // Reading an unopened-for-write ReadWrite control fid before writing returns last response.
            let last = match node {
                NodeId::Ctl => self.last_ctl_response.clone(),
                NodeId::PlanRun => self.last_plan_response.clone(),
                _ => Vec::new(),
            };
            if let Some(state) = self.fids.get_mut(&fid) {
                state.read_buf = last;
            }
        }

        let state = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
        let capped_count = (count as usize).min(MAX_READ_CHUNK_BYTES);
        let start = (offset as usize).min(state.read_buf.len());
        let end = state.read_buf.len().min(start.saturating_add(capped_count));
        Ok(ApResponse::Read {
            data: state.read_buf[start..end].to_vec(),
        })
    }

    fn write(&mut self, fid: Fid, offset: Offset, data: &[u8]) -> Result<ApResponse, ErrorCode> {
        let state = self.fids.get_mut(&fid).ok_or(ErrorCode::NotFound)?;
        if !state.node.is_writable() {
            return Err(ErrorCode::NoAccess);
        }
        if !matches!(
            state.mode,
            Some(OpenMode::Write | OpenMode::WriteExclusive | OpenMode::ReadWrite)
        ) {
            return Err(ErrorCode::NoAccess);
        }
        if offset == 0
            && (state.committed || state.write_failed)
            && matches!(state.mode, Some(OpenMode::ReadWrite))
        {
            state.write_buf.clear();
            state.read_buf.clear();
            state.committed = false;
            state.write_failed = false;
        }
        match write_to_buf(&mut state.write_buf, offset, data) {
            Ok(written) => Ok(ApResponse::Write { count: written }),
            Err(code) => {
                state.write_failed = true;
                Err(code)
            }
        }
    }

    fn stat(&mut self, fid: Fid) -> Result<ApResponse, ErrorCode> {
        let (node, opened_len, is_open, snapshot_qid) = {
            let state = self.fids.get(&fid).ok_or(ErrorCode::NotFound)?;
            (
                state.node,
                state.read_buf.len() as u64,
                state.mode.is_some(),
                state.snapshot_qid,
            )
        };
        let length = if is_open && !node.is_writable() {
            opened_len
        } else {
            match node {
                NodeId::Root
                | NodeId::CommandsDir
                | NodeId::DocDir
                | NodeId::ViewDir
                | NodeId::PlanDir => node.dir_listing().map_or(0, |b| b.len() as u64),
                NodeId::CommandsCatalog => self.catalog_bytes()?.len() as u64,
                NodeId::DocRevision => self.revision_bytes().len() as u64,
                NodeId::DocTree => self.observe_json("observe.document")?.len() as u64,
                NodeId::DocReport => self.observe_json("observe.report")?.len() as u64,
                NodeId::Journal => self.journal_bytes().len() as u64,
                NodeId::Ctl => self.last_ctl_response.len() as u64,
                NodeId::PlanRun => self.last_plan_response.len() as u64,
                NodeId::ViewCapture => 0,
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

    fn clunk(&mut self, fid: Fid) -> Result<ApResponse, ErrorCode> {
        if fid == Fid::ROOT {
            return Err(ErrorCode::BadRequest);
        }
        let state = self.fids.remove(&fid).ok_or(ErrorCode::NotFound)?;
        let should_commit = state.node.is_writable()
            && !state.committed
            && !state.write_failed
            && matches!(
                state.mode,
                Some(OpenMode::Write | OpenMode::WriteExclusive | OpenMode::ReadWrite)
            )
            && !state.write_buf.is_empty();
        if should_commit {
            let _ = self.commit_write(state.node, &state.write_buf)?;
        }
        Ok(ApResponse::Clunk)
    }

    fn materialize_read(&mut self, node: NodeId) -> Result<Vec<u8>, ErrorCode> {
        if let Some(listing) = node.dir_listing() {
            return Ok(listing);
        }
        if matches!(
            node,
            NodeId::DocRevision | NodeId::DocTree | NodeId::DocReport | NodeId::ViewCapture
        ) && !self.backend.origin_read_allowed()
        {
            return Err(ErrorCode::NoAccess);
        }
        match node {
            NodeId::CommandsCatalog => self.catalog_bytes(),
            NodeId::DocRevision => Ok(self.revision_bytes()),
            NodeId::DocTree => self.observe_json("observe.document"),
            NodeId::DocReport => self.observe_json("observe.report"),
            NodeId::ViewCapture => self.capture_png(),
            NodeId::Journal => Ok(self.journal_bytes()),
            NodeId::Ctl => Ok(self.last_ctl_response.clone()),
            NodeId::PlanRun => Ok(self.last_plan_response.clone()),
            NodeId::Root
            | NodeId::CommandsDir
            | NodeId::DocDir
            | NodeId::ViewDir
            | NodeId::PlanDir => {
                unreachable!("directories handled above")
            }
        }
    }

    fn catalog_bytes(&mut self) -> Result<Vec<u8>, ErrorCode> {
        if let Some(cached) = &self.catalog_cache {
            return Ok(cached.clone());
        }
        let bytes = self.backend.commands_catalog_json()?;
        self.catalog_cache = Some(bytes.clone());
        Ok(bytes)
    }

    fn revision_bytes(&self) -> Vec<u8> {
        format!("{}\n", self.backend.revision()).into_bytes()
    }

    fn observe_json(&mut self, command_id: &str) -> Result<Vec<u8>, ErrorCode> {
        let response = self.backend.observe(command_id, json!({}));
        let payload = if response.ok {
            response.result.unwrap_or(serde_json::Value::Null)
        } else {
            return Err(ErrorCode::Io);
        };
        let mut bytes = serde_json::to_vec(&payload).map_err(|_| ErrorCode::Io)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    fn capture_png(&mut self) -> Result<Vec<u8>, ErrorCode> {
        let response = self.backend.observe(
            "view.capture",
            json!({
                "width": self.capture_width,
                "height": self.capture_height,
            }),
        );
        if !response.ok {
            return Err(ErrorCode::Unsupported);
        }
        let encoded = response
            .result
            .as_ref()
            .and_then(|v| v.get("data"))
            .and_then(serde_json::Value::as_str)
            .ok_or(ErrorCode::Io)?;
        decode_base64(encoded).map_err(|_| ErrorCode::Io)
    }

    fn journal_bytes(&self) -> Vec<u8> {
        let mut entries = self.backend.journal_chronological();
        let mut out = Vec::new();
        for entry in entries.drain(..) {
            if let Ok(line) = serde_json::to_vec(&entry) {
                out.extend_from_slice(&line);
                out.push(b'\n');
            }
        }
        out
    }

    fn commit_write(&mut self, node: NodeId, payload: &[u8]) -> Result<Vec<u8>, ErrorCode> {
        if let Some(refused) = self.backend.origin_stale_response() {
            let mut bytes = serde_json::to_vec(&refused).map_err(|_| ErrorCode::Io)?;
            bytes.push(b'\n');
            match node {
                NodeId::Ctl => self.last_ctl_response = bytes.clone(),
                NodeId::PlanRun => self.last_plan_response = bytes.clone(),
                _ => return Err(ErrorCode::NoAccess),
            }
            return Ok(bytes);
        }
        match node {
            NodeId::Ctl => {
                let ctl: CtlRequest =
                    serde_json::from_slice(payload).map_err(|_| ErrorCode::BadRequest)?;
                let ceiling = self.effective_ceiling();
                let before_rev = self.backend.revision();
                let before_undo = self.backend.undo_depth();
                let effective_allow = match ctl.allow_paths {
                    None => Ok(ceiling),
                    Some(requested) => intersect_allow_paths(&ceiling, &requested),
                };
                let response = match effective_allow {
                    Ok(allow_paths) => self.backend.call(Request {
                        id: ctl.id,
                        params: ctl.params,
                        token: String::new(),
                        if_revision: ctl.if_revision,
                        allow_paths,
                    }),
                    Err(message) => Response::refused("path_refused", message),
                };
                if response.ok {
                    self.backend
                        .on_write_completed(before_rev, before_undo, true);
                    self.bump_state_generation();
                }
                let mut bytes = serde_json::to_vec(&response).map_err(|_| ErrorCode::Io)?;
                bytes.push(b'\n');
                self.last_ctl_response = bytes.clone();
                Ok(bytes)
            }
            NodeId::PlanRun => {
                let mut plan: Plan =
                    serde_json::from_slice(payload).map_err(|_| ErrorCode::BadRequest)?;
                let ceiling = self.effective_ceiling();
                let before_rev = self.backend.revision();
                let before_undo = self.backend.undo_depth();
                let response = if plan.allow_paths.is_empty() {
                    plan.allow_paths = ceiling.clone();
                    let params = serde_json::to_value(&plan).map_err(|_| ErrorCode::BadRequest)?;
                    self.backend.call(Request {
                        id: "plan.run".to_owned(),
                        params,
                        token: String::new(),
                        if_revision: None,
                        allow_paths: ceiling,
                    })
                } else {
                    match intersect_allow_paths(&ceiling, &plan.allow_paths) {
                        Ok(narrowed) => {
                            plan.allow_paths = narrowed;
                            let params =
                                serde_json::to_value(&plan).map_err(|_| ErrorCode::BadRequest)?;
                            self.backend.call(Request {
                                id: "plan.run".to_owned(),
                                params,
                                token: String::new(),
                                if_revision: None,
                                allow_paths: ceiling,
                            })
                        }
                        Err(message) => Response::refused("path_refused", message),
                    }
                };
                if response.ok {
                    self.backend
                        .on_write_completed(before_rev, before_undo, true);
                    self.bump_state_generation();
                }
                let body = if response.ok {
                    response.result.unwrap_or(serde_json::Value::Null)
                } else {
                    serde_json::to_value(&response).map_err(|_| ErrorCode::Io)?
                };
                let mut bytes = serde_json::to_vec(&body).map_err(|_| ErrorCode::Io)?;
                bytes.push(b'\n');
                self.last_plan_response = bytes.clone();
                Ok(bytes)
            }
            _ => Err(ErrorCode::NoAccess),
        }
    }
}

fn write_to_buf(buf: &mut Vec<u8>, offset: Offset, data: &[u8]) -> Result<u32, ErrorCode> {
    let start = usize::try_from(offset).map_err(|_| ErrorCode::BadRequest)?;
    let end = start.checked_add(data.len()).ok_or(ErrorCode::BadRequest)?;
    if end > MAX_WIRE_FRAME_BYTES {
        return Err(ErrorCode::BadRequest);
    }
    if end > buf.len() {
        buf.resize(end, 0);
    }
    buf[start..end].copy_from_slice(data);
    u32::try_from(data.len()).map_err(|_| ErrorCode::BadRequest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_file(fs: &mut CadioApFs, path: &[&str]) -> Vec<u8> {
        let fid = Fid(10);
        let names = path.iter().map(|s| (*s).to_owned()).collect();
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: fid,
            names,
        })
        .expect("walk");
        fs.handle(ApRequest::Open {
            fid,
            mode: OpenMode::Read,
        })
        .expect("open");
        let mut all = Vec::new();
        loop {
            let ApResponse::Read { data } = fs
                .handle(ApRequest::Read {
                    fid,
                    offset: all.len() as u64,
                    count: 4096,
                })
                .expect("read")
            else {
                unreachable!();
            };
            if data.is_empty() {
                break;
            }
            all.extend_from_slice(&data);
        }
        fs.handle(ApRequest::Clunk { fid }).expect("clunk");
        all
    }

    fn rw_file(fs: &mut CadioApFs, path: &[&str], payload: &[u8]) -> Result<Vec<u8>, ErrorCode> {
        let fid = Fid(20);
        let names = path.iter().map(|s| (*s).to_owned()).collect();
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: fid,
            names,
        })?;
        fs.handle(ApRequest::Open {
            fid,
            mode: OpenMode::ReadWrite,
        })?;
        fs.handle(ApRequest::Write {
            fid,
            offset: 0,
            data: payload.to_vec(),
        })?;
        let mut all = Vec::new();
        loop {
            match fs.handle(ApRequest::Read {
                fid,
                offset: all.len() as u64,
                count: 8192,
            }) {
                Ok(ApResponse::Read { data }) => {
                    if data.is_empty() {
                        break;
                    }
                    all.extend_from_slice(&data);
                }
                Ok(_) => unreachable!(),
                Err(code) => {
                    let _ = fs.handle(ApRequest::Clunk { fid });
                    return Err(code);
                }
            }
        }
        fs.handle(ApRequest::Clunk { fid })?;
        Ok(all)
    }

    #[test]
    fn tree_listing_is_sorted_and_complete() {
        let mut fs = CadioApFs::new(Host::new());
        assert_eq!(
            String::from_utf8(read_file(&mut fs, &[])).expect("utf8"),
            "commands\nctl\ndoc\njournal\nplan\nview"
        );
        assert_eq!(
            String::from_utf8(read_file(&mut fs, &["commands"])).expect("utf8"),
            "catalog.json"
        );
        let catalog_bytes = read_file(&mut fs, &["commands", "catalog.json"]);
        let catalog: Vec<serde_json::Value> =
            serde_json::from_slice(&catalog_bytes).expect("catalog json");
        assert!(
            catalog.iter().any(|c| c["id"] == "doc.create_body"),
            "catalog.json must expose command registry descriptors"
        );
        assert_eq!(
            String::from_utf8(read_file(&mut fs, &["doc"])).expect("utf8"),
            "report.json\nrevision\ntree.json"
        );
        assert_eq!(
            String::from_utf8(read_file(&mut fs, &["view"])).expect("utf8"),
            "capture.png"
        );
        assert_eq!(
            String::from_utf8(read_file(&mut fs, &["plan"])).expect("utf8"),
            "run"
        );
    }

    #[test]
    fn read_only_files_and_dirs_reject_write_opens_structurally() {
        let mut fs = CadioApFs::new(Host::new());
        let ro_paths: &[&[&str]] = &[
            &[],
            &["commands"],
            &["commands", "catalog.json"],
            &["doc"],
            &["doc", "revision"],
            &["doc", "tree.json"],
            &["doc", "report.json"],
            &["view"],
            &["view", "capture.png"],
            &["plan"],
            &["journal"],
        ];
        for (i, path) in ro_paths.iter().enumerate() {
            let fid = Fid(100 + i as u64);
            fs.handle(ApRequest::Walk {
                fid: Fid::ROOT,
                newfid: fid,
                names: path.iter().map(|s| (*s).to_owned()).collect(),
            })
            .expect("walk");
            for mode in [
                OpenMode::Write,
                OpenMode::WriteExclusive,
                OpenMode::ReadWrite,
            ] {
                let err = fs
                    .handle(ApRequest::Open { fid, mode })
                    .expect_err("write open must fail");
                assert_eq!(err, ErrorCode::NoAccess);
            }
            fs.handle(ApRequest::Clunk { fid }).expect("clunk");
        }
        assert_eq!(
            fs.handle(ApRequest::Create {
                fid: Fid::ROOT,
                newfid: Fid(200),
                name: "x".to_owned(),
                kind: FileKind::File,
            }),
            Err(ErrorCode::Unsupported)
        );
        assert_eq!(
            fs.handle(ApRequest::Remove { fid: Fid::ROOT }),
            Err(ErrorCode::Unsupported)
        );
    }

    #[test]
    fn ctl_mutates_enforces_stale_revision_allow_paths_and_journals() {
        let mut fs = CadioApFs::new(Host::new());
        assert_eq!(read_file(&mut fs, &["doc", "revision"]), b"0\n");
        assert!(read_file(&mut fs, &["journal"]).is_empty());

        // Create a body with if_revision: 0.
        let body = rw_file(
            &mut fs,
            &["ctl"],
            br#"{"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5},"if_revision":0}"#,
        )
        .expect("ctl create");
        let resp: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["result"]["id"], "f1");
        assert_eq!(read_file(&mut fs, &["doc", "revision"]), b"1\n");

        // Stale revision refuses without mutating.
        let stale = rw_file(
            &mut fs,
            &["ctl"],
            br#"{"id":"doc.create_body","params":{"width":30},"if_revision":0}"#,
        )
        .expect("ctl stale");
        let stale_resp: serde_json::Value = serde_json::from_slice(&stale).expect("json");
        assert_eq!(stale_resp["ok"], false);
        assert_eq!(stale_resp["error"]["kind"], "stale_revision");
        assert_eq!(read_file(&mut fs, &["doc", "revision"]), b"1\n");

        // File command without allow_paths is refused.
        let escaped = rw_file(
            &mut fs,
            &["ctl"],
            br#"{"id":"doc.save","params":{"path":"/etc/cadio-ap-escape.cadio"}}"#,
        )
        .expect("ctl path refused");
        let escaped_resp: serde_json::Value = serde_json::from_slice(&escaped).expect("json");
        assert_eq!(escaped_resp["ok"], false);
        assert_eq!(escaped_resp["error"]["kind"], "path_refused");

        // Malformed JSON is BadRequest.
        let bad = rw_file(&mut fs, &["ctl"], b"{not-json");
        assert_eq!(bad, Err(ErrorCode::BadRequest));

        // Journal has 3 chronological entries; reading it does not add a 4th.
        let journal = String::from_utf8(read_file(&mut fs, &["journal"])).expect("utf8");
        let lines: Vec<&str> = journal.lines().collect();
        assert_eq!(lines.len(), 3);
        let first: serde_json::Value = serde_json::from_str(lines[0]).expect("entry 1");
        assert_eq!(first["sequence"], 1);
        assert_eq!(first["command"], "doc.create_body");
        assert_eq!(first["revision_before"], 0);
        assert_eq!(first["revision_after"], 1);
    }

    #[test]
    fn plan_run_rolls_back_on_step_failure_and_refuses_stale_revision() {
        let mut fs = CadioApFs::new(Host::new());
        let failing_plan = br#"{"steps":[{"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},{"id":"doc.cut_hole","params":{"id":"no-such-body","radius":3}}],"if_revision":0}"#;
        let report_bytes = rw_file(&mut fs, &["plan", "run"], failing_plan).expect("plan run");
        let report: serde_json::Value = serde_json::from_slice(&report_bytes).expect("json");
        assert_eq!(report["ok"], false);
        assert_eq!(report["rolled_back"], true);
        assert_eq!(report["failed_at"], 1);

        // Tree has no surviving body after rollback.
        let tree_bytes = read_file(&mut fs, &["doc", "tree.json"]);
        let tree: serde_json::Value = serde_json::from_slice(&tree_bytes).expect("tree json");
        assert_eq!(
            tree["features"].as_array().map_or(0, Vec::len),
            0,
            "rolled-back plan must leave zero features"
        );

        // Stale plan revision refuses before step 0.
        let rev = fs.host().session().revision();
        let stale_plan = format!(
            r#"{{"steps":[{{"id":"doc.create_body","params":{{}}}}],"if_revision":{}}}"#,
            rev + 99
        );
        let stale_bytes = rw_file(&mut fs, &["plan", "run"], stale_plan.as_bytes()).expect("plan");
        let stale: serde_json::Value = serde_json::from_slice(&stale_bytes).expect("json");
        assert_eq!(stale["ok"], false);
        assert_eq!(stale["rolled_back"], false);
        assert_eq!(stale["steps"][0]["error"]["kind"], "stale_revision");
    }

    #[test]
    fn failed_write_transaction_cannot_commit_via_read() {
        let mut fs = CadioApFs::new(Host::new());
        let fid = Fid(30);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: fid,
            names: vec!["ctl".to_owned()],
        })
        .expect("walk");
        fs.handle(ApRequest::Open {
            fid,
            mode: OpenMode::ReadWrite,
        })
        .expect("open");
        fs.handle(ApRequest::Write {
            fid,
            offset: 0,
            data: br#"{"id":"doc.create_body","params":{"width":10}}"#.to_vec(),
        })
        .expect("first write");
        let err = fs
            .handle(ApRequest::Write {
                fid,
                offset: MAX_WIRE_FRAME_BYTES as u64,
                data: b"x".to_vec(),
            })
            .expect_err("overflow write must fail");
        assert_eq!(err, ErrorCode::BadRequest);

        let read_err = fs
            .handle(ApRequest::Read {
                fid,
                offset: 0,
                count: 4096,
            })
            .expect_err("read must not commit failed write");
        assert_eq!(read_err, ErrorCode::BadRequest);
        fs.handle(ApRequest::Clunk { fid }).expect("clunk");

        assert_eq!(read_file(&mut fs, &["doc", "revision"]), b"0\n");
    }

    #[test]
    fn large_read_chunk_is_capped_to_fit_wire_frame_limit() {
        let mut fs = CadioApFs::new(Host::new());
        let fid = Fid(31);
        let payload = vec![255u8; MAX_READ_CHUNK_BYTES + 1024];
        fs.fids.insert(
            fid,
            FidState {
                node: NodeId::DocTree,
                mode: Some(OpenMode::Read),
                snapshot_qid: None,
                read_buf: payload,
                write_buf: Vec::new(),
                committed: false,
                write_failed: false,
            },
        );
        let ApResponse::Read { data } = fs
            .handle(ApRequest::Read {
                fid,
                offset: 0,
                count: u32::MAX,
            })
            .expect("capped read")
        else {
            unreachable!();
        };
        assert_eq!(data.len(), MAX_READ_CHUNK_BYTES);
        let frame =
            super::super::ap_wire::WireResponseFrame::from_result(1, Ok(ApResponse::Read { data }));
        let mut encoded = Vec::new();
        super::super::ap_wire::write_response_frame(&mut encoded, &frame).expect("encode");
        assert!(
            encoded.len() <= MAX_WIRE_FRAME_BYTES,
            "encoded frame {} exceeds limit {}",
            encoded.len(),
            MAX_WIRE_FRAME_BYTES
        );
    }

    #[test]
    fn journal_qid_version_advances_past_ring_capacity() {
        let mut fs = CadioApFs::new(Host::new());
        for _ in 0..52 {
            let _ = rw_file(
                &mut fs,
                &["ctl"],
                br#"{"id":"observe.document","params":{}}"#,
            )
            .expect("ctl observe");
        }
        let fid = Fid(32);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: fid,
            names: vec!["journal".to_owned()],
        })
        .expect("walk");
        let ApResponse::Stat { stat } = fs.handle(ApRequest::Stat { fid }).expect("stat") else {
            unreachable!();
        };
        assert_eq!(stat.qid.version, 52);
        fs.handle(ApRequest::Clunk { fid }).expect("clunk");
    }

    #[test]
    fn opened_snapshot_fid_preserves_qid_across_concurrent_mutation() {
        let mut fs = CadioApFs::new(Host::new());
        let rev_fid = Fid(33);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: rev_fid,
            names: vec!["doc".to_owned(), "revision".to_owned()],
        })
        .expect("walk");
        let ApResponse::Open { qid: opened_qid } = fs
            .handle(ApRequest::Open {
                fid: rev_fid,
                mode: OpenMode::Read,
            })
            .expect("open")
        else {
            unreachable!();
        };
        assert_eq!(opened_qid.version, 0);

        // Mutate document on another fid while rev_fid remains open.
        let _ = rw_file(
            &mut fs,
            &["ctl"],
            br#"{"id":"doc.create_body","params":{"width":10,"height":10,"below":5,"above":5}}"#,
        )
        .expect("create body");

        let ApResponse::Stat { stat } = fs
            .handle(ApRequest::Stat { fid: rev_fid })
            .expect("stat opened fid")
        else {
            unreachable!();
        };
        assert_eq!(stat.qid.version, 0);
        let ApResponse::Read { data } = fs
            .handle(ApRequest::Read {
                fid: rev_fid,
                offset: 0,
                count: 64,
            })
            .expect("read opened fid")
        else {
            unreachable!();
        };
        assert_eq!(data, b"0\n");
        fs.handle(ApRequest::Clunk { fid: rev_fid }).expect("clunk");
    }

    #[test]
    fn capture_qid_version_advances_on_view_changes() {
        let mut fs = CadioApFs::new(Host::new());
        let cap_fid = Fid(34);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: cap_fid,
            names: vec!["view".to_owned(), "capture.png".to_owned()],
        })
        .expect("walk");
        let ApResponse::Stat { stat: before } =
            fs.handle(ApRequest::Stat { fid: cap_fid }).expect("stat")
        else {
            unreachable!();
        };

        // Change viewport display style without advancing document revision.
        let style_resp: serde_json::Value = serde_json::from_slice(
            &rw_file(
                &mut fs,
                &["ctl"],
                br#"{"id":"view.style","params":{"style":"wireframe"}}"#,
            )
            .expect("view.style"),
        )
        .expect("json");
        assert_eq!(style_resp["ok"], true);
        assert_eq!(fs.host().session().revision(), 0);

        let ApResponse::Stat { stat: after } =
            fs.handle(ApRequest::Stat { fid: cap_fid }).expect("stat")
        else {
            unreachable!();
        };
        assert!(
            after.qid.version > before.qid.version,
            "capture Qid version must advance on view changes"
        );
        fs.handle(ApRequest::Clunk { fid: cap_fid }).expect("clunk");
    }

    #[test]
    fn qid_version_advances_monotonically_across_doc_new_reset_and_doc_save() {
        let mut fs = CadioApFs::new(Host::new());
        let cap_fid = Fid(35);
        let tree_fid = Fid(36);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: cap_fid,
            names: vec!["view".to_owned(), "capture.png".to_owned()],
        })
        .expect("walk cap");
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: tree_fid,
            names: vec!["doc".to_owned(), "tree.json".to_owned()],
        })
        .expect("walk tree");

        // Create a body (revision -> 1).
        let _ = rw_file(
            &mut fs,
            &["ctl"],
            br#"{"id":"doc.create_body","params":{"width":10,"height":10,"below":5,"above":5}}"#,
        )
        .expect("create body");
        let ApResponse::Stat {
            stat: cap_after_create,
        } = fs.handle(ApRequest::Stat { fid: cap_fid }).expect("stat")
        else {
            unreachable!();
        };

        // Save document (metadata changes without advancing revision).
        let dir = std::env::temp_dir().join(format!("cadio-ap-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        fs.root_allow = vec![dir.clone()];
        let save_path = dir.join("saved.cadio");
        let ApResponse::Stat {
            stat: tree_before_save,
        } = fs.handle(ApRequest::Stat { fid: tree_fid }).expect("stat")
        else {
            unreachable!();
        };
        let save_req = serde_json::json!({
            "id": "doc.save",
            "params": { "path": save_path.display().to_string() },
            "allow_paths": [dir.display().to_string()],
        });
        let save_resp: serde_json::Value = serde_json::from_slice(
            &rw_file(&mut fs, &["ctl"], save_req.to_string().as_bytes()).expect("save"),
        )
        .expect("json");
        assert_eq!(save_resp["ok"], true);
        let ApResponse::Stat {
            stat: tree_after_save,
        } = fs.handle(ApRequest::Stat { fid: tree_fid }).expect("stat")
        else {
            unreachable!();
        };
        assert!(
            tree_after_save.qid.version > tree_before_save.qid.version,
            "tree Qid version must advance on doc.save metadata change"
        );

        // Reset document via doc.new (revision -> 0): capture Qid must still advance without collision.
        let _ = rw_file(
            &mut fs,
            &["ctl"],
            br#"{"id":"doc.new","params":{"discard":true}}"#,
        )
        .expect("doc.new");
        assert_eq!(fs.host().session().revision(), 0);
        let ApResponse::Stat {
            stat: cap_after_new,
        } = fs.handle(ApRequest::Stat { fid: cap_fid }).expect("stat")
        else {
            unreachable!();
        };
        assert!(
            cap_after_new.qid.version > cap_after_create.qid.version,
            "capture Qid version must not collide when revision resets to 0"
        );

        fs.handle(ApRequest::Clunk { fid: cap_fid }).expect("clunk");
        fs.handle(ApRequest::Clunk { fid: tree_fid })
            .expect("clunk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn omitted_allow_paths_inherits_root_allow_ceiling_on_ctl_and_plan_run() {
        let dir = std::env::temp_dir().join(format!("cadio-ap-inherit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let mut fs = CadioApFs::new(Host::new()).with_allow_paths(vec![dir.clone()]);

        // Omitting allow_paths on /ctl inherits root_allow.
        let ctl_file = dir.join("ctl-inherit.cadio");
        let ctl_raw = rw_file(
            &mut fs,
            &["ctl"],
            serde_json::json!({
                "id": "doc.save",
                "params": { "path": ctl_file.display().to_string() }
            })
            .to_string()
            .as_bytes(),
        )
        .expect("ctl save");
        let ctl_resp: serde_json::Value = serde_json::from_slice(&ctl_raw).expect("json");
        assert_eq!(ctl_resp["ok"], true, "{ctl_resp}");
        assert!(ctl_file.exists());

        // Omitting allow_paths on /plan/run inherits root_allow into plan steps.
        let plan_file = dir.join("plan-inherit.cadio");
        let plan_raw = rw_file(
            &mut fs,
            &["plan", "run"],
            serde_json::json!({
                "steps": [{
                    "id": "doc.save",
                    "params": { "path": plan_file.display().to_string() }
                }]
            })
            .to_string()
            .as_bytes(),
        )
        .expect("plan save");
        let plan_resp: serde_json::Value = serde_json::from_slice(&plan_raw).expect("json");
        assert_eq!(plan_resp["ok"], true, "{plan_resp}");
        assert!(plan_file.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_write_error_sets_write_failed_avoids_clunk_reexecution_and_resets_on_fresh_write() {
        let mut fs = CadioApFs::new(Host::new());
        let fid = Fid(40);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: fid,
            names: vec!["ctl".to_owned()],
        })
        .expect("walk");
        fs.handle(ApRequest::Open {
            fid,
            mode: OpenMode::ReadWrite,
        })
        .expect("open");

        // Write malformed JSON and trigger commit_write via Read -> Err(BadRequest).
        fs.handle(ApRequest::Write {
            fid,
            offset: 0,
            data: b"{invalid-json".to_vec(),
        })
        .expect("write bad json");
        assert_eq!(
            fs.handle(ApRequest::Read {
                fid,
                offset: 0,
                count: 4096,
            }),
            Err(ErrorCode::BadRequest)
        );
        // Subsequent Clunk must NOT re-execute commit_write or return BadRequest!
        assert_eq!(fs.handle(ApRequest::Clunk { fid }), Ok(ApResponse::Clunk));

        // Fresh offset == 0 write on a ReadWrite fid after write_failed clears error state and succeeds.
        let fid2 = Fid(41);
        fs.handle(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid: fid2,
            names: vec!["ctl".to_owned()],
        })
        .expect("walk2");
        fs.handle(ApRequest::Open {
            fid: fid2,
            mode: OpenMode::ReadWrite,
        })
        .expect("open2");
        fs.handle(ApRequest::Write {
            fid: fid2,
            offset: 0,
            data: b"{broken".to_vec(),
        })
        .expect("write2");
        assert_eq!(
            fs.handle(ApRequest::Read {
                fid: fid2,
                offset: 0,
                count: 4096,
            }),
            Err(ErrorCode::BadRequest)
        );
        // Retry on the same fid with offset == 0.
        fs.handle(ApRequest::Write {
            fid: fid2,
            offset: 0,
            data: br#"{"id":"observe.document","params":{}}"#.to_vec(),
        })
        .expect("fresh write resets write_failed");
        let ApResponse::Read { data } = fs
            .handle(ApRequest::Read {
                fid: fid2,
                offset: 0,
                count: 8192,
            })
            .expect("read succeeds after reset")
        else {
            unreachable!();
        };
        let resp: serde_json::Value = serde_json::from_slice(&data).expect("json");
        assert_eq!(resp["ok"], true);
        fs.handle(ApRequest::Clunk { fid: fid2 }).expect("clunk2");
    }
}

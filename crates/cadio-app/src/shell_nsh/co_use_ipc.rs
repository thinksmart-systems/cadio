//! Default-on `0600` same-UID `nsh-agent/0.3` Human-Agent Co-use Unix socket (`cadio.sock`)
//! and atomic `app.json` discovery manifest (`nsh-desktop` Invariant 6).
//!
//! Backs `ping`, `snapshot`, `query`, `act`, and `observe` directly with Cadio's live
//! `nsh-ui-sdk` [`AgentRegistry`] on the NSH engine thread without moving the cursor or stealing
//! foreground focus, and emits a dual-compatible `app.json` manifest readable by both
//! `nsh-ui-sdk` and Alan's `desktopfs` (`systems.thinksmart.cadio`).

use std::collections::VecDeque;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nsh_core::element::{Signal, cleanup, spawn};
use nsh_ui_agent::ipc::{
    DispatchOptions, IpcRequest, IpcResponse, IpcServer, IpcServerOptions, dispatch_request_with,
};
use nsh_ui_agent::{AgentActionRequest, AgentRegistry, AllowDecision, with_agent_actor};
use serde::Serialize;

use crate::agent::ap_server::validate_socket_path_len;
use crate::agent::channel;
use crate::agent::transport::{DirPolicy, ensure_private_dir};
use crate::session::program::atomic_write_private;

/// Filename of Cadio's default-on `nsh-agent/0.3` control socket inside `channel::run_dir()`.
pub const NSH_AGENT_SOCKET_NAME: &str = "cadio.sock";
/// Filename of the atomic `0600` discovery manifest beside `cadio.sock`.
pub const NSH_APP_MANIFEST_NAME: &str = "app.json";
/// Canonical bundle / app identifier advertised to Alan's `desktopfs`.
pub const CADIO_APP_ID: &str = "systems.thinksmart.cadio";
/// Canonical short app name advertised to `nsh-ui-sdk` discovery.
pub const CADIO_APP_NAME: &str = "cadio";

const ENV_IPC_ENABLE: &str = "NSH_AGENT_IPC";
const DISPATCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Dual-compatible `app.json` manifest understood by both Alan's `desktopfs`
/// (`NshAppDiscoveryManifest`: `app_id`, `uid`, `socket`, `started_at`) and `nsh-ui-sdk`
/// (`AppDiscoveryManifest`: `app`, `socketPath`, `startedAtMs`, `capabilities`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CadioAppManifest {
    pub protocol: &'static str,
    pub app: &'static str,
    pub app_id: &'static str,
    pub pid: u32,
    pub uid: u32,
    #[serde(rename = "socketPath")]
    pub socket_path: PathBuf,
    pub socket: PathBuf,
    #[serde(rename = "startedAtMs")]
    pub started_at_ms: u64,
    pub started_at: u64,
    pub capabilities: [&'static str; 4],
}

fn is_co_use_ipc_enabled(env_value: Option<&str>) -> bool {
    !env_value.map(str::trim).is_some_and(|v| {
        v == "0"
            || v.eq_ignore_ascii_case("false")
            || v.eq_ignore_ascii_case("no")
            || v.eq_ignore_ascii_case("off")
    })
}

fn confirm_policy(req: &AgentActionRequest) -> AllowDecision {
    if req.confirm.is_some() {
        AllowDecision::RequireConfirmation
    } else {
        AllowDecision::Allow
    }
}

struct PendingUiRequest {
    request: IpcRequest,
    reply: mpsc::SyncSender<IpcResponse>,
    cancelled: Arc<AtomicBool>,
}

struct ManifestGuard {
    path: PathBuf,
    identity: (u64, u64),
}

impl Drop for ManifestGuard {
    fn drop(&mut self) {
        if let Ok(meta) = std::fs::symlink_metadata(&self.path)
            && meta.file_type().is_file()
            && (meta.dev(), meta.ino()) == self.identity
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct CoUseIpcGuard {
    closed: Arc<AtomicBool>,
    pending_cancel: Arc<Mutex<VecDeque<Arc<AtomicBool>>>>,
    manifest: Option<ManifestGuard>,
    server: Option<IpcServer>,
}

impl Drop for CoUseIpcGuard {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Ok(mut queue) = self.pending_cancel.lock() {
            while let Some(flag) = queue.pop_front() {
                flag.store(true, Ordering::Release);
            }
        }
        drop(self.manifest.take());
        drop(self.server.take());
    }
}

fn write_manifest(dir: &Path, socket_path: &Path) -> io::Result<ManifestGuard> {
    let sock_meta = std::fs::symlink_metadata(socket_path)?;
    let uid = sock_meta.uid();
    let now_dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let started_at_ms = u64::try_from(now_dur.as_millis()).unwrap_or(u64::MAX);
    let started_at = now_dur.as_secs();
    let manifest = CadioAppManifest {
        protocol: "nsh-agent/0.3",
        app: CADIO_APP_NAME,
        app_id: CADIO_APP_ID,
        pid: std::process::id(),
        uid,
        socket_path: socket_path.to_path_buf(),
        socket: socket_path.to_path_buf(),
        started_at_ms,
        started_at,
        capabilities: ["snapshot", "query", "act", "observe"],
    };
    let mut bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| io::Error::other(e.to_string()))?;
    bytes.push(b'\n');
    let path = dir.join(NSH_APP_MANIFEST_NAME);
    atomic_write_private(&path, &bytes)?;
    let meta = std::fs::symlink_metadata(&path)?;
    Ok(ManifestGuard {
        path,
        identity: (meta.dev(), meta.ino()),
    })
}

/// Mount Cadio's default-on `0600` same-UID `nsh-agent/0.3` control socket (`cadio.sock`) and
/// `app.json` discovery manifest on the active NSH `Owner`.
pub(super) fn mount(registry: AgentRegistry, directory: Option<PathBuf>, changed: Signal<u64>) {
    let env_val = std::env::var(ENV_IPC_ENABLE).ok();
    if !is_co_use_ipc_enabled(env_val.as_deref()) {
        return;
    }

    let dir = match directory {
        Some(dir) => dir,
        None => match channel::run_dir() {
            Ok(dir) => dir,
            Err(err) => {
                tracing::warn!(
                    target: "cadio::co_use_ipc",
                    %err,
                    "skipping nsh-agent/0.3 socket: runtime directory unavailable"
                );
                return;
            }
        },
    };
    if let Err(err) = ensure_private_dir(&dir, DirPolicy::RequireExistingPrivate) {
        tracing::warn!(
            target: "cadio::co_use_ipc",
            dir = %dir.display(),
            %err,
            "skipping nsh-agent/0.3 socket: private directory check failed"
        );
        return;
    }

    let socket_path = dir.join(NSH_AGENT_SOCKET_NAME);
    if let Err(err) = validate_socket_path_len(&socket_path) {
        tracing::warn!(
            target: "cadio::co_use_ipc",
            socket = %socket_path.display(),
            %err,
            "skipping nsh-agent/0.3 socket: path exceeds Unix socket length limit"
        );
        return;
    }

    if registry.app_name().is_none() {
        registry.set_app_name(CADIO_APP_NAME);
    }

    let (tx, rx) = async_channel::bounded::<PendingUiRequest>(32);
    let closed = Arc::new(AtomicBool::new(false));
    let pending_cancel: Arc<Mutex<VecDeque<Arc<AtomicBool>>>> =
        Arc::new(Mutex::new(VecDeque::new()));

    let dispatch_tx = tx.clone();
    let dispatch_closed = Arc::clone(&closed);
    let dispatch_pending = Arc::clone(&pending_cancel);
    let options = IpcServerOptions::dispatched(move |req: IpcRequest| {
        let req_id = req.id.clone();
        if dispatch_closed.load(Ordering::Acquire) {
            return IpcResponse::err(req_id, "closed", "Cadio nsh-agent IPC dispatcher closed");
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let _tracking = PendingCancelRegistration::register(&dispatch_pending, &cancelled);
        if dispatch_tx
            .send_blocking(PendingUiRequest {
                request: req,
                reply: reply_tx,
                cancelled: Arc::clone(&cancelled),
            })
            .is_err()
        {
            cancelled.store(true, Ordering::Release);
            return IpcResponse::err(req_id, "closed", "Cadio nsh-agent IPC queue closed");
        }
        match reply_rx.recv_timeout(DISPATCH_TIMEOUT) {
            Ok(resp) => resp,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                cancelled.store(true, Ordering::Release);
                IpcResponse::err(req_id, "timeout", "Timed out waiting for Cadio UI thread")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                cancelled.store(true, Ordering::Release);
                IpcResponse::err(req_id, "closed", "Cadio nsh-agent IPC stopped")
            }
        }
    })
    .with_registry(registry.clone());

    let server = match IpcServer::bind_with(&socket_path, options) {
        Ok(server) => server,
        Err(err) => {
            tracing::warn!(
                target: "cadio::co_use_ipc",
                socket = %socket_path.display(),
                %err,
                "could not bind nsh-agent/0.3 control socket"
            );
            return;
        }
    };

    let manifest = match write_manifest(&dir, &socket_path) {
        Ok(guard) => Some(guard),
        Err(err) => {
            tracing::warn!(
                target: "cadio::co_use_ipc",
                dir = %dir.display(),
                %err,
                "could not write nsh-agent/0.3 app.json discovery manifest"
            );
            None
        }
    };

    let guard = Arc::new(Mutex::new(Some(CoUseIpcGuard {
        closed,
        pending_cancel,
        manifest,
        server: Some(server),
    })));
    let close_tx = tx;
    let close_guard = Arc::clone(&guard);
    cleanup(move || {
        close_tx.close();
        if let Ok(mut slot) = close_guard.lock() {
            slot.take();
        }
    });

    let _pump = spawn(async move {
        while let Ok(item) = rx.recv().await {
            if item.cancelled.load(Ordering::Acquire) {
                continue;
            }
            let is_act = item.request.method == "act";
            let response = nsh_ui_sdk::with_agent_action_guard(|| {
                with_agent_actor(super::cadio_agent_actor(), || {
                    dispatch_request_with(
                        &registry,
                        &item.request,
                        DispatchOptions::new()
                            .with_allow_decision(&confirm_policy)
                            .with_cancel(&item.cancelled),
                    )
                })
            });
            let _ = item.reply.send(response);
            if is_act {
                changed.update(|v| *v = v.wrapping_add(1));
            }
        }
    });
}

struct PendingCancelRegistration<'a> {
    queue: &'a Mutex<VecDeque<Arc<AtomicBool>>>,
    flag: Arc<AtomicBool>,
}

impl<'a> PendingCancelRegistration<'a> {
    fn register(queue: &'a Mutex<VecDeque<Arc<AtomicBool>>>, flag: &Arc<AtomicBool>) -> Self {
        if let Ok(mut q) = queue.lock() {
            q.retain(|entry| !entry.load(Ordering::Relaxed));
            q.push_back(Arc::clone(flag));
        }
        Self {
            queue,
            flag: Arc::clone(flag),
        }
    }
}

impl Drop for PendingCancelRegistration<'_> {
    fn drop(&mut self) {
        if let Ok(mut q) = self.queue.lock() {
            q.retain(|entry| !Arc::ptr_eq(entry, &self.flag) && !entry.load(Ordering::Relaxed));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_cancel_registration_removes_completed_entries_on_drop() {
        let queue = Mutex::new(VecDeque::new());
        for _ in 0..8 {
            let flag = Arc::new(AtomicBool::new(false));
            let reg = PendingCancelRegistration::register(&queue, &flag);
            assert_eq!(queue.lock().expect("lock").len(), 1);
            drop(reg);
            assert!(
                queue.lock().expect("lock").is_empty(),
                "completed IPC request must not accumulate in pending_cancel"
            );
        }
    }
}

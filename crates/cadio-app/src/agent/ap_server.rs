//! Unix domain socket and stdio transports for Cadio's `aP` FileServer (`cadio.ap.sock`).
//!
//! Speaks raw framed `aP` v1 (`WireRequestFrame` / `WireResponseFrame` newline-delimited
//! JSON, matching `alan_ap::export_file_server`) over a same-user `0600` Unix socket
//! inside a `0700` private directory, with zero `unsafe` code in `cadio-app`.
//!
//! Concurrent multi-client serving delegates to `alan_app_sdk::serve_fileserver_unix`,
//! providing per-connection FID table isolation (`ConnectionScopedFileServer`), fail-closed
//! kernel peer-UID verification (`LOCAL_PEERCRED` / `SO_PEERCRED`), macOS/Linux `sun_path`
//! length validation, and `(dev, ino)` inode-verified cleanup.

use std::future::Future;
use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::thread;

use alan_app_sdk::alan_ap;
use tokio::sync::{mpsc, oneshot};

use super::ap_fs::{CadioApBackend, CadioApFs};
use super::ap_wire::{
    ApRequest, ApResponse, ErrorCode, Fid, FileKind, Offset, OpenMode, Qid, Stat, WireError,
    WireRequestFrame, WireResponseFrame, read_request_frame, read_response_frame,
    write_request_frame, write_response_frame,
};
use super::channel;

/// Default filename for Cadio's `aP` FileServer socket inside `channel::run_dir()`.
pub const AP_SOCKET_NAME: &str = "cadio.ap.sock";

/// One `aP` operation forwarded from a concurrent socket connection to the single-owner
/// [`CadioApFs`] thread (headless CLI worker or NSH UI thread).
pub struct ApRpc {
    pub request: ApRequest,
    pub reply: oneshot::Sender<Result<ApResponse, ErrorCode>>,
}

/// Validate that `socket` fits within the platform's `sockaddr_un.sun_path` byte limit
/// (103 bytes on macOS/BSD, 107 bytes on Linux).
pub fn validate_socket_path_len(socket: &Path) -> io::Result<()> {
    let byte_len = socket.as_os_str().as_bytes().len();
    #[cfg(target_os = "macos")]
    const MAX_SUN_PATH: usize = 103;
    #[cfg(not(target_os = "macos"))]
    const MAX_SUN_PATH: usize = 107;
    if byte_len > MAX_SUN_PATH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "aP socket path exceeds {MAX_SUN_PATH}-byte Unix domain socket limit ({byte_len} bytes): {}",
                socket.display()
            ),
        ));
    }
    Ok(())
}

/// Validate and prepare `socket` for binding: absolute path resolution, `sun_path` limit,
/// private `0700` same-UID directory (never mutating an existing non-private directory),
/// refusal of symlinks/regular files/live sockets, and removal of stale sockets.
fn prepare_ap_socket_path(socket: &Path) -> io::Result<PathBuf> {
    let abs = if socket.is_absolute() {
        socket.to_path_buf()
    } else {
        std::env::current_dir()?.join(socket)
    };
    validate_socket_path_len(&abs)?;
    let dir = abs.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "aP socket path must have a parent directory",
        )
    })?;
    ensure_private_dir(dir)?;

    if let Ok(meta) = std::fs::symlink_metadata(&abs) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "aP socket path must not be a symbolic link",
            ));
        }
        if !meta.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "aP socket path already exists and is not a Unix domain socket",
            ));
        }
        if UnixStream::connect(&abs).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "aP socket path is already served by a live process",
            ));
        }
        std::fs::remove_file(&abs)?;
    }
    Ok(abs)
}

fn unlink_socket_if_identity_matches(socket: &Path, expected_identity: (u64, u64)) {
    if let Ok(meta) = std::fs::symlink_metadata(socket)
        && meta.file_type().is_socket()
        && (meta.dev(), meta.ino()) == expected_identity
    {
        let _ = std::fs::remove_file(socket);
    }
}

/// Running concurrent multi-client `aP` Unix socket server backed by
/// `alan_app_sdk::serve_fileserver_unix` (per-connection FID isolation, kernel peer-UID
/// verification, `0600` permissions, and inode-verified unlink).
pub struct ApServerHandle {
    socket: PathBuf,
    owned_dir: Option<PathBuf>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl ApServerHandle {
    /// Absolute path of the bound `cadio.ap.sock` Unix domain socket.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Mark an owned temporary socket directory for removal on shutdown (once empty).
    pub fn with_owned_dir(mut self, dir: PathBuf) -> Self {
        self.owned_dir = Some(dir);
        self
    }

    /// Stop accepting new connections, abort active socket tasks, wait for the runtime thread,
    /// unlink the socket (inode-verified), and remove any empty owned directory.
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
        if let Some(dir) = self.owned_dir.take() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

impl Drop for ApServerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Unix domain socket listener serving a [`CadioApFs`] over framed `aP` v1.
pub struct ApServer {
    socket: PathBuf,
    socket_identity: (u64, u64),
    listener: UnixListener,
}

impl ApServer {
    /// Open `cadio.ap.sock` in Cadio's default private runtime directory.
    pub fn open() -> io::Result<Self> {
        Self::open_in(&channel::run_dir()?)
    }

    /// Open `cadio.ap.sock` inside a specified private directory.
    pub fn open_in(dir: &Path) -> io::Result<Self> {
        Self::open_at(&dir.join(AP_SOCKET_NAME))
    }

    /// Open an `aP` Unix socket at an explicit path, enforcing private directory, `sun_path`
    /// length, and `0600` socket permissions without following symlinks.
    pub fn open_at(socket: &Path) -> io::Result<Self> {
        let abs = prepare_ap_socket_path(socket)?;
        let listener = UnixListener::bind(&abs)?;
        std::fs::set_permissions(&abs, std::fs::Permissions::from_mode(0o600))?;
        let meta = std::fs::symlink_metadata(&abs)?;
        Ok(Self {
            socket: abs,
            socket_identity: (meta.dev(), meta.ino()),
            listener,
        })
    }

    /// Spawn a hardened concurrent multi-client `aP` Unix socket server at `socket`.
    ///
    /// Every accepted connection is peer-UID verified (`LOCAL_PEERCRED` / `SO_PEERCRED`) and
    /// isolated with its own per-connection FID table via `alan_app_sdk::serve_fileserver_unix`.
    /// Requests arrive on the returned [`mpsc::Receiver<ApRpc>`] for deterministic execution on
    /// the owner thread.
    pub fn spawn_channel(socket: &Path) -> io::Result<(ApServerHandle, mpsc::Receiver<ApRpc>)> {
        let abs = prepare_ap_socket_path(socket)?;
        let (rpc_tx, rpc_rx) = mpsc::channel::<ApRpc>(128);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<io::Result<()>>(1);
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let sock_for_thread = abs.clone();

        let thread = thread::Builder::new()
            .name("cadio-ap-server".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                rt.block_on(async move {
                    let server: Arc<dyn alan_ap::FileServer> =
                        Arc::new(ChannelApFileServer::new(rpc_tx));
                    let handle =
                        match alan_app_sdk::serve_fileserver_unix(&sock_for_thread, server).await {
                            Ok(handle) => {
                                let _ = ready_tx.send(Ok(()));
                                handle
                            }
                            Err(err) => {
                                let _ = ready_tx.send(Err(io::Error::other(err.to_string())));
                                return;
                            }
                        };
                    let _ = shutdown_rx.await;
                    let _ = handle.shutdown().await;
                });
            })?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok((
                ApServerHandle {
                    socket: abs,
                    owned_dir: None,
                    shutdown_tx: Some(shutdown_tx),
                    thread: Some(thread),
                },
                rpc_rx,
            )),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(io::Error::other("aP server thread exited during startup"))
            }
        }
    }

    /// Spawn a concurrent multi-client `aP` Unix socket server at `dir/cadio.ap.sock`.
    pub fn spawn_channel_in(dir: &Path) -> io::Result<(ApServerHandle, mpsc::Receiver<ApRpc>)> {
        Self::spawn_channel(&dir.join(AP_SOCKET_NAME))
    }

    /// Bind `socket` and concurrently serve `fs` until shutdown or transport error.
    pub fn serve_host_at<B: CadioApBackend>(
        socket: &Path,
        mut fs: CadioApFs<B>,
        on_ready: impl FnOnce(&Path),
    ) -> io::Result<()> {
        let (handle, mut rx) = Self::spawn_channel(socket)?;
        on_ready(handle.socket());
        while let Some(rpc) = rx.blocking_recv() {
            let result = fs.handle(rpc.request);
            let _ = rpc.reply.send(result);
        }
        drop(handle);
        Ok(())
    }

    /// Path of the bound Unix socket.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Accept one raw Unix stream connection on this `aP` listener.
    pub fn accept(&self) -> io::Result<UnixStream> {
        self.listener.accept().map(|(stream, _)| stream)
    }

    /// Accept and serve a single client connection until EOF or transport error.
    pub fn serve_one<B: CadioApBackend>(&self, fs: &mut CadioApFs<B>) -> Result<(), WireError> {
        let (stream, _) = self.listener.accept()?;
        let result = serve_stream(stream, fs);
        fs.reset_fids();
        result
    }

    /// Serve `fs` concurrently over `self.socket()` until shutdown.
    pub fn serve<B: CadioApBackend>(self, fs: CadioApFs<B>) -> io::Result<()> {
        let socket = self.socket.clone();
        drop(self);
        Self::serve_host_at(&socket, fs, |_| {})
    }

    /// Remove the socket file on shutdown only if its `(dev, ino)` still matches what we bound.
    pub fn close(&self) {
        unlink_socket_if_identity_matches(&self.socket, self.socket_identity);
    }
}

impl Drop for ApServer {
    fn drop(&mut self) {
        self.close();
    }
}

fn serve_stream<B: CadioApBackend>(
    mut stream: UnixStream,
    fs: &mut CadioApFs<B>,
) -> Result<(), WireError> {
    let mut reader = BufReader::new(stream.try_clone()?);
    serve_ap_stdio(&mut reader, &mut stream, fs)
}

/// Serve LF-delimited JSON `aP` v1 wire frames over arbitrary `BufRead` / `Write` streams
/// (used by `cadio agent ap --stdio` and tests).
pub fn serve_ap_stdio<R: BufRead, W: Write, B: CadioApBackend>(
    reader: &mut R,
    writer: &mut W,
    fs: &mut CadioApFs<B>,
) -> Result<(), WireError> {
    while let Some(frame) = read_request_frame(reader)? {
        let result = fs.handle(frame.request);
        let response = WireResponseFrame::from_result(frame.tag, result);
        write_response_frame(writer, &response)?;
    }
    Ok(())
}

/// Transparently proxy LF-delimited JSON `aP` v1 frames between `reader`/`writer` (stdio)
/// and an existing live `cadio.ap.sock` Unix domain socket.
pub fn proxy_ap_stdio<R, W>(
    mut reader: R,
    mut writer: W,
    mut stream: UnixStream,
) -> Result<(), WireError>
where
    R: BufRead,
    W: Write + Send + 'static,
{
    struct ProxyState {
        in_flight: usize,
        peer_closed: bool,
    }
    struct NotifyPeerClosed(Arc<(std::sync::Mutex<ProxyState>, std::sync::Condvar)>);
    impl Drop for NotifyPeerClosed {
        fn drop(&mut self) {
            let (lock, cvar) = &*self.0;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.peer_closed = true;
            cvar.notify_all();
        }
    }

    let state = Arc::new((
        std::sync::Mutex::new(ProxyState {
            in_flight: 0,
            peer_closed: false,
        }),
        std::sync::Condvar::new(),
    ));
    let pump_state = Arc::clone(&state);
    let mut sock_reader = BufReader::new(stream.try_clone()?);
    let response_pump = thread::Builder::new()
        .name("cadio-ap-stdio-proxy".into())
        .spawn(move || -> Result<(), WireError> {
            let _notify_closed = NotifyPeerClosed(Arc::clone(&pump_state));
            while let Some(resp) = read_response_frame(&mut sock_reader)? {
                write_response_frame(&mut writer, &resp)?;
                let (lock, cvar) = &*pump_state;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                guard.in_flight = guard.in_flight.saturating_sub(1);
                if guard.in_flight == 0 {
                    cvar.notify_all();
                }
            }
            Ok(())
        })?;

    let req_result = (|| -> Result<(), WireError> {
        while let Some(frame) = read_request_frame(&mut reader)? {
            {
                let (lock, _) = &*state;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                guard.in_flight = guard.in_flight.saturating_add(1);
            }
            if let Err(err) = write_request_frame(&mut stream, &frame) {
                let (lock, cvar) = &*state;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                guard.in_flight = guard.in_flight.saturating_sub(1);
                cvar.notify_all();
                return Err(err);
            }
        }
        Ok(())
    })();

    if req_result.is_ok() {
        // Wait for replies to all forwarded requests before half-closing the Unix socket;
        // `alan_ap::export_file_server` stops servicing the connection as soon as it sees EOF.
        let (lock, cvar) = &*state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while guard.in_flight > 0 && !guard.peer_closed {
            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
    let _ = stream.shutdown(Shutdown::Write);
    let resp_result = response_pump
        .join()
        .unwrap_or_else(|_| Err(WireError::Io(io::Error::other("aP proxy thread panicked"))));
    req_result?;
    resp_result
}

/// Adapter implementing `alan_ap::FileServer` over an [`mpsc::Sender<ApRpc>`] channel with zero
/// `async-trait` or `unsafe` dependencies.
struct ChannelApFileServer {
    tx: mpsc::Sender<ApRpc>,
}

impl ChannelApFileServer {
    fn new(tx: mpsc::Sender<ApRpc>) -> Self {
        Self { tx }
    }

    async fn call(&self, request: ApRequest) -> Result<ApResponse, alan_ap::ErrorCode> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(ApRpc {
                request,
                reply: reply_tx,
            })
            .await
            .map_err(|_| alan_ap::ErrorCode::Io)?;
        match reply_rx.await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(code)) => Err(to_alan_error(code)),
            Err(_) => Err(alan_ap::ErrorCode::Io),
        }
    }
}

fn to_wire_fid(fid: alan_ap::Fid) -> Fid {
    Fid(fid.0)
}

fn to_wire_open_mode(mode: alan_ap::OpenMode) -> OpenMode {
    match mode {
        alan_ap::OpenMode::Read => OpenMode::Read,
        alan_ap::OpenMode::Write => OpenMode::Write,
        alan_ap::OpenMode::WriteExclusive => OpenMode::WriteExclusive,
        alan_ap::OpenMode::ReadWrite => OpenMode::ReadWrite,
    }
}

fn to_wire_file_kind(kind: alan_ap::FileKind) -> FileKind {
    match kind {
        alan_ap::FileKind::Dir => FileKind::Dir,
        alan_ap::FileKind::File => FileKind::File,
        alan_ap::FileKind::Stream => FileKind::Stream,
        alan_ap::FileKind::Clone => FileKind::Clone,
    }
}

fn to_alan_file_kind(kind: FileKind) -> alan_ap::FileKind {
    match kind {
        FileKind::Dir => alan_ap::FileKind::Dir,
        FileKind::File => alan_ap::FileKind::File,
        FileKind::Stream => alan_ap::FileKind::Stream,
        FileKind::Clone => alan_ap::FileKind::Clone,
    }
}

fn to_alan_qid(qid: Qid) -> alan_ap::Qid {
    alan_ap::Qid {
        kind: to_alan_file_kind(qid.kind),
        version: qid.version,
        path: qid.path,
    }
}

fn to_alan_stat(stat: Stat) -> alan_ap::Stat {
    alan_ap::Stat {
        name: stat.name,
        qid: to_alan_qid(stat.qid),
        length: stat.length,
        executable: stat.executable,
        writable: stat.writable,
    }
}

fn to_alan_error(code: ErrorCode) -> alan_ap::ErrorCode {
    match code {
        ErrorCode::NotFound => alan_ap::ErrorCode::NotFound,
        ErrorCode::NoAccess => alan_ap::ErrorCode::NoAccess,
        ErrorCode::RateLimited => alan_ap::ErrorCode::RateLimited,
        ErrorCode::BadRequest => alan_ap::ErrorCode::BadRequest,
        ErrorCode::NotDirectory => alan_ap::ErrorCode::NotDirectory,
        ErrorCode::IsDirectory => alan_ap::ErrorCode::IsDirectory,
        ErrorCode::Unsupported => alan_ap::ErrorCode::Unsupported,
        ErrorCode::Io => alan_ap::ErrorCode::Io,
    }
}

impl alan_ap::FileServer for ChannelApFileServer {
    fn walk<'life0, 'life1, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
        newfid: alan_ap::Fid,
        names: &'life1 [String],
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<alan_ap::Qid, alan_ap::ErrorCode>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let names = names.to_vec();
        Box::pin(async move {
            match self
                .call(ApRequest::Walk {
                    fid: to_wire_fid(fid),
                    newfid: to_wire_fid(newfid),
                    names,
                })
                .await?
            {
                ApResponse::Walk { qid } => Ok(to_alan_qid(qid)),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn open<'life0, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
        mode: alan_ap::OpenMode,
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<alan_ap::Qid, alan_ap::ErrorCode>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self
                .call(ApRequest::Open {
                    fid: to_wire_fid(fid),
                    mode: to_wire_open_mode(mode),
                })
                .await?
            {
                ApResponse::Open { qid } => Ok(to_alan_qid(qid)),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn read<'life0, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
        offset: Offset,
        count: u32,
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<Vec<u8>, alan_ap::ErrorCode>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self
                .call(ApRequest::Read {
                    fid: to_wire_fid(fid),
                    offset,
                    count,
                })
                .await?
            {
                ApResponse::Read { data } => Ok(data),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn write<'life0, 'life1, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
        offset: Offset,
        data: &'life1 [u8],
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<u32, alan_ap::ErrorCode>> + Send + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let data = data.to_vec();
        Box::pin(async move {
            match self
                .call(ApRequest::Write {
                    fid: to_wire_fid(fid),
                    offset,
                    data,
                })
                .await?
            {
                ApResponse::Write { count } => Ok(count),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn stat<'life0, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<alan_ap::Stat, alan_ap::ErrorCode>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self
                .call(ApRequest::Stat {
                    fid: to_wire_fid(fid),
                })
                .await?
            {
                ApResponse::Stat { stat } => Ok(to_alan_stat(stat)),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn create<'life0, 'life1, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
        newfid: alan_ap::Fid,
        name: &'life1 str,
        kind: alan_ap::FileKind,
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<alan_ap::Qid, alan_ap::ErrorCode>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let name = name.to_owned();
        Box::pin(async move {
            match self
                .call(ApRequest::Create {
                    fid: to_wire_fid(fid),
                    newfid: to_wire_fid(newfid),
                    name,
                    kind: to_wire_file_kind(kind),
                })
                .await?
            {
                ApResponse::Create { qid } => Ok(to_alan_qid(qid)),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn remove<'life0, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
    ) -> Pin<
        Box<dyn Future<Output = std::result::Result<(), alan_ap::ErrorCode>> + Send + 'async_trait>,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self
                .call(ApRequest::Remove {
                    fid: to_wire_fid(fid),
                })
                .await?
            {
                ApResponse::Remove => Ok(()),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }

    fn clunk<'life0, 'async_trait>(
        &'life0 self,
        fid: alan_ap::Fid,
    ) -> Pin<
        Box<dyn Future<Output = std::result::Result<(), alan_ap::ErrorCode>> + Send + 'async_trait>,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self
                .call(ApRequest::Clunk {
                    fid: to_wire_fid(fid),
                })
                .await?
            {
                ApResponse::Clunk => Ok(()),
                _ => Err(alan_ap::ErrorCode::Io),
            }
        })
    }
}

pub(crate) fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "aP socket directory must not be a symbolic link",
                ));
            }
            if !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "aP socket directory path must be a directory",
                ));
            }
            if meta.mode() & 0o077 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "existing aP socket directory must have 0700 permissions",
                ));
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir)?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        Err(err) => return Err(err),
    }
    let dir_meta = std::fs::symlink_metadata(dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "aP socket directory must be a private directory",
        ));
    }
    if dir_meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "aP socket directory must not be accessible to group or others",
        ));
    }
    // Verify the directory owner matches current effective UID using safe std::fs metadata.
    let probe = dir.join(format!(".ap-owner-probe.{}", std::process::id()));
    let _ = std::fs::remove_file(&probe);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&probe)?;
    let owner_matches = file.metadata()?.uid() == dir_meta.uid();
    drop(file);
    let _ = std::fs::remove_file(&probe);
    if !owner_matches {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "aP socket directory must be owned by the current user",
        ));
    }
    Ok(())
}

/// Synchronous `aP` v1 client over a Unix domain socket (used by integration tests and probes).
pub struct ApClient {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next_tag: u64,
    next_fid: u64,
}

impl ApClient {
    /// Connect to an exported `aP` Unix domain socket.
    pub fn connect(socket: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(socket)?;
        let reader = BufReader::new(stream.try_clone()?);
        Ok(Self {
            stream,
            reader,
            next_tag: 1,
            next_fid: 1,
        })
    }

    /// Allocate a fresh client-side fid.
    pub fn alloc_fid(&mut self) -> Fid {
        let fid = Fid(self.next_fid);
        self.next_fid += 1;
        fid
    }

    /// Send one `aP` request and return its decoded response or protocol `ErrorCode`.
    pub fn call(&mut self, request: ApRequest) -> Result<Result<ApResponse, ErrorCode>, WireError> {
        let tag = self.next_tag;
        self.next_tag += 1;
        write_request_frame(&mut self.stream, &WireRequestFrame { tag, request })?;
        let Some(frame) = read_response_frame(&mut self.reader)? else {
            return Err(WireError::TruncatedFrame);
        };
        let (resp_tag, result) = frame.into_result();
        if resp_tag != tag {
            return Err(WireError::Io(io::Error::other(format!(
                "aP response tag mismatch: expected {tag}, got {resp_tag}"
            ))));
        }
        Ok(result)
    }

    /// Walk `names` from `Fid::ROOT`, returning the newly bound fid.
    pub fn walk(&mut self, names: &[&str]) -> Result<Result<Fid, ErrorCode>, WireError> {
        let newfid = self.alloc_fid();
        let names = names.iter().map(|s| (*s).to_owned()).collect();
        match self.call(ApRequest::Walk {
            fid: Fid::ROOT,
            newfid,
            names,
        })? {
            Ok(ApResponse::Walk { .. }) => Ok(Ok(newfid)),
            Ok(_) => Err(WireError::Io(io::Error::other(
                "unexpected response to walk",
            ))),
            Err(code) => Ok(Err(code)),
        }
    }

    /// Read an entire file or directory listing by path.
    pub fn read_path(&mut self, names: &[&str]) -> Result<Result<Vec<u8>, ErrorCode>, WireError> {
        let fid = match self.walk(names)? {
            Ok(fid) => fid,
            Err(code) => return Ok(Err(code)),
        };
        if let Err(code) = self.call(ApRequest::Open {
            fid,
            mode: OpenMode::Read,
        })? {
            let _ = self.call(ApRequest::Clunk { fid });
            return Ok(Err(code));
        }
        let mut out = Vec::new();
        loop {
            match self.call(ApRequest::Read {
                fid,
                offset: out.len() as u64,
                count: 65536,
            })? {
                Ok(ApResponse::Read { data }) => {
                    if data.is_empty() {
                        break;
                    }
                    out.extend_from_slice(&data);
                }
                Ok(_) => {
                    let _ = self.call(ApRequest::Clunk { fid });
                    return Err(WireError::Io(io::Error::other(
                        "unexpected response to read",
                    )));
                }
                Err(code) => {
                    let _ = self.call(ApRequest::Clunk { fid });
                    return Ok(Err(code));
                }
            }
        }
        let _ = self.call(ApRequest::Clunk { fid })?;
        Ok(Ok(out))
    }

    /// Stat a file by path.
    pub fn stat_path(&mut self, names: &[&str]) -> Result<Result<Stat, ErrorCode>, WireError> {
        let fid = match self.walk(names)? {
            Ok(fid) => fid,
            Err(code) => return Ok(Err(code)),
        };
        let stat = match self.call(ApRequest::Stat { fid })? {
            Ok(ApResponse::Stat { stat }) => Ok(stat),
            Ok(_) => {
                let _ = self.call(ApRequest::Clunk { fid });
                return Err(WireError::Io(io::Error::other(
                    "unexpected response to stat",
                )));
            }
            Err(code) => Err(code),
        };
        let _ = self.call(ApRequest::Clunk { fid })?;
        Ok(stat)
    }

    /// Open a control/plan file `ReadWrite`, write `payload`, read the response, and clunk.
    pub fn write_and_read(
        &mut self,
        names: &[&str],
        payload: &[u8],
    ) -> Result<Result<Vec<u8>, ErrorCode>, WireError> {
        let fid = match self.walk(names)? {
            Ok(fid) => fid,
            Err(code) => return Ok(Err(code)),
        };
        if let Err(code) = self.call(ApRequest::Open {
            fid,
            mode: OpenMode::ReadWrite,
        })? {
            let _ = self.call(ApRequest::Clunk { fid });
            return Ok(Err(code));
        }
        if let Err(code) = self.call(ApRequest::Write {
            fid,
            offset: 0,
            data: payload.to_vec(),
        })? {
            let _ = self.call(ApRequest::Clunk { fid });
            return Ok(Err(code));
        }
        let mut out = Vec::new();
        loop {
            match self.call(ApRequest::Read {
                fid,
                offset: out.len() as u64,
                count: 65536,
            })? {
                Ok(ApResponse::Read { data }) => {
                    if data.is_empty() {
                        break;
                    }
                    out.extend_from_slice(&data);
                }
                Ok(_) => {
                    let _ = self.call(ApRequest::Clunk { fid });
                    return Err(WireError::Io(io::Error::other(
                        "unexpected response to read",
                    )));
                }
                Err(code) => {
                    let _ = self.call(ApRequest::Clunk { fid });
                    return Ok(Err(code));
                }
            }
        }
        let _ = self.call(ApRequest::Clunk { fid })?;
        Ok(Ok(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_at_refuses_existing_regular_file_without_deleting_it() {
        let dir = Path::new("/tmp").join(format!("cadio-ap-regfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        let existing = dir.join("important.cadio");
        std::fs::write(&existing, b"keep me").expect("write");

        let err = ApServer::open_at(&existing)
            .err()
            .expect("must refuse regular file");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read(&existing).expect("file preserved"),
            b"keep me"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_at_refuses_existing_non_private_directory_without_changing_its_mode() {
        let dir = Path::new("/tmp").join(format!("cadio-ap-shared-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let sock = dir.join("cadio.ap.sock");

        let err = ApServer::open_at(&sock)
            .err()
            .expect("must refuse shared directory");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        let mode = std::fs::metadata(&dir).expect("meta").permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o755,
            "must not mutate existing directory permissions"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_at_rejects_overlong_unix_socket_path() {
        let overlong = PathBuf::from(format!("/tmp/{}/cadio.ap.sock", "a".repeat(120)));
        let err = ApServer::open_at(&overlong)
            .err()
            .expect("overlong sun_path must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}

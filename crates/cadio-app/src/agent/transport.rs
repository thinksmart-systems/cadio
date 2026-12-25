//! Pure-safe-Rust cross-platform local IPC transport for Cadio's agent channel and `aP` FileServer.
//!
//! - On Unix (`#[cfg(unix)]`), wraps `std::os::unix::net::{UnixListener, UnixStream}`, preserving
//!   `0700` private directory checks, `0600` socket/token permissions, effective-UID owner checks,
//!   and symlink rejection.
//! - On Windows (`#[cfg(windows)]`), binds strictly to `127.0.0.1:0` loopback TCP, persists the
//!   ephemeral `127.0.0.1:<port>` endpoint descriptor inside the user's private runtime directory
//!   (`%LOCALAPPDATA%\cadio\run` by default), refuses symlinks and NTFS reparse points, and rejects
//!   any non-loopback endpoint string before opening a network socket.
//!
//! Zero `unsafe` code is used anywhere in this module.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

#[cfg(windows)]
use std::net::{TcpListener, TcpStream};
#[cfg(windows)]
use std::os::windows::fs::{FileTypeExt as WinFileTypeExt, MetadataExt as WinMetadataExt};
#[cfg(windows)]
use std::time::Duration;

/// Maximum byte size accepted for a Windows loopback endpoint descriptor file (`127.0.0.1:65535\n`).
const MAX_ENDPOINT_DESCRIPTOR_BYTES: u64 = 64;

/// Windows `FILE_ATTRIBUTE_REPARSE_POINT` bit returned by `MetadataExt::file_attributes`.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Path identifying a local IPC endpoint (`agent.sock` or `cadio.ap.sock`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EndpointPath(PathBuf);

impl EndpointPath {
    /// Wrap a filesystem path representing a local IPC endpoint.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// Borrow the underlying path.
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// Consume the wrapper and return the owned `PathBuf`.
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

impl AsRef<Path> for EndpointPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<PathBuf> for EndpointPath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<&Path> for EndpointPath {
    fn from(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
}

impl fmt::Display for EndpointPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

/// How [`ensure_private_dir`] handles an already-existing parent directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirPolicy {
    /// Create missing directories and tighten permissions to `0700` on Unix (`Channel::open_in`).
    EnsurePrivate,
    /// Refuse an already-existing directory that is not `0700` on Unix without mutating its mode
    /// (`ApServer::open_at`).
    RequireExistingPrivate,
}

/// Returns `true` if `meta` refers to a symbolic link or Windows NTFS reparse point / junction.
fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        if meta.file_type().is_symlink_dir()
            || meta.file_type().is_symlink_file()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return true;
        }
    }
    false
}

/// Ensure `dir` exists as a private, non-symlink directory owned by the current user.
pub fn ensure_private_dir(dir: &Path, policy: DirPolicy) -> io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "IPC directory must not be a symbolic link or reparse point",
                ));
            }
            if !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "IPC directory path must be a directory",
                ));
            }
            #[cfg(unix)]
            if policy == DirPolicy::RequireExistingPrivate && meta.mode() & 0o077 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "existing IPC directory must have 0700 permissions",
                ));
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        Err(err) => return Err(err),
    }

    #[cfg(unix)]
    if policy == DirPolicy::EnsurePrivate {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }

    let dir_meta = std::fs::symlink_metadata(dir)?;
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC directory must be a private directory",
        ));
    }

    #[cfg(unix)]
    {
        if dir_meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC directory must not be accessible to group or others",
            ));
        }
        if policy == DirPolicy::RequireExistingPrivate {
            verify_dir_owner_unix(dir, dir_meta.uid())?;
        }
    }

    #[cfg(not(unix))]
    let _ = policy;

    Ok(())
}

#[cfg(unix)]
fn verify_dir_owner_unix(dir: &Path, dir_uid: u32) -> io::Result<()> {
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(".cadio-owner-probe.{}.{seq}", std::process::id()));
    let _ = std::fs::remove_file(&probe);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&probe)?;
    let owner_matches = file.metadata()?.uid() == dir_uid;
    drop(file);
    let _ = std::fs::remove_file(&probe);
    if !owner_matches {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC directory must be owned by the current user",
        ));
    }
    Ok(())
}

/// Atomically write a private file (`0600` on Unix) while refusing any symlink or reparse point at
/// the destination and checking directory ownership on Unix.
pub fn write_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "private IPC file path must have a parent directory",
        )
    })?;
    let dir_meta = std::fs::symlink_metadata(dir)?;
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC directory must be a private directory",
        ));
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if is_symlink_or_reparse(&meta) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC file path must not be a symbolic link or reparse point",
            ));
        }
        if meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPC file path must not be a directory",
            ));
        }
    }

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("ipc");
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!("{file_name}.{}.{seq}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp_path);

    let write_res = (|| -> io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut file = opts.open(&tmp_path)?;

        #[cfg(unix)]
        if file.metadata()?.uid() != dir_meta.uid() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC directory must be owned by the current user",
            ));
        }

        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Re-check destination immediately prior to atomic replacement so a symlink planted concurrently
    // is never followed.
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && is_symlink_or_reparse(&meta)
    {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC file path must not be a symbolic link or reparse point",
        ));
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Generate a fresh 256-bit cryptographically random session bearer token encoded as 64 lowercase
/// hex characters.
pub fn fresh_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    {
        std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    }
    #[cfg(windows)]
    {
        getrandom::fill(&mut bytes)
            .map_err(|err| io::Error::other(format!("OS CSPRNG failed: {err}")))?;
    }
    let mut out = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

/// Compare two bearer tokens in constant time without returning early on a byte mismatch.
pub fn same_token(given: &str, expected: &str) -> bool {
    let (given, expected) = (given.as_bytes(), expected.as_bytes());
    if given.len() != expected.len() {
        return false;
    }
    let mut difference = 0u8;
    for (one, two) in given.iter().zip(expected.iter()) {
        difference |= one ^ two;
    }
    difference == 0
}

/// Strictly parse a loopback TCP endpoint descriptor of the form `127.0.0.1:<port>`.
///
/// Any non-loopback host (`0.0.0.0`, LAN IP, hostname, `localhost`, IPv6, `127.0.0.2`), port `0`,
/// or malformed string is refused immediately before any network socket is created.
pub fn parse_loopback_endpoint(raw: &str) -> io::Result<SocketAddr> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b == b'\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid loopback IPC endpoint descriptor",
        ));
    }
    let Some((host, port_str)) = trimmed.rsplit_once(':') else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid loopback IPC endpoint `{trimmed}`: expected 127.0.0.1:<port>"),
        ));
    };
    if host != "127.0.0.1" {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing non-loopback IPC endpoint `{trimmed}`: only 127.0.0.1:<port> is permitted"
            ),
        ));
    }
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid port in loopback IPC endpoint `{trimmed}`"),
        ));
    }
    let port: u16 = port_str.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("port out of range in loopback IPC endpoint `{trimmed}`"),
        )
    })?;
    if port == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "loopback IPC endpoint port must be non-zero",
        ));
    }
    Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

/// Format a bound `127.0.0.1:<port>` address as a deterministic loopback endpoint descriptor.
pub fn format_loopback_endpoint(addr: SocketAddr) -> io::Result<String> {
    if addr.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) || addr.port() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing non-loopback listener address `{addr}`"),
        ));
    }
    Ok(format!("127.0.0.1:{}\n", addr.port()))
}

/// Read and strictly validate a loopback endpoint descriptor file without following symlinks or
/// reparse points.
pub fn read_loopback_endpoint(path: &Path) -> io::Result<SocketAddr> {
    let meta = std::fs::symlink_metadata(path)?;
    if is_symlink_or_reparse(&meta) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC endpoint path must not be a symbolic link or reparse point",
        ));
    }
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IPC endpoint path must be a regular descriptor file",
        ));
    }
    if meta.len() > MAX_ENDPOINT_DESCRIPTOR_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC endpoint descriptor exceeds maximum length",
        ));
    }
    let raw = std::fs::read_to_string(path)?;
    parse_loopback_endpoint(&raw)
}

/// Resolve the default private runtime directory for Cadio's local IPC endpoints.
///
/// `CADIO_AGENT_DIR` always overrides the location (used by multi-window sessions and tests).
/// Never falls back to a shared world-writable temporary directory.
pub fn default_run_dir() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CADIO_AGENT_DIR")
        && !dir.is_empty()
    {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            let path = PathBuf::from(local);
            if path.is_absolute() {
                return Ok(path.join("cadio").join("run"));
            }
        }
        if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
            && !dir.is_empty()
        {
            return Ok(PathBuf::from(dir).join("cadio"));
        }
        if let Some(dir) = std::env::var_os("XDG_CACHE_HOME")
            && !dir.is_empty()
        {
            return Ok(PathBuf::from(dir).join("cadio").join("run"));
        }
        Err(io::Error::other(
            "no LOCALAPPDATA directory: the agent channel has nowhere private to live and will \
             not use a world-writable directory",
        ))
    }
    #[cfg(unix)]
    {
        if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            return Ok(PathBuf::from(dir).join("cadio"));
        }
        if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
            return Ok(PathBuf::from(dir).join("cadio").join("run"));
        }
        #[cfg(target_os = "macos")]
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home).join("Library/Caches/Cadio/run"));
        }
        Err(io::Error::other(
            "no XDG_RUNTIME_DIR and no XDG_CACHE_HOME: the agent channel has nowhere to live and will \
             not use a world-writable directory",
        ))
    }
}

/// Platform-abstracted local IPC listener (Unix domain socket on Unix, `127.0.0.1` loopback TCP on
/// Windows).
pub struct LocalListener {
    endpoint: EndpointPath,
    #[cfg(unix)]
    inner: UnixListener,
    #[cfg(windows)]
    inner: TcpListener,
}

impl LocalListener {
    /// Bind a local IPC listener at `endpoint`, enforcing private directory rules and symlink /
    /// reparse-point refusal.
    ///
    /// When `preserve_non_endpoint_file` is `true` (used by `ApServer::open_at`), an existing
    /// regular file that is not a stale Cadio IPC endpoint is refused with `AlreadyExists` without
    /// deleting or overwriting it, and a live listener at `endpoint` is refused with `AddrInUse`.
    pub fn bind(
        endpoint: &Path,
        dir_policy: DirPolicy,
        preserve_non_endpoint_file: bool,
    ) -> io::Result<Self> {
        let dir = endpoint.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPC endpoint path must have a parent directory",
            )
        })?;
        ensure_private_dir(dir, dir_policy)?;

        #[cfg(unix)]
        {
            if let Ok(meta) = std::fs::symlink_metadata(endpoint) {
                if is_symlink_or_reparse(&meta) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "IPC socket path must not be a symbolic link",
                    ));
                }
                if preserve_non_endpoint_file {
                    if !meta.file_type().is_socket() {
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "IPC socket path already exists and is not a Unix domain socket",
                        ));
                    }
                    if UnixStream::connect(endpoint).is_ok() {
                        return Err(io::Error::new(
                            io::ErrorKind::AddrInUse,
                            "IPC socket path is already served by a live process",
                        ));
                    }
                    std::fs::remove_file(endpoint)?;
                } else {
                    let _ = std::fs::remove_file(endpoint);
                }
            }
            let inner = UnixListener::bind(endpoint)?;
            std::fs::set_permissions(endpoint, std::fs::Permissions::from_mode(0o600))?;
            Ok(Self {
                endpoint: EndpointPath::from(endpoint),
                inner,
            })
        }

        #[cfg(windows)]
        {
            if let Ok(meta) = std::fs::symlink_metadata(endpoint) {
                if is_symlink_or_reparse(&meta) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "IPC endpoint path must not be a symbolic link or reparse point",
                    ));
                }
                if !meta.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "IPC endpoint path already exists and is not a regular file",
                    ));
                }
                if preserve_non_endpoint_file {
                    let existing_addr = read_loopback_endpoint(endpoint).map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "IPC endpoint path already exists and is not a Cadio loopback endpoint",
                        )
                    })?;
                    if TcpStream::connect_timeout(&existing_addr, Duration::from_millis(200))
                        .is_ok()
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::AddrInUse,
                            "IPC endpoint path is already served by a live process",
                        ));
                    }
                }
            }
            let inner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            let descriptor = format_loopback_endpoint(inner.local_addr()?)?;
            write_private_file(endpoint, descriptor.as_bytes())?;
            Ok(Self {
                endpoint: EndpointPath::from(endpoint),
                inner,
            })
        }
    }

    /// Endpoint path on disk.
    pub fn endpoint(&self) -> &EndpointPath {
        &self.endpoint
    }

    /// Accept one local client connection.
    pub fn accept(&self) -> io::Result<LocalStream> {
        #[cfg(unix)]
        {
            let (inner, _) = self.inner.accept()?;
            Ok(LocalStream { inner })
        }
        #[cfg(windows)]
        {
            let (inner, peer) = self.inner.accept()?;
            if peer.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) {
                let _ = inner.shutdown(Shutdown::Both);
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("refusing non-loopback IPC peer `{peer}`"),
                ));
            }
            let _ = inner.set_nodelay(true);
            Ok(LocalStream { inner })
        }
    }

    /// Remove the on-disk socket or endpoint descriptor file.
    pub fn close(&self) {
        let _ = std::fs::remove_file(self.endpoint.as_path());
    }
}

/// Platform-abstracted local IPC stream.
pub struct LocalStream {
    #[cfg(unix)]
    inner: UnixStream,
    #[cfg(windows)]
    inner: TcpStream,
}

impl LocalStream {
    /// Connect to a local IPC listener identified by `endpoint`.
    pub fn connect(endpoint: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let inner = UnixStream::connect(endpoint)?;
            Ok(Self { inner })
        }
        #[cfg(windows)]
        {
            let addr = read_loopback_endpoint(endpoint)?;
            let inner = TcpStream::connect(addr)?;
            let _ = inner.set_nodelay(true);
            Ok(Self { inner })
        }
    }

    /// Returns `true` if a local listener currently answers at `endpoint`.
    pub fn is_listening(endpoint: &Path) -> bool {
        Self::connect(endpoint).is_ok()
    }

    /// Clone the underlying stream handle for paired read/write or shutdown signaling.
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            inner: self.inner.try_clone()?,
        })
    }

    /// Shut down the read, write, or both halves of the connection.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.inner.shutdown(how)
    }
}

impl Read for LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Read for &LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&self.inner).read(buf)
    }
}

impl Write for LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl Write for &LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&self.inner).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&self.inner).flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    #[test]
    fn parse_loopback_endpoint_accepts_strict_ipv4_loopback_and_rejects_non_loopback() {
        assert_eq!(
            parse_loopback_endpoint("127.0.0.1:43210\n").expect("valid loopback"),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 43210))
        );
        assert_eq!(
            parse_loopback_endpoint("  127.0.0.1:1  ").expect("port 1"),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 1))
        );
        assert_eq!(
            parse_loopback_endpoint("127.0.0.1:65535").expect("port 65535"),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 65535))
        );

        // Non-loopback host strings must fail immediately with PermissionDenied.
        for non_loopback in [
            "0.0.0.0:12345",
            "192.168.1.5:12345",
            "10.0.0.1:8080",
            "127.0.0.2:12345",
            "[::1]:12345",
            "[::]:12345",
            "localhost:12345",
            "example.com:443",
        ] {
            let err = parse_loopback_endpoint(non_loopback)
                .expect_err("non-loopback endpoint must be refused");
            assert_eq!(
                err.kind(),
                io::ErrorKind::PermissionDenied,
                "expected PermissionDenied for `{non_loopback}`, got {err:?}"
            );
        }

        // Malformed endpoints and port 0 must fail with InvalidData.
        for malformed in [
            "",
            "   ",
            "keep me",
            "127.0.0.1",
            "127.0.0.1:0",
            "127.0.0.1:65536",
            "127.0.0.1:+1234",
            "127.0.0.1:1234 extra",
            "127.0.0.1:1234\0",
        ] {
            let err = parse_loopback_endpoint(malformed).expect_err("malformed endpoint must fail");
            assert_eq!(
                err.kind(),
                io::ErrorKind::InvalidData,
                "expected InvalidData for `{malformed}`, got {err:?}"
            );
        }
    }

    #[test]
    fn read_loopback_endpoint_refuses_non_loopback_and_oversized_files() {
        let dir = std::env::temp_dir().join(format!("cadio-transport-ep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let valid = dir.join("valid.sock");
        std::fs::write(&valid, "127.0.0.1:51234\n").expect("write valid");
        assert_eq!(
            read_loopback_endpoint(&valid).expect("read valid"),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 51234))
        );

        for (name, content, expected_kind) in [
            (
                "any_addr.sock",
                "0.0.0.0:12345\n",
                io::ErrorKind::PermissionDenied,
            ),
            (
                "lan_addr.sock",
                "192.168.1.5:12345\n",
                io::ErrorKind::PermissionDenied,
            ),
            (
                "hostname.sock",
                "localhost:12345\n",
                io::ErrorKind::PermissionDenied,
            ),
            (
                "oversized.sock",
                &"1".repeat(256),
                io::ErrorKind::InvalidData,
            ),
        ] {
            let p = dir.join(name);
            std::fs::write(&p, content).expect("write test case");
            let err = read_loopback_endpoint(&p).expect_err("must reject invalid descriptor");
            assert_eq!(err.kind(), expected_kind, "case {name}: {err:?}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_token_and_constant_time_same_token_contract() {
        let t1 = fresh_token().expect("token 1");
        let t2 = fresh_token().expect("token 2");
        assert_eq!(t1.len(), 64);
        assert_eq!(t2.len(), 64);
        assert!(
            t1.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert_ne!(t1, t2);

        assert!(same_token(&t1, &t1));
        assert!(!same_token(&t1, &t2));
        assert!(!same_token("", &t1));
        assert!(!same_token(&t1[..63], &t1));
        let mut flipped = t1.clone().into_bytes();
        flipped[63] = if flipped[63] == b'0' { b'1' } else { b'0' };
        let flipped = String::from_utf8(flipped).expect("utf8");
        assert!(!same_token(&flipped, &t1));
    }

    #[test]
    fn local_listener_roundtrip_and_non_endpoint_file_preservation() {
        let dir = std::env::temp_dir().join(format!("cadio-transport-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let endpoint = dir.join("test.sock");
        let listener =
            LocalListener::bind(&endpoint, DirPolicy::EnsurePrivate, false).expect("bind");
        assert_eq!(listener.endpoint().as_path(), endpoint.as_path());

        let server_ep = endpoint.clone();
        let handle = std::thread::spawn(move || {
            // Drain the readiness probe connection from `is_listening` before serving the client.
            let _probe = listener.accept().expect("accept probe");
            let mut peer = listener.accept().expect("accept client");
            let mut reader = BufReader::new(peer.try_clone().expect("clone"));
            let mut line = String::new();
            reader.read_line(&mut line).expect("read");
            peer.write_all(format!("echo:{line}").as_bytes())
                .expect("write");
            peer.flush().expect("flush");
            listener.close();
        });

        assert!(LocalStream::is_listening(&server_ep));
        let mut client = LocalStream::connect(&server_ep).expect("connect");
        client.write_all(b"ping\n").expect("send");
        client.flush().expect("flush");
        let mut reply = String::new();
        BufReader::new(client).read_line(&mut reply).expect("reply");
        assert_eq!(reply, "echo:ping\n");
        handle.join().expect("server thread");

        // Binding with preserve_non_endpoint_file over an ordinary file must refuse without deleting it.
        let keep = dir.join("important.cadio");
        std::fs::write(&keep, b"do not delete").expect("write");
        let err = LocalListener::bind(&keep, DirPolicy::EnsurePrivate, true)
            .err()
            .expect("must refuse ordinary regular file");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&keep).expect("preserved"), b"do not delete");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

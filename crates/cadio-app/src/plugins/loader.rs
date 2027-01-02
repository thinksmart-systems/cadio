//! Host-boundary SHA-256-pinned external `.rs` Custom Feature Package loader (`cadio-app` only).
//!
//! Supports deterministic, digest-verified loading from:
//! - Local `.rs` files or package directories (with symlink-escape & path-traversal refusals)
//! - Git repositories (`https://` or `git://`, plus opt-in `file://`/local bare repos for offline
//!   testing) pinned to an explicit commit SHA or tag, extracted via `git show FETCH_HEAD:<path>`
//!   with zero working-tree checkout and `protocol.ext.allow=never`
//! - HTTPS URLs (`https://`, plus opt-in loopback `http://127.0.0.1` / `http://[::1]` for offline
//!   deterministic tests) with strict size caps, timeouts, and mandatory SHA-256 verification.
//!
//! Core modeling crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`,
//! `cadio-design`) remain 100% free of filesystem, Git, and network dependencies.

#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::abi::{MAX_DSL_SOURCE_BYTES, PluginError};
use super::dsl_package::{normalize_sha256_pin, verify_sha256};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// Default network / git fetch timeout (15 seconds).
pub const DEFAULT_FETCH_TIMEOUT_MS: u64 = 15_000;

/// Security and offline-testing policy controlling external `.rs` package fetching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLoadPolicy {
    /// Permit `file://` or local filesystem Git repositories (disabled by default in production;
    /// enabled explicitly in offline bare-git-repo integration tests).
    pub allow_local_git: bool,
    /// Permit plaintext HTTP exclusively to loopback (`127.0.0.1` / `[::1]`) addresses (disabled
    /// by default in production; enabled explicitly in offline loopback HTTP integration tests).
    pub allow_loopback_http: bool,
    /// Maximum read/connect timeout in milliseconds for remote fetches.
    pub timeout_ms: u64,
    /// Hard upper bound on downloaded `.rs` package byte size.
    pub max_bytes: usize,
}

impl Default for PackageLoadPolicy {
    fn default() -> Self {
        Self {
            allow_local_git: false,
            allow_loopback_http: false,
            timeout_ms: DEFAULT_FETCH_TIMEOUT_MS,
            max_bytes: MAX_DSL_SOURCE_BYTES,
        }
    }
}

/// External SHA-256-pinned `.rs` custom feature package locator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageSource {
    /// Single local `.rs` file pinned to an exact 64-hex SHA-256 digest.
    LocalFile { path: PathBuf, sha256: String },
    /// Local package directory containing either a single `.rs` file or an explicit relative
    /// `entry` `.rs` path, pinned to an exact 64-hex SHA-256 digest.
    LocalDirectory {
        dir: PathBuf,
        entry: Option<String>,
        sha256: String,
    },
    /// Git repository (`https://` or `git://`) pinned to an explicit commit SHA/tag and relative
    /// `.rs` file path, verified against an exact 64-hex SHA-256 digest.
    Git {
        repo_url: String,
        git_ref: String,
        file_path: String,
        sha256: String,
    },
    /// Remote HTTPS URL to a `.rs` file pinned to an exact 64-hex SHA-256 digest.
    HttpsUrl { url: String, sha256: String },
}

/// Verified UTF-8 `.rs` source text loaded from an external [`PackageSource`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedPackageSource {
    pub origin: String,
    pub source: String,
    pub sha256: String,
}

/// Fetch bytes from `source`, enforce size limits and mandatory SHA-256 digest verification, and
/// decode UTF-8 `.rs` package source text.
pub fn fetch_pinned_dsl_source(
    source: &PackageSource,
    policy: &PackageLoadPolicy,
) -> Result<LoadedPackageSource, PluginError> {
    let max_bytes = policy.max_bytes.min(MAX_DSL_SOURCE_BYTES);
    let (origin, expected_sha, raw_bytes) = match source {
        PackageSource::LocalFile { path, sha256 } => {
            let expected = normalize_sha256_pin(sha256)?;
            let bytes = read_local_rs_file(path, max_bytes)?;
            (path.display().to_string(), expected, bytes)
        }
        PackageSource::LocalDirectory { dir, entry, sha256 } => {
            let expected = normalize_sha256_pin(sha256)?;
            let (resolved, bytes) = read_local_rs_from_dir(dir, entry.as_deref(), max_bytes)?;
            (resolved.display().to_string(), expected, bytes)
        }
        PackageSource::Git {
            repo_url,
            git_ref,
            file_path,
            sha256,
        } => {
            let expected = normalize_sha256_pin(sha256)?;
            let bytes = fetch_git_rs_bytes(repo_url, git_ref, file_path, policy, max_bytes)?;
            (format!("{repo_url}@{git_ref}:{file_path}"), expected, bytes)
        }
        PackageSource::HttpsUrl { url, sha256 } => {
            let expected = normalize_sha256_pin(sha256)?;
            let bytes = fetch_url_rs_bytes(url, policy, max_bytes)?;
            (url.clone(), expected, bytes)
        }
    };

    let verified_sha = verify_sha256(&raw_bytes, &expected_sha)?;
    let text = String::from_utf8(raw_bytes).map_err(|_| {
        PluginError::InvalidDslPackage(format!("`{origin}` is not valid UTF-8 `.rs` source"))
    })?;
    Ok(LoadedPackageSource {
        origin,
        source: text,
        sha256: verified_sha,
    })
}

/// Resolve a `.rs` file inside `dir` (optional relative `entry`, or single `.rs` file in `dir`),
/// refusing path traversal (`..`) and symlinks escaping `dir`.
pub fn resolve_directory_rs_entry(dir: &Path, entry: Option<&str>) -> Result<PathBuf, PluginError> {
    let canonical_dir = fs::canonicalize(dir).map_err(|err| PluginError::PackageFetchFailed {
        source: dir.display().to_string(),
        reason: format!("cannot open package directory: {err}"),
    })?;
    if !canonical_dir.is_dir() {
        return Err(PluginError::PackageFetchFailed {
            source: dir.display().to_string(),
            reason: "path is not a directory".to_owned(),
        });
    }

    let candidate = if let Some(rel) = entry {
        let clean = validate_relative_rs_path(rel)?;
        canonical_dir.join(clean)
    } else {
        let mut rs_files = Vec::new();
        let read_dir =
            fs::read_dir(&canonical_dir).map_err(|err| PluginError::PackageFetchFailed {
                source: dir.display().to_string(),
                reason: format!("cannot read package directory: {err}"),
            })?;
        for item in read_dir {
            let entry = item.map_err(|err| PluginError::PackageFetchFailed {
                source: dir.display().to_string(),
                reason: format!("failed listing directory: {err}"),
            })?;
            let path = entry.path();
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("rs"))
            {
                rs_files.push(path);
            }
        }
        rs_files.sort();
        match rs_files.as_slice() {
            [] => {
                return Err(PluginError::PackageFetchFailed {
                    source: dir.display().to_string(),
                    reason: "directory contains no `.rs` custom feature package files".to_owned(),
                });
            }
            [only] => only.clone(),
            many => {
                let names: Vec<String> = many
                    .iter()
                    .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned))
                    .collect();
                return Err(PluginError::PackageFetchFailed {
                    source: dir.display().to_string(),
                    reason: format!(
                        "directory contains multiple `.rs` files ({}); specify `entry` explicitly",
                        names.join(", ")
                    ),
                });
            }
        }
    };

    let canonical_file =
        fs::canonicalize(&candidate).map_err(|err| PluginError::PackageFetchFailed {
            source: candidate.display().to_string(),
            reason: format!("cannot resolve `.rs` package file: {err}"),
        })?;
    if !canonical_file.starts_with(&canonical_dir) {
        return Err(PluginError::InsecureSource(format!(
            "package entry `{}` escapes directory `{}` via symlink or traversal",
            candidate.display(),
            dir.display()
        )));
    }
    if !canonical_file.is_file() {
        return Err(PluginError::PackageFetchFailed {
            source: canonical_file.display().to_string(),
            reason: "resolved package entry is not a regular file".to_owned(),
        });
    }
    Ok(canonical_file)
}

fn read_local_rs_from_dir(
    dir: &Path,
    entry: Option<&str>,
    max_bytes: usize,
) -> Result<(PathBuf, Vec<u8>), PluginError> {
    let resolved = resolve_directory_rs_entry(dir, entry)?;
    let bytes = read_local_rs_file(&resolved, max_bytes)?;
    Ok((resolved, bytes))
}

fn read_local_rs_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>, PluginError> {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("rs"))
    {
        return Err(PluginError::InvalidDslPackage(format!(
            "expected a `.rs` package file, got `{}`",
            path.display()
        )));
    }
    let file = fs::File::open(path).map_err(|err| PluginError::PackageFetchFailed {
        source: path.display().to_string(),
        reason: err.to_string(),
    })?;
    read_bounded(file, max_bytes, &path.display().to_string())
}

fn read_bounded<R: Read>(
    reader: R,
    max_bytes: usize,
    origin: &str,
) -> Result<Vec<u8>, PluginError> {
    let mut buf = Vec::new();
    reader
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|err| PluginError::PackageFetchFailed {
            source: origin.to_owned(),
            reason: err.to_string(),
        })?;
    if buf.len() > max_bytes {
        return Err(PluginError::InvalidDslPackage(format!(
            "DSL package source from `{origin}` exceeds limit {max_bytes} bytes"
        )));
    }
    Ok(buf)
}

fn validate_relative_rs_path(raw: &str) -> Result<PathBuf, PluginError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains('\0')
        || trimmed.contains('\\')
    {
        return Err(PluginError::InsecureSource(format!(
            "invalid relative `.rs` package path `{raw}`"
        )));
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err(PluginError::InsecureSource(format!(
            "package entry `{raw}` must be a relative path"
        )));
    }
    for comp in path.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(PluginError::InsecureSource(format!(
                    "package entry `{raw}` contains forbidden path traversal segment"
                )));
            }
        }
    }
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("rs"))
    {
        return Err(PluginError::InvalidDslPackage(format!(
            "package entry `{raw}` must end with `.rs`"
        )));
    }
    Ok(path.to_path_buf())
}

fn validate_git_repo_url(
    repo_url: &str,
    policy: &PackageLoadPolicy,
) -> Result<String, PluginError> {
    let trimmed = repo_url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.bytes().any(|b| b.is_ascii_control() || b == b' ')
    {
        return Err(PluginError::InsecureSource(format!(
            "invalid Git repository URL `{repo_url}`"
        )));
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("git://") {
        return Ok(trimmed.to_owned());
    }
    if trimmed.starts_with("file://") {
        if policy.allow_local_git {
            return Ok(trimmed.to_owned());
        }
        return Err(PluginError::InsecureSource(
            "`file://` Git repositories are refused by default; use `https://` or `git://`"
                .to_owned(),
        ));
    }
    Err(PluginError::InsecureSource(format!(
        "unsupported Git URL scheme in `{repo_url}` (expected `https://` or `git://`)"
    )))
}

fn validate_git_ref(git_ref: &str) -> Result<String, PluginError> {
    let trimmed = git_ref.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
    {
        return Err(PluginError::InsecureSource(format!(
            "invalid pinned Git ref/commit `{git_ref}`"
        )));
    }
    Ok(trimmed.to_owned())
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, PluginError> {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|err| PluginError::PackageFetchFailed {
            source: prefix.to_owned(),
            reason: format!("cannot create staging directory: {err}"),
        })?;
        Ok(Self(dir))
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn configure_isolated_git(cmd: &mut Command, timeout_ms: u64) {
    let low_speed_secs = timeout_ms.div_ceil(1000).max(1).to_string();
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_HTTP_LOW_SPEED_LIMIT", "1")
        .env("GIT_HTTP_LOW_SPEED_TIME", low_speed_secs)
        .arg("-c")
        .arg("protocol.ext.allow=never")
        .arg("-c")
        .arg("core.hooksPath=/dev/null");
}

fn run_git_with_deadline(
    mut cmd: Command,
    deadline: Instant,
    timeout_ms: u64,
    source: &str,
    capture_stdout_max: Option<usize>,
) -> Result<(std::process::ExitStatus, Vec<u8>, String), PluginError> {
    cmd.stdin(Stdio::null())
        .stdout(if capture_stdout_max.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| PluginError::PackageFetchFailed {
        source: source.to_owned(),
        reason: format!("failed to invoke `git`: {err}"),
    })?;

    let stdout_handle = if let Some(max_bytes) = capture_stdout_max {
        let stdout = child.stdout.take().ok_or_else(|| {
            let _ = child.kill();
            let _ = child.wait();
            PluginError::PackageFetchFailed {
                source: source.to_owned(),
                reason: "missing git stdout pipe".to_owned(),
            }
        })?;
        let src = source.to_owned();
        Some(std::thread::spawn(move || {
            read_bounded(stdout, max_bytes, &src)
        }))
    } else {
        None
    };

    let stderr_handle = child.stderr.take().map(|stderr| {
        let src = source.to_owned();
        std::thread::spawn(move || {
            let bytes = read_bounded(stderr, 64 * 1024, &src).unwrap_or_default();
            String::from_utf8_lossy(&bytes).trim().to_owned()
        })
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(PluginError::PackageFetchFailed {
                        source: source.to_owned(),
                        reason: format!("git fetch timed out after {timeout_ms} ms"),
                    });
                }
                let remaining = deadline.saturating_duration_since(now);
                std::thread::sleep(remaining.min(Duration::from_millis(15)));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(PluginError::PackageFetchFailed {
                    source: source.to_owned(),
                    reason: format!("failed waiting on git subprocess: {err}"),
                });
            }
        }
    };

    let stdout_bytes = match stdout_handle {
        Some(handle) => handle
            .join()
            .map_err(|_| PluginError::PackageFetchFailed {
                source: source.to_owned(),
                reason: "git stdout reader thread panicked".to_owned(),
            })??,
        None => Vec::new(),
    };
    let stderr_text = match stderr_handle {
        Some(handle) => handle.join().unwrap_or_default(),
        None => String::new(),
    };
    Ok((status, stdout_bytes, stderr_text))
}

fn fetch_git_rs_bytes(
    repo_url: &str,
    git_ref: &str,
    file_path: &str,
    policy: &PackageLoadPolicy,
    max_bytes: usize,
) -> Result<Vec<u8>, PluginError> {
    let clean_url = validate_git_repo_url(repo_url, policy)?;
    let clean_ref = validate_git_ref(git_ref)?;
    let rel_path = validate_relative_rs_path(file_path)?;
    let git_spec_path = rel_path.to_string_lossy().replace('\\', "/");
    let timeout_ms = policy.timeout_ms.max(1);
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);

    let staging = TempDirGuard::new("cadio-git-pkg")?;
    let mut init_cmd = Command::new("git");
    configure_isolated_git(&mut init_cmd, timeout_ms);
    init_cmd.args(["init", "--quiet", "--bare"]).arg(&staging.0);
    let (init_status, _, init_stderr) =
        run_git_with_deadline(init_cmd, deadline, timeout_ms, &clean_url, None)?;
    if !init_status.success() {
        return Err(PluginError::PackageFetchFailed {
            source: clean_url,
            reason: format!("git init failed: {init_stderr}"),
        });
    }

    let fetch_label = format!("{clean_url}@{clean_ref}");
    let mut fetch_cmd = Command::new("git");
    configure_isolated_git(&mut fetch_cmd, timeout_ms);
    fetch_cmd
        .arg("--git-dir")
        .arg(&staging.0)
        .args(["fetch", "--quiet", "--depth", "1", "--no-tags", "--"])
        .arg(&clean_url)
        .arg(&clean_ref);
    let (fetch_status, _, fetch_stderr) =
        run_git_with_deadline(fetch_cmd, deadline, timeout_ms, &fetch_label, None)?;
    if !fetch_status.success() {
        return Err(PluginError::PackageFetchFailed {
            source: fetch_label,
            reason: format!("git fetch failed: {fetch_stderr}"),
        });
    }

    let object_spec = format!("FETCH_HEAD:{git_spec_path}");
    let show_label = format!("{clean_url}@{clean_ref}:{git_spec_path}");
    let mut show_cmd = Command::new("git");
    configure_isolated_git(&mut show_cmd, timeout_ms);
    show_cmd
        .arg("--git-dir")
        .arg(&staging.0)
        .args(["show", &object_spec]);
    let (show_status, bytes, show_stderr) =
        run_git_with_deadline(show_cmd, deadline, timeout_ms, &show_label, Some(max_bytes))?;
    if !show_status.success() {
        return Err(PluginError::PackageFetchFailed {
            source: show_label,
            reason: format!("git show failed: {show_stderr}"),
        });
    }
    Ok(bytes)
}

fn fetch_url_rs_bytes(
    url: &str,
    policy: &PackageLoadPolicy,
    max_bytes: usize,
) -> Result<Vec<u8>, PluginError> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.bytes().any(|b| b.is_ascii_control() || b == b' ')
    {
        return Err(PluginError::InsecureSource(format!(
            "invalid package URL `{url}`"
        )));
    }

    if let Some(rest) = trimmed.strip_prefix("http://") {
        if !policy.allow_loopback_http {
            return Err(PluginError::InsecureSource(format!(
                "plaintext HTTP URL `{trimmed}` is refused; use `https://`"
            )));
        }
        return fetch_loopback_http(trimmed, rest, policy.timeout_ms, max_bytes);
    }

    if !trimmed.starts_with("https://") {
        return Err(PluginError::InsecureSource(format!(
            "unsupported URL scheme in `{trimmed}` (expected `https://`)"
        )));
    }

    let timeout_secs = policy.timeout_ms.div_ceil(1000).clamp(1, 60).to_string();
    let max_size_str = max_bytes.to_string();
    let mut child = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-redirs",
            "5",
            "--max-time",
            &timeout_secs,
            "--max-filesize",
            &max_size_str,
            "--",
            trimmed,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| PluginError::PackageFetchFailed {
            source: trimmed.to_owned(),
            reason: format!("failed to invoke `curl` for HTTPS fetch: {err}"),
        })?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PluginError::PackageFetchFailed {
            source: trimmed.to_owned(),
            reason: "missing curl stdout pipe".to_owned(),
        })?;
    let bytes_result = read_bounded(stdout, max_bytes, trimmed);
    let mut stderr_text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut stderr_text);
    }
    let status = child
        .wait()
        .map_err(|err| PluginError::PackageFetchFailed {
            source: trimmed.to_owned(),
            reason: format!("curl wait failed: {err}"),
        })?;

    let bytes = bytes_result?;
    if !status.success() {
        return Err(PluginError::PackageFetchFailed {
            source: trimmed.to_owned(),
            reason: format!("HTTPS request failed: {}", stderr_text.trim()),
        });
    }
    Ok(bytes)
}

/// Pure-Rust bounded HTTP/1.1 client restricted exclusively to loopback (`127.0.0.1` / `[::1]`)
/// for deterministic offline integration testing without external network access.
fn fetch_loopback_http(
    full_url: &str,
    without_scheme: &str,
    timeout_ms: u64,
    max_bytes: usize,
) -> Result<Vec<u8>, PluginError> {
    let (authority, path_and_query) = match without_scheme.find('/') {
        Some(idx) => (&without_scheme[..idx], &without_scheme[idx..]),
        None => (without_scheme, "/"),
    };
    let addr: SocketAddr = authority.parse().map_err(|_| {
        PluginError::InsecureSource(format!(
            "loopback HTTP only accepts numeric `127.0.0.1:<port>` or `[::1]:<port>`, got `{authority}`"
        ))
    })?;
    if !addr.ip().is_loopback() {
        return Err(PluginError::InsecureSource(format!(
            "plaintext HTTP refused for non-loopback host `{authority}`; use `https://`"
        )));
    }

    let timeout = Duration::from_millis(timeout_ms.clamp(100, 60_000));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|err| {
        PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: format!("HTTP connect failed: {err}"),
        }
    })?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let req = format!(
        "GET {path_and_query} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nUser-Agent: cadio-package-loader\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|err| PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: format!("HTTP write failed: {err}"),
        })?;

    // Cap raw HTTP response (headers + body) to prevent unbounded memory allocation.
    let raw_limit = max_bytes.saturating_add(16 * 1024);
    let mut raw = Vec::new();
    stream
        .take((raw_limit as u64).saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|err| PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: format!("HTTP read failed: {err}"),
        })?;
    if raw.len() > raw_limit {
        return Err(PluginError::InvalidDslPackage(format!(
            "HTTP response from `{full_url}` exceeds limit {max_bytes} bytes"
        )));
    }

    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: "malformed HTTP response (missing header terminator)".to_owned(),
        })?;
    let header_text =
        std::str::from_utf8(&raw[..header_end]).map_err(|_| PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: "HTTP response headers are not valid UTF-8".to_owned(),
        })?;
    let status_line =
        header_text
            .lines()
            .next()
            .ok_or_else(|| PluginError::PackageFetchFailed {
                source: full_url.to_owned(),
                reason: "empty HTTP status line".to_owned(),
            })?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: format!("malformed HTTP status line `{status_line}`"),
        })?;
    if status_code != 200 {
        return Err(PluginError::PackageFetchFailed {
            source: full_url.to_owned(),
            reason: format!("HTTP status {status_code}"),
        });
    }

    let body = &raw[header_end + 4..];
    if body.len() > max_bytes {
        return Err(PluginError::InvalidDslPackage(format!(
            "DSL package source from `{full_url}` exceeds limit {max_bytes} bytes"
        )));
    }
    Ok(body.to_vec())
}

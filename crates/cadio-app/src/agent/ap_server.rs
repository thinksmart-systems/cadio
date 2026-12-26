//! Cross-platform local IPC transport for Cadio's `aP` FileServer (`cadio.ap.sock`).
//!
//! Speaks raw framed `aP` v1 (`WireRequestFrame` / `WireResponseFrame` newline-delimited
//! JSON, matching `alan_ap::export_file_server`) over a same-user `0600` Unix socket inside a
//! `0700` private directory on Unix, or a `127.0.0.1` loopback TCP descriptor on Windows, with
//! zero `unsafe` code.

use std::io::BufReader;
use std::path::{Path, PathBuf};

use super::ap_fs::CadioApFs;
use super::ap_wire::{
    ApRequest, ApResponse, ErrorCode, Fid, OpenMode, Stat, WireError, WireRequestFrame,
    WireResponseFrame, read_request_frame, read_response_frame, write_request_frame,
    write_response_frame,
};
use super::channel;
use super::transport::{DirPolicy, LocalListener, LocalStream};

/// Default filename for Cadio's `aP` FileServer endpoint inside `channel::run_dir()`.
pub const AP_SOCKET_NAME: &str = "cadio.ap.sock";

/// Local IPC listener serving a `CadioApFs` over framed `aP` v1.
pub struct ApServer {
    socket: PathBuf,
    listener: LocalListener,
}

impl ApServer {
    /// Open `cadio.ap.sock` in Cadio's default private runtime directory.
    pub fn open() -> std::io::Result<Self> {
        Self::open_in(&channel::run_dir()?)
    }

    /// Open `cadio.ap.sock` inside a specified private directory.
    pub fn open_in(dir: &Path) -> std::io::Result<Self> {
        Self::open_at(&dir.join(AP_SOCKET_NAME))
    }

    /// Open an `aP` local IPC endpoint at an explicit path, enforcing private directory checks and
    /// refusing symlinks/reparse points or unrelated regular files.
    pub fn open_at(socket: &Path) -> std::io::Result<Self> {
        let listener = LocalListener::bind(socket, DirPolicy::RequireExistingPrivate, true)?;
        Ok(Self {
            socket: socket.to_path_buf(),
            listener,
        })
    }

    /// Path of the bound local endpoint.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Accept one raw local stream connection on this `aP` listener.
    pub fn accept(&self) -> std::io::Result<LocalStream> {
        self.listener.accept()
    }

    /// Accept and serve a single client connection until EOF or transport error.
    pub fn serve_one(&self, fs: &mut CadioApFs) -> Result<(), WireError> {
        let stream = self.listener.accept()?;
        let result = serve_stream(stream, fs);
        fs.reset_fids();
        result
    }

    /// Accept and serve client connections sequentially until the listener fails.
    pub fn serve(self, mut fs: CadioApFs) -> std::io::Result<()> {
        loop {
            let stream = self.listener.accept()?;
            let _ = serve_stream(stream, &mut fs);
            fs.reset_fids();
        }
    }

    /// Remove the endpoint file on shutdown.
    pub fn close(&self) {
        self.listener.close();
    }
}

impl Drop for ApServer {
    fn drop(&mut self) {
        self.close();
    }
}

fn serve_stream(mut stream: LocalStream, fs: &mut CadioApFs) -> Result<(), WireError> {
    let mut reader = BufReader::new(stream.try_clone()?);
    while let Some(frame) = read_request_frame(&mut reader)? {
        let result = fs.handle(frame.request);
        let response = WireResponseFrame::from_result(frame.tag, result);
        write_response_frame(&mut stream, &response)?;
    }
    Ok(())
}

/// Synchronous `aP` v1 client over a local IPC stream (used by integration tests and probes).
pub struct ApClient {
    stream: LocalStream,
    reader: BufReader<LocalStream>,
    next_tag: u64,
    next_fid: u64,
}

impl ApClient {
    /// Connect to an exported `aP` local IPC endpoint.
    pub fn connect(socket: &Path) -> std::io::Result<Self> {
        let stream = LocalStream::connect(socket)?;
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
            return Err(WireError::Io(std::io::Error::other(format!(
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
            Ok(_) => Err(WireError::Io(std::io::Error::other(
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
                    return Err(WireError::Io(std::io::Error::other(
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
                return Err(WireError::Io(std::io::Error::other(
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
                    return Err(WireError::Io(std::io::Error::other(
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
        let dir = std::env::temp_dir().join(format!("cadio-ap-regfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        }
        let existing = dir.join("important.cadio");
        std::fs::write(&existing, b"keep me").expect("write");

        let err = ApServer::open_at(&existing)
            .err()
            .expect("must refuse regular file");
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read(&existing).expect("file preserved"),
            b"keep me"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn open_at_refuses_existing_non_private_directory_without_changing_its_mode() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("cadio-ap-shared-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let sock = dir.join("cadio.ap.sock");

        let err = ApServer::open_at(&sock)
            .err()
            .expect("must refuse shared directory");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        let mode = std::fs::metadata(&dir).expect("meta").permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o755,
            "must not mutate existing directory permissions"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! `aP` v1 wire protocol types and newline-delimited JSON framing.
//!
//! Matches `alan-ap`'s wire contract (`WireRequestFrame` / `WireResponseFrame`,
//! 1 MiB max frame) in pure safe Rust with zero additional crate dependencies so
//! Cadio can export `/mnt/cadio` over `cadio.ap.sock` while staying offline and
//! decoupled from Alan's runtime crates.

use std::io::{BufRead, Write};

use serde::{Deserialize, Serialize};

/// Maximum newline-delimited `aP` wire frame accepted by the v1 byte transport.
pub const MAX_WIRE_FRAME_BYTES: usize = 1 << 20; // 1 MiB

/// Connection-local request tag pairing responses with requests.
pub type WireTag = u64;

/// A byte offset into a file or stream.
pub type Offset = u64;

/// A connection-scoped file handle. `Fid::ROOT` (`0`) is pre-bound to `/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Fid(pub u64);

impl Fid {
    /// Pre-bound root fid; never allocated by `walk`/`create` nor released by `clunk`.
    pub const ROOT: Fid = Fid(0);
}

/// Kind of file named by a `Qid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Dir,
    File,
    Stream,
    Clone,
}

/// Server-unique identity and version of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Qid {
    pub kind: FileKind,
    pub version: u32,
    pub path: u64,
}

/// Access intent requested when opening a fid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenMode {
    Read,
    Write,
    #[serde(rename = "write_exclusive")]
    WriteExclusive,
    ReadWrite,
}

/// Metadata returned by `stat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stat {
    pub name: String,
    pub qid: Qid,
    pub length: u64,
    #[serde(default)]
    pub executable: bool,
    pub writable: bool,
}

/// Wire-shaped `aP` error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotFound,
    NoAccess,
    RateLimited,
    BadRequest,
    NotDirectory,
    IsDirectory,
    Unsupported,
    Io,
}

/// One `aP` operation request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum ApRequest {
    Walk {
        fid: Fid,
        newfid: Fid,
        names: Vec<String>,
    },
    Open {
        fid: Fid,
        mode: OpenMode,
    },
    Read {
        fid: Fid,
        offset: Offset,
        count: u32,
    },
    Write {
        fid: Fid,
        offset: Offset,
        data: Vec<u8>,
    },
    Stat {
        fid: Fid,
    },
    Create {
        fid: Fid,
        newfid: Fid,
        name: String,
        kind: FileKind,
    },
    Remove {
        fid: Fid,
    },
    Clunk {
        fid: Fid,
    },
}

/// One `aP` operation response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum ApResponse {
    Walk { qid: Qid },
    Open { qid: Qid },
    Read { data: Vec<u8> },
    Write { count: u32 },
    Stat { stat: Stat },
    Create { qid: Qid },
    Remove,
    Clunk,
}

/// Newline-delimited request envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRequestFrame {
    pub tag: WireTag,
    pub request: ApRequest,
}

/// Newline-delimited response envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum WireResponseFrame {
    Ok { tag: WireTag, response: ApResponse },
    Error { tag: WireTag, code: ErrorCode },
}

impl WireResponseFrame {
    pub fn from_result(tag: WireTag, result: Result<ApResponse, ErrorCode>) -> Self {
        match result {
            Ok(response) => Self::Ok { tag, response },
            Err(code) => Self::Error { tag, code },
        }
    }

    pub fn into_result(self) -> (WireTag, Result<ApResponse, ErrorCode>) {
        match self {
            Self::Ok { tag, response } => (tag, Ok(response)),
            Self::Error { tag, code } => (tag, Err(code)),
        }
    }
}

/// Transport-level errors distinct from `aP` operation `ErrorCode`s.
#[derive(Debug)]
pub enum WireError {
    Io(std::io::Error),
    Codec(serde_json::Error),
    FrameTooLarge { max: usize },
    TruncatedFrame,
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "aP wire io error: {err}"),
            Self::Codec(err) => write!(f, "aP wire codec error: {err}"),
            Self::FrameTooLarge { max } => write!(f, "aP wire frame exceeds {max} bytes"),
            Self::TruncatedFrame => write!(f, "aP wire frame ended before newline delimiter"),
        }
    }
}

impl std::error::Error for WireError {}

impl From<std::io::Error> for WireError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for WireError {
    fn from(value: serde_json::Error) -> Self {
        Self::Codec(value)
    }
}

/// Read one newline-delimited JSON request frame, returning `Ok(None)` on clean EOF.
pub fn read_request_frame<R: BufRead>(
    reader: &mut R,
) -> Result<Option<WireRequestFrame>, WireError> {
    let Some(bytes) = read_json_line(reader)? else {
        return Ok(None);
    };
    let frame: WireRequestFrame = serde_json::from_slice(&bytes)?;
    Ok(Some(frame))
}

/// Write one newline-delimited JSON response frame and flush.
pub fn write_response_frame<W: Write>(
    writer: &mut W,
    frame: &WireResponseFrame,
) -> Result<(), WireError> {
    let mut bytes = serde_json::to_vec(frame)?;
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()?;
    Ok(())
}

/// Write one newline-delimited JSON request frame and flush.
pub fn write_request_frame<W: Write>(
    writer: &mut W,
    frame: &WireRequestFrame,
) -> Result<(), WireError> {
    let mut bytes = serde_json::to_vec(frame)?;
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()?;
    Ok(())
}

/// Read one newline-delimited JSON response frame, returning `Ok(None)` on clean EOF.
pub fn read_response_frame<R: BufRead>(
    reader: &mut R,
) -> Result<Option<WireResponseFrame>, WireError> {
    let Some(bytes) = read_json_line(reader)? else {
        return Ok(None);
    };
    let frame: WireResponseFrame = serde_json::from_slice(&bytes)?;
    Ok(Some(frame))
}

fn read_json_line<R: BufRead>(reader: &mut R) -> Result<Option<Vec<u8>>, WireError> {
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Err(WireError::TruncatedFrame)
            };
        }
        let consumed = match available.iter().position(|byte| *byte == b'\n') {
            Some(pos) => pos + 1,
            None => available.len(),
        };
        if frame.len().saturating_add(consumed) > MAX_WIRE_FRAME_BYTES {
            return Err(WireError::FrameTooLarge {
                max: MAX_WIRE_FRAME_BYTES,
            });
        }
        frame.extend_from_slice(&available[..consumed]);
        reader.consume(consumed);
        if frame.last() == Some(&b'\n') {
            return Ok(Some(frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_request_and_response_round_trip_matches_alan_ap_schema() {
        let req = WireRequestFrame {
            tag: 7,
            request: ApRequest::Walk {
                fid: Fid::ROOT,
                newfid: Fid(1),
                names: vec!["doc".to_owned(), "revision".to_owned()],
            },
        };
        let mut buf = Vec::new();
        write_request_frame(&mut buf, &req).expect("encode request");
        assert!(buf.ends_with(b"\n"));
        let json: serde_json::Value = serde_json::from_slice(&buf).expect("valid json");
        assert_eq!(json["tag"], 7);
        assert_eq!(json["request"]["op"], "walk");
        assert_eq!(json["request"]["fid"], 0);
        assert_eq!(json["request"]["newfid"], 1);

        let decoded = read_request_frame(&mut buf.as_slice())
            .expect("decode request")
            .expect("some frame");
        assert_eq!(decoded, req);

        let err_resp = WireResponseFrame::from_result(7, Err(ErrorCode::NoAccess));
        let mut resp_buf = Vec::new();
        write_response_frame(&mut resp_buf, &err_resp).expect("encode response");
        let resp_json: serde_json::Value = serde_json::from_slice(&resp_buf).expect("valid json");
        assert_eq!(resp_json["status"], "error");
        assert_eq!(resp_json["code"], "no_access");

        let decoded_resp = read_response_frame(&mut resp_buf.as_slice())
            .expect("decode response")
            .expect("some response");
        assert_eq!(decoded_resp, err_resp);
    }
}

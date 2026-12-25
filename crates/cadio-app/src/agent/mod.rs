//! The agent channel: the commands a person's click runs, reached over a Unix socket.
//!
//! One surface, not a second vocabulary. A request names a command id and its parameters; the answer
//! is that command's result, or its refusal as a value. Everything else here is the boundary: who may
//! call (`token`), from where (`allow_paths`), what it may touch, and what record it leaves.
//!
//! The socket is a Unix domain socket in `$XDG_RUNTIME_DIR/cadio/`, mode `0600`, so the boundary is the
//! kernel's and the filesystem's rather than a port's. See
//! `docs/adr/0032-the-agent-reaches-the-registry-over-a-socket.md`.

use std::path::PathBuf;

pub mod ap_fs;
pub mod ap_server;
pub mod ap_wire;
pub mod channel;
pub mod host;
pub mod journal;
pub mod policy;

pub use ap_fs::{CadioApBackend, CadioApFs};
pub use ap_server::{AP_SOCKET_NAME, ApClient, ApRpc, ApServer, ApServerHandle};
pub use channel::{Channel, Next};
pub use host::{AgentCore, Decision, Host};
pub use journal::{Entry, Journal};
pub use policy::Policy;

/// One request on the channel.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The command id, exactly as the registry spells it.
    pub id: String,
    /// Its parameters, validated by the same rules a person's call goes through.
    #[serde(default)]
    pub params: serde_json::Value,
    /// The launch's token. Required on every request.
    #[serde(default)]
    pub token: String,
    /// The revision the caller planned against. A call that names one and finds the document moved is
    /// refused rather than reinterpreted.
    #[serde(default)]
    pub if_revision: Option<u64>,
    /// The folders this call may read and write. A file command with no folder here is refused.
    #[serde(default)]
    pub allow_paths: Vec<PathBuf>,
}

/// What came back.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// The refusal, in the same shape the window shows: `kind` and `message`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<serde_json::Value>,
}

impl Response {
    pub fn ok(result: serde_json::Value) -> Self {
        Self {
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn refused(kind: &str, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(serde_json::json!({ "kind": kind, "message": message.into() })),
        }
    }

    /// A refusal the registry produced, carried through with no rewriting.
    pub fn error(error: serde_json::Value) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(error),
        }
    }
}

/// What the channel is doing, for `agent.status` and the window's own status line.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct AgentState {
    /// Whether a socket is open in this process.
    pub listening: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socket: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_path: Option<String>,
    /// The command running right now, when one is: a person watching the window sees the work start,
    /// not only its journal entry afterwards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// How many clients are connected right now.
    pub clients: usize,
    /// How many calls this launch has carried.
    pub calls: u64,
    /// The last fifty, newest first.
    pub journal: Vec<Entry>,
}

/// Pure-Rust strict RFC 4648 standard base64 decoder shared across `cadio-app`.
///
/// Rejects non-multiple-of-4 lengths, invalid alphabet bytes, non-terminal padding (`=` before
/// the final 4-character quantum), lone `=` in position 2 without `=` in position 3, and
/// non-zero unused pad bits.
pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Result<u8, String> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            other => Err(format!("invalid base64 byte: 0x{other:02x}")),
        }
    }

    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return Err("base64 length must be a multiple of 4".to_owned());
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let (chunks, _) = bytes.as_chunks::<4>();
    let last_idx = chunks.len().saturating_sub(1);
    for (idx, chunk) in chunks.iter().enumerate() {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let pad_c = chunk[2] == b'=';
        let pad_d = chunk[3] == b'=';
        if (pad_c || pad_d) && idx != last_idx {
            return Err("base64 padding `=` is only allowed in the final quantum".to_owned());
        }
        if pad_c && !pad_d {
            return Err(
                "invalid base64 padding: `=` at position 2 requires `=` at position 3".to_owned(),
            );
        }
        out.push((a << 2) | (b >> 4));
        if pad_c {
            if b & 0x0f != 0 {
                return Err("non-zero canonical base64 pad bits".to_owned());
            }
        } else {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if pad_d {
                if c & 0x03 != 0 {
                    return Err("non-zero canonical base64 pad bits".to_owned());
                }
            } else {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod base64_tests {
    use super::decode_base64;

    #[test]
    fn strict_decode_base64_validates_padding_alignment_and_alphabet() {
        assert_eq!(decode_base64("").expect("empty"), b"");
        assert_eq!(decode_base64("Zg==").expect("1 byte"), b"f");
        assert_eq!(decode_base64("Zm8=").expect("2 bytes"), b"fo");
        assert_eq!(decode_base64("Zm9v").expect("3 bytes"), b"foo");
        assert_eq!(
            decode_base64("  Zm9v\nYmFy  ").expect("whitespace ignored"),
            b"foobar"
        );
        // Reject mid-stream padding, malformed alignment, lone pad, non-canonical bits, invalid bytes.
        assert!(decode_base64("Zg==Zm9v").is_err());
        assert!(decode_base64("Zm8=Zm9v").is_err());
        assert!(decode_base64("abc").is_err());
        assert!(decode_base64("Zg=A").is_err());
        assert!(decode_base64("Zh==").is_err());
        assert!(decode_base64("Zm9?").is_err());
    }
}

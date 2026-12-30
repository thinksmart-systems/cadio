//! The agent channel: the commands a person's click runs, reached over a local IPC endpoint.
//!
//! One surface, not a second vocabulary. A request names a command id and its parameters; the answer
//! is that command's result, or its refusal as a value. Everything else here is the boundary: who may
//! call (`token`), from where (`allow_paths`), what it may touch, and what record it leaves.
//!
//! On Unix the endpoint is a `0600` Unix domain socket in `$XDG_RUNTIME_DIR/cadio/`; on Windows it
//! is an ephemeral `127.0.0.1` loopback TCP listener advertised in `%LOCALAPPDATA%\cadio\run` with
//! per-session bearer-token authentication. See
//! `docs/adr/0032-the-agent-reaches-the-registry-over-a-socket.md`.

use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
pub mod ap_fs;
#[cfg(not(target_arch = "wasm32"))]
pub mod ap_server;
#[cfg(not(target_arch = "wasm32"))]
pub mod ap_wire;
#[cfg(not(target_arch = "wasm32"))]
pub mod channel;
pub mod host;
pub mod journal;
pub mod policy;
#[cfg(not(target_arch = "wasm32"))]
pub mod transport;

#[cfg(not(target_arch = "wasm32"))]
pub use ap_fs::{CadioApBackend, CadioApFs};
#[cfg(not(target_arch = "wasm32"))]
pub use ap_server::{AP_SOCKET_NAME, ApClient, ApServer};
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub use ap_server::{ApRpc, ApServerHandle};
#[cfg(not(target_arch = "wasm32"))]
pub use channel::{Channel, Next};
pub use host::{AgentCore, Decision, Host};
pub use journal::{Entry, Journal};
pub use policy::Policy;
#[cfg(not(target_arch = "wasm32"))]
pub use transport::{EndpointPath, LocalListener, LocalStream};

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

/// Owning Rust design source file and 1-based line number resolved for a pinned feature or
/// assembly occurrence.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
pub struct PinSourceLocation {
    pub file: String,
    pub line: u32,
}

impl PinSourceLocation {
    pub fn new(file: impl Into<String>, line: u32) -> Self {
        Self {
            file: file.into(),
            line,
        }
    }
}

impl From<&cadio_model::SourceLocation> for PinSourceLocation {
    fn from(location: &cadio_model::SourceLocation) -> Self {
        Self {
            file: location.file.clone(),
            line: location.line,
        }
    }
}

impl std::fmt::Display for PinSourceLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// GPU-picked persistent topology target awaiting a user comment in viewport Pin mode.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
pub struct PinTarget {
    /// Persistent entity or placed assembly occurrence identifier (`EntityId`).
    pub entity_id: String,
    /// Zero-based face index inside the entity's B-Rep topology (matching GPU ID buffer and `select.face`).
    pub face_id: u32,
    /// Persistent B-Rep `Face` identifier (`cadio_model::EntityId::value()`) when backed by a kernel solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology_face_id: Option<u64>,
    /// Owning part definition identifier when `entity_id` is a placed assembly occurrence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence_definition: Option<String>,
    /// Owning Rust design source location (`file:line`), when authored in Rust DSL or a design project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_location: Option<PinSourceLocation>,
}

impl PinTarget {
    /// Format the compact Swiss badge shown in the Agent bar (`@entity / @face#N · file.rs:line`).
    pub fn display_badge(&self) -> String {
        let base = format!("@{} / @face#{}", self.entity_id, self.face_id);
        match &self.source_location {
            Some(loc) => format!("{base} · {loc}"),
            None => base,
        }
    }

    /// Short entity-leaf chip for tight horizontal bars (`@leaf · face#N · file.rs:line`).
    pub fn compact_badge(&self) -> String {
        let leaf = self
            .entity_id
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.entity_id);
        let base = format!("@{leaf} · face#{}", self.face_id);
        match &self.source_location {
            Some(loc) => format!("{base} · {loc}"),
            None => base,
        }
    }

    /// Bind a user comment to this resolved topology target to produce a dispatchable [`PinAnnotation`].
    pub fn into_annotation(self, comment: impl Into<String>) -> PinAnnotation {
        PinAnnotation {
            entity_id: self.entity_id,
            face_id: self.face_id,
            topology_face_id: self.topology_face_id,
            occurrence_definition: self.occurrence_definition,
            source_location: self.source_location,
            comment: comment.into(),
        }
    }
}

/// Structured spatial annotation binding a user comment to GPU-picked persistent topology and
/// Rust source provenance, dispatched to the Agent bar and Agent channel.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
pub struct PinAnnotation {
    /// Persistent entity or placed assembly occurrence identifier (`EntityId`).
    pub entity_id: String,
    /// Zero-based face index inside the entity's B-Rep topology.
    pub face_id: u32,
    /// Persistent B-Rep `Face` identifier (`cadio_model::EntityId::value()`) when backed by a kernel solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology_face_id: Option<u64>,
    /// Owning part definition identifier when `entity_id` is a placed assembly occurrence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence_definition: Option<String>,
    /// Owning Rust design source location (`file:line`), when authored in Rust DSL or a design project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_location: Option<PinSourceLocation>,
    /// User's annotation comment bound to `(entity_id, face_id)`.
    pub comment: String,
}

impl PinAnnotation {
    /// Format the structured badge (`@entity / @face#N · file.rs:line`).
    pub fn display_badge(&self) -> String {
        let base = format!("@{} / @face#{}", self.entity_id, self.face_id);
        match &self.source_location {
            Some(loc) => format!("{base} · {loc}"),
            None => base,
        }
    }

    /// Format the structured Agent prompt carrying topology identity, source provenance, and comment.
    pub fn format_agent_prompt(&self) -> String {
        format!("[PIN {}] {}", self.display_badge(), self.comment.trim())
    }
}

/// Typed refusal emitted when a viewport Pin action cannot resolve a topology target or dispatch.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PinRefusal {
    /// Pointer clicked empty viewport background (GPU ID buffer returned `0`).
    EmptyBackground { point: [i32; 2] },
    /// Pointer coordinates fell outside the active viewport extent.
    OutOfViewportBounds { point: [i32; 2] },
    /// Current display style or pick filter disallows face picking (e.g. Wireframe).
    FacePickingDisabled,
    /// No GPU adapter was available to execute the ID-buffer picking pass.
    GpuPickerUnavailable,
    /// User attempted to submit a pin annotation with an empty or whitespace-only comment.
    EmptyComment,
    /// User attempted to submit a pin annotation without an active pinned face target.
    NoActivePinTarget,
}

impl PinRefusal {
    /// Stable machine-readable refusal kind for agent clients and diagnostics.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::EmptyBackground { .. } => "pin_empty_background",
            Self::OutOfViewportBounds { .. } => "pin_out_of_bounds",
            Self::FacePickingDisabled => "pin_face_picking_disabled",
            Self::GpuPickerUnavailable => "pin_gpu_picker_unavailable",
            Self::EmptyComment => "pin_empty_comment",
            Self::NoActivePinTarget => "pin_no_active_target",
        }
    }
}

impl std::fmt::Display for PinRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyBackground { point } => write!(
                f,
                "no geometry hit at viewport background ({}, {}): cannot pin empty space",
                point[0], point[1]
            ),
            Self::OutOfViewportBounds { point } => write!(
                f,
                "pointer ({}, {}) is outside the active viewport bounds",
                point[0], point[1]
            ),
            Self::FacePickingDisabled => write!(
                f,
                "face picking is disabled in the current display mode; switch to a shaded view to pin a face"
            ),
            Self::GpuPickerUnavailable => write!(
                f,
                "GPU ID-buffer picker is unavailable on this host; refusing to fabricate a topology pin"
            ),
            Self::EmptyComment => write!(f, "pin annotation comment cannot be empty"),
            Self::NoActivePinTarget => {
                write!(
                    f,
                    "click a 3D face in Pin mode before dispatching a comment"
                )
            }
        }
    }
}

impl std::error::Error for PinRefusal {}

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
    /// Structured spatial viewport pin annotations dispatched to the Agent channel (oldest first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pin_annotations: Vec<PinAnnotation>,
}

/// Pure-Rust strict RFC 4648 standard base64 decoder shared across `cadio-app`.
///
/// Rejects non-multiple-of-4 lengths, invalid alphabet bytes, non-terminal padding (`=` before
/// the final 4-character quantum), lone `=` in position 2 without `=` in position 3, and
/// non-zero unused pad bits.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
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

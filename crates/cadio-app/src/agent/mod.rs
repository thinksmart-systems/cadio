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

pub use ap_fs::CadioApFs;
pub use ap_server::{AP_SOCKET_NAME, ApClient, ApServer};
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

//! `cadio mcp`: the registry, spoken as MCP on stdio.
//!
//! The client launches this server to drive a window or a headless session. The tool list comes from
//! this build's command registry, so each registered command has a corresponding tool.
//!
//! Framing is one JSON-RPC 2.0 message per line, which is the stdio transport MCP states.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agent::journal::digest;
use crate::agent::{Host, Request, Response, channel};
use crate::session::{Registry, builtin};

/// Tool-surface exposure mode for `cadio mcp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum McpMode {
    /// Default O(1) progressive-disclosure facade (`cmd_catalog`, `cmd_exec`,
    /// `cadio_eval`, `cadio_inspect`).
    #[default]
    Compact,
    /// Legacy 1:1 enumeration of every registered command as an individual MCP tool (`--raw-tools`).
    RawTools,
}

pub use crate::mcp_facade::{CadioCatalogAdapter, serve_compact};

/// Where a bridge sends its calls.
pub enum Backend {
    /// A running window: the channel it opened.
    Live { socket: PathBuf, token: String },
    /// A session of its own, with no window.
    Owned(Box<Host>),
}

impl Backend {
    /// The live channel, or a sentence saying which socket was looked for.
    pub fn live() -> Result<Self, String> {
        let dir = channel::run_dir().map_err(|error| error.to_string())?;
        Self::live_in(&dir)
    }

    /// The live channel in a stated directory, which is what a test uses.
    pub fn live_in(dir: &Path) -> Result<Self, String> {
        let socket = dir.join("agent.sock");
        if !channel::listening(&socket) {
            return Err(format!(
                "no Cadio window is listening on {}: start one with the agent channel open, or run \
                 `cadio mcp --headless --document <path>` to serve a session of its own",
                socket.display()
            ));
        }
        let token = std::fs::read_to_string(dir.join("agent.token")).map_err(|error| {
            format!(
                "the socket at {} answers but its token cannot be read: {error}",
                socket.display()
            )
        })?;
        Ok(Self::Live { socket, token })
    }

    /// A session of this process's own, optionally loaded from a document.
    pub fn headless(document: Option<&Path>, allow: Vec<PathBuf>) -> Result<Self, String> {
        let mut host = Host::new();
        if let Some(path) = document {
            let response = host.call(Request {
                id: "doc.open".to_owned(),
                params: json!({ "path": path.display().to_string() }),
                token: String::new(),
                if_revision: None,
                allow_paths: allow,
            });
            if !response.ok {
                return Err(format!(
                    "cannot open {}: {}",
                    path.display(),
                    response
                        .error
                        .map(|error| error.to_string())
                        .unwrap_or_default()
                ));
            }
        }
        Ok(Self::Owned(Box::new(host)))
    }

    pub(crate) fn call(
        &mut self,
        id: &str,
        params: Value,
        if_revision: Option<u64>,
        allow_paths: Vec<PathBuf>,
    ) -> Response {
        match self {
            Backend::Live { socket, token } => {
                let request = Request {
                    id: id.to_owned(),
                    params,
                    token: token.trim().to_owned(),
                    if_revision,
                    allow_paths,
                };
                channel::call(socket, &request).unwrap_or_else(|error| {
                    Response::refused(
                        "channel_closed",
                        format!("the window stopped answering: {error}"),
                    )
                })
            }
            Backend::Owned(host) => host.call(Request {
                id: id.to_owned(),
                params,
                token: String::new(),
                if_revision,
                allow_paths,
            }),
        }
    }
}

fn tool_descriptions(registry: &Registry) -> Vec<Value> {
    registry
        .commands()
        .iter()
        .map(|command| {
            let label = command.label;
            let short = command.short;
            json!({
                "name": command.id,
                "title": label,
                "description": if short.is_empty() {
                    label.to_owned()
                } else {
                    format!("{label} ({short})")
                },
                "inputSchema": command.params_schema(),
            })
        })
        .collect()
}

/// Answer requests using the requested [`McpMode`]. One line in, one line out.
pub fn serve_with_mode<R: BufRead, W: Write>(
    input: R,
    output: W,
    backend: &mut Backend,
    allow: &[PathBuf],
    mode: McpMode,
) -> std::io::Result<()> {
    match mode {
        McpMode::Compact => serve_compact(input, output, backend, allow),
        McpMode::RawTools => serve_raw(input, output, backend, allow),
    }
}

/// Answer requests until the input ends in raw 1:1 registry mode. One line in, one line out.
pub fn serve<R: BufRead, W: Write>(
    input: R,
    output: W,
    backend: &mut Backend,
    allow: &[PathBuf],
) -> std::io::Result<()> {
    serve_raw(input, output, backend, allow)
}

const PROTOCOL: &str = "2025-06-18";

fn serve_raw<R: BufRead, W: Write>(
    mut input: R,
    mut output: W,
    backend: &mut Backend,
    allow: &[PathBuf],
) -> std::io::Result<()> {
    // Discovering tools through the bridge's local registry leaves the session untouched.
    // A system.commands request would consume a pending agent.stop.
    let registry = Registry::new(builtin());
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(error) => {
                let answer = error_answer(Value::Null, -32700, &format!("not JSON: {error}"));
                writeln!(output, "{answer}")?;
                output.flush()?;
                continue;
            }
        };
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        // A notification has no id and is never answered.
        let notification = id.is_none();

        let answer = match method.as_str() {
            "initialize" => Some(ok_answer(
                id.clone().unwrap_or(Value::Null),
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "cadio", "version": env!("CARGO_PKG_VERSION") },
                }),
            )),
            "notifications/initialized" | "notifications/cancelled" => None,
            "ping" => Some(ok_answer(id.clone().unwrap_or(Value::Null), json!({}))),
            "tools/list" => Some(ok_answer(
                id.clone().unwrap_or(Value::Null),
                json!({ "tools": tool_descriptions(&registry) }),
            )),
            "tools/call" => {
                let params = message.get("params").cloned().unwrap_or(json!({}));
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                if name.is_empty() {
                    Some(error_answer(
                        id.clone().unwrap_or(Value::Null),
                        -32602,
                        "tools/call needs `name`",
                    ))
                } else if registry.get(&name).is_none() {
                    // No command, no tool: this is a protocol error, not a refusal.
                    Some(error_answer(
                        id.clone().unwrap_or(Value::Null),
                        -32602,
                        &format!("no tool `{name}`: the tool list is the command registry"),
                    ))
                } else {
                    let if_revision = arguments.get("if_revision").and_then(Value::as_u64);
                    let mut parameters = arguments.clone();
                    if let Some(map) = parameters.as_object_mut() {
                        map.remove("if_revision");
                        map.remove("allow_paths");
                    }
                    let allow_paths = arguments
                        .get("allow_paths")
                        .and_then(Value::as_array)
                        .map(|paths| {
                            paths
                                .iter()
                                .filter_map(Value::as_str)
                                .map(PathBuf::from)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_else(|| allow.to_vec());
                    let response = backend.call(&name, parameters, if_revision, allow_paths);
                    let body = if response.ok {
                        response.result.clone().unwrap_or(Value::Null)
                    } else {
                        response.error.clone().unwrap_or(Value::Null)
                    };
                    // A result that is a picture is delivered as a picture. The rule is the result's
                    // own media type, not a list of tool names: a command that answers with an image
                    // reaches a client as an image block the day it exists.
                    let mut content = Vec::new();
                    if let (Some(mime), Some(data)) = (body["mime"].as_str(), body["data"].as_str())
                        && mime.starts_with("image/")
                    {
                        content.push(json!({ "type": "image", "mimeType": mime, "data": data }));
                    }
                    content.push(json!({
                        "type": "text",
                        "text": serde_json::to_string_pretty(&body).unwrap_or_default(),
                    }));
                    Some(ok_answer(
                        id.clone().unwrap_or(Value::Null),
                        json!({
                            "content": content,
                            "structuredContent": body,
                            "isError": !response.ok,
                        }),
                    ))
                }
            }
            other => Some(error_answer(
                id.clone().unwrap_or(Value::Null),
                -32601,
                &format!("no method `{other}`"),
            )),
        };

        if notification {
            continue;
        }
        if let Some(answer) = answer {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
}

fn ok_answer(id: Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error_answer(id: Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/// `cadio mcp [--headless --document <path>] [--raw-tools] [--allow <dir>]`.
pub fn run(args: Vec<String>) {
    let mut args = args.into_iter();
    let mut headless = false;
    let mut raw_tools = false;
    let mut document: Option<PathBuf> = None;
    let mut allow: Vec<PathBuf> = Vec::new();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--headless" => headless = true,
            "--raw-tools" => raw_tools = true,
            "--document" => document = args.next().map(PathBuf::from),
            "--allow" => allow.extend(args.next().map(PathBuf::from)),
            other => {
                eprintln!("unknown option `{other}`");
                std::process::exit(2);
            }
        }
    }
    if allow.is_empty() {
        allow = document
            .as_ref()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok())
            .into_iter()
            .collect();
    }

    let mut backend = if headless {
        match Backend::headless(document.as_deref(), allow.clone()) {
            Ok(backend) => backend,
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(2);
            }
        }
    } else {
        match Backend::live() {
            Ok(backend) => backend,
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(2);
            }
        }
    };

    let mode = if raw_tools {
        McpMode::RawTools
    } else {
        McpMode::Compact
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let _ = serve_with_mode(stdin.lock(), stdout.lock(), &mut backend, &allow, mode);
}

/// A parameter digest, for a log line that should not print a whole argument object.
pub fn arguments_digest(arguments: &Value) -> String {
    digest(arguments)
}

//! `cadio mcp`: the registry, spoken as MCP on stdio.
//!
//! A client launches this, so this is a server; the window is the thing being driven. The tool list is
//! not written here — it is `system.commands` read from whichever session the bridge is attached to, so
//! a command registered today is a tool today and there is no second vocabulary to drift.
//!
//! Framing is one JSON-RPC 2.0 message per line, which is the stdio transport MCP states.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agent::journal::digest;
use crate::agent::{Host, Request, Response, channel};

/// The protocol version this server implements.
const PROTOCOL: &str = "2025-06-18";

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

    fn call(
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

    /// The tool list.
    ///
    /// It is read from *this build's* registry rather than asked of the session, because it is the
    /// same registry on both sides of the socket — and because asking cost more than a round trip: a
    /// `system.commands` request is a call like any other, so a client that had just sent `agent.stop`
    /// had the stop spent on the bridge's own lookup, and the tool it then asked for looked missing.
    fn tools(&mut self) -> Result<Vec<Value>, String> {
        let _ = self;
        let registry = crate::session::Registry::new(crate::session::builtin());
        Ok(registry
            .commands()
            .iter()
            .map(|command| {
                let name = command.id.to_owned();
                let label = command.label;
                let short = command.short;
                json!({
                    "name": name,
                    "title": label,
                    "description": if short.is_empty() {
                        label.to_owned()
                    } else {
                        format!("{label} ({short})")
                    },
                    "inputSchema": command.params_schema(),
                })
            })
            .collect())
    }
}

/// Answer requests until the input ends. One line in, one line out.
pub fn serve<R: BufRead, W: Write>(
    mut input: R,
    mut output: W,
    backend: &mut Backend,
    allow: &[PathBuf],
) -> std::io::Result<()> {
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
            "tools/list" => match backend.tools() {
                Ok(tools) => Some(ok_answer(
                    id.clone().unwrap_or(Value::Null),
                    json!({ "tools": tools }),
                )),
                Err(message) => Some(error_answer(
                    id.clone().unwrap_or(Value::Null),
                    -32603,
                    &message,
                )),
            },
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
                } else if !backend
                    .tools()
                    .map(|tools| {
                        tools
                            .iter()
                            .any(|tool| tool["name"].as_str() == Some(name.as_str()))
                    })
                    .unwrap_or(false)
                {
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

/// `cadio mcp [--headless --document <path>] [--allow <dir>]`.
pub fn run(args: Vec<String>) {
    let mut args = args.into_iter();
    let mut headless = false;
    let mut document: Option<PathBuf> = None;
    let mut allow: Vec<PathBuf> = Vec::new();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--headless" => headless = true,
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

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let _ = serve(stdin.lock(), stdout.lock(), &mut backend, &allow);
}

/// A parameter digest, for a log line that should not print a whole argument object.
pub fn arguments_digest(arguments: &Value) -> String {
    digest(arguments)
}

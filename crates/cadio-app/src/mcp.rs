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
use crate::agent::policy::narrow_optional_allow_paths;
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
                        if name != "plan.run" {
                            map.remove("allow_paths");
                        }
                    }
                    let response =
                        match narrow_optional_allow_paths(allow, arguments.get("allow_paths")) {
                            Ok(allow_paths) => {
                                if name == "plan.run"
                                    && let Some(map) = parameters.as_object_mut()
                                {
                                    map.insert(
                                        "allow_paths".to_owned(),
                                        Value::Array(
                                            allow_paths
                                                .iter()
                                                .map(|p| Value::String(p.display().to_string()))
                                                .collect(),
                                        ),
                                    );
                                }
                                backend.call(&name, parameters, if_revision, allow_paths)
                            }
                            Err(message) => Response::refused("path_refused", message),
                        };
                    let mut body = if response.ok {
                        response.result.clone().unwrap_or(Value::Null)
                    } else {
                        response.error.clone().unwrap_or(Value::Null)
                    };
                    // A result that is a picture (or review sheet with optional section) is
                    // delivered as image block(s) only: strip raw base64 from the accompanying
                    // JSON text and `structuredContent` metadata.
                    let mut content = Vec::new();
                    for image in extract_image_payloads(&mut body) {
                        content.push(json!({
                            "type": "image",
                            "mimeType": image.mime_type,
                            "data": image.data,
                        }));
                    }
                    content.push(json!({
                        "type": "text",
                        "text": serde_json::to_string(&body).unwrap_or_default(),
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

/// Extracted binary image payload stripped from JSON metadata so base64 appears only once
/// (in the MCP `image` content block) instead of polluting `text` or `structuredContent`.
pub(crate) struct ExtractedImage {
    pub mime_type: String,
    pub data: String,
}

/// If `value` is an `image/*` command payload (`{ "mime": "image/...", "data": "<b64>", ... }`),
/// extract its image block and rewrite `value` in place to compact metadata (`width`, `height`,
/// `mime_type`, `sha256`, `bytes`) with raw base64 removed.
pub(crate) fn extract_image_payload(value: &mut Value) -> Option<ExtractedImage> {
    let map = value.as_object_mut()?;
    let mime = map.get("mime").and_then(Value::as_str)?;
    if !mime.starts_with("image/") {
        return None;
    }
    let data = map.get("data").and_then(Value::as_str)?;
    if data.is_empty() {
        return None;
    }
    let mime_type = mime.to_owned();
    let data = data.to_owned();
    map.remove("data");
    map.remove("mime");
    map.insert("mime_type".to_owned(), json!(mime_type));
    if let Ok(raw) = crate::mcp_facade::decode_base64(&data) {
        map.insert("bytes".to_owned(), json!(raw.len()));
        map.insert(
            "sha256".to_owned(),
            json!(cadio_model::content_digest(&raw)),
        );
    }
    Some(ExtractedImage { mime_type, data })
}

/// Extract one or more `image/*` payloads from a command result (`view.capture` top-level image or
/// nested `sheet` / `section` images from `observe.review_sheet`), stripping raw base64 in place.
pub(crate) fn extract_image_payloads(value: &mut Value) -> Vec<ExtractedImage> {
    if let Some(image) = extract_image_payload(value) {
        return vec![image];
    }
    let Some(map) = value.as_object_mut() else {
        return Vec::new();
    };
    let mut images = Vec::new();
    for key in ["sheet", "section"] {
        if let Some(child) = map.get_mut(key)
            && let Some(image) = extract_image_payload(child)
        {
            images.push(image);
        }
    }
    images
}

/// Inspect a Compact-mode `cmd_exec` JSON-RPC reply and hoist any `image/*` step payloads
/// out of the JSON text block into sibling MCP `image` content blocks.
pub(crate) fn hoist_cmd_exec_images(reply: &mut Value) {
    let Some(result) = reply.get_mut("result").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) else {
        return;
    };
    let mut hoisted = Vec::new();
    for block in content.iter_mut() {
        if block.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let Some(text) = block.get("text").and_then(Value::as_str) else {
            continue;
        };
        let Ok(mut payload) = serde_json::from_str::<Value>(text) else {
            continue;
        };
        let mut extracted = Vec::new();
        if let Some(results) = payload.get_mut("results").and_then(Value::as_array_mut) {
            for item in results {
                if let Some(res) = item.get_mut("result") {
                    let imgs = extract_image_payloads(res);
                    if !imgs.is_empty() {
                        extracted.extend(imgs);
                    } else if let Some(steps) = res.get_mut("steps").and_then(Value::as_array_mut) {
                        for step in steps {
                            if let Some(step_res) = step.get_mut("result") {
                                extracted.extend(extract_image_payloads(step_res));
                            }
                        }
                    }
                }
            }
        }
        if !extracted.is_empty() {
            if let Ok(compact) = serde_json::to_string(&payload)
                && let Some(obj) = block.as_object_mut()
            {
                obj.insert("text".to_owned(), Value::String(compact));
            }
            hoisted.extend(extracted);
        }
    }
    for image in hoisted {
        content.push(json!({
            "type": "image",
            "mimeType": image.mime_type,
            "data": image.data,
        }));
    }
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
                let _ = writeln!(std::io::stderr(), "unknown option `{other}`");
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
                let _ = writeln!(std::io::stderr(), "{message}");
                std::process::exit(2);
            }
        }
    } else {
        match Backend::live() {
            Ok(backend) => backend,
            Err(message) => {
                let _ = writeln!(std::io::stderr(), "{message}");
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

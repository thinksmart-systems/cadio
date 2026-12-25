//! Cross-platform progressive-disclosure JSON-RPC 2.0 catalog MCP server adapter.
//!
//! `nsh-agent-mcp v0.18.0` currently requires `nsh-ui-agent/ipc-unix` (Unix-only), while
//! `nsh-ui-agent::catalog` itself is fully cross-platform. On non-Unix targets (Windows), this
//! pure-safe-Rust module implements the identical `CatalogMcpServer` progressive-disclosure facade
//! (`cmd_catalog`, `cmd_exec`, and registered extension tools) directly over `nsh_ui_agent::catalog`.

use std::sync::Arc;

use nsh_ui_agent::catalog::{
    CatalogQuery, CommandCatalog, CommandExecutor, ExecRefusal, ExecRequest, ExecResponse,
};
use serde::Serialize;
use serde_json::{Value, json};

const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";

/// Tool exposure mode for [`CatalogMcpServer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogToolMode {
    #[default]
    Compact,
}

/// Configuration for [`CatalogMcpServer`].
#[derive(Clone, Debug)]
pub struct CatalogServerConfig {
    server_name: String,
    server_version: String,
    mode: CatalogToolMode,
}

impl Default for CatalogServerConfig {
    fn default() -> Self {
        Self {
            server_name: "cadio".to_owned(),
            server_version: env!("CARGO_PKG_VERSION").to_owned(),
            mode: CatalogToolMode::Compact,
        }
    }
}

impl CatalogServerConfig {
    pub fn with_server_info(mut self, name: impl Into<String>, version: impl Into<String>) -> Self {
        self.server_name = name.into();
        self.server_version = version.into();
        self
    }

    pub fn with_mode(mut self, mode: CatalogToolMode) -> Self {
        self.mode = mode;
        self
    }
}

/// Metadata and JSON Schema for a custom MCP extension tool (`cadio_eval`, `cadio_inspect`).
#[derive(Clone, Debug)]
pub struct CustomToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Option<Value>,
}

impl CustomToolDefinition {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            annotations: None,
        }
    }

    pub fn with_annotations(mut self, annotations: Value) -> Self {
        self.annotations = Some(annotations);
        self
    }
}

/// Single MCP tool content block (`text` or inline base64 `image`).
#[derive(Clone, Debug)]
pub struct McpContentBlock(Value);

impl McpContentBlock {
    pub fn text(text: impl Into<String>) -> Self {
        Self(json!({
            "type": "text",
            "text": text.into(),
        }))
    }

    pub fn png(bytes: Vec<u8>) -> Self {
        Self(json!({
            "type": "image",
            "mimeType": "image/png",
            "data": encode_base64(&bytes),
        }))
    }

    fn into_value(self) -> Value {
        self.0
    }
}

/// Result returned by a [`CustomToolHandler`] invocation.
#[derive(Clone, Debug)]
pub struct McpToolResult {
    content: Vec<McpContentBlock>,
    is_error: bool,
}

impl McpToolResult {
    pub fn json<T: Serialize>(value: &T) -> Self {
        let serialized = serde_json::to_value(value).unwrap_or(Value::Null);
        let is_error = serialized.get("ok").and_then(Value::as_bool) == Some(false);
        let text = serde_json::to_string(&serialized).unwrap_or_else(|_| serialized.to_string());
        Self {
            content: vec![McpContentBlock::text(text)],
            is_error,
        }
    }

    pub fn blocks(content: Vec<McpContentBlock>) -> Self {
        Self {
            content,
            is_error: false,
        }
    }

    fn into_json(self) -> Value {
        let content: Vec<Value> = self
            .content
            .into_iter()
            .map(McpContentBlock::into_value)
            .collect();
        json!({
            "content": content,
            "isError": self.is_error,
        })
    }
}

/// Extension tool trait registered onto [`CatalogMcpServer`].
pub trait CustomToolHandler: Send + Sync {
    fn definition(&self) -> CustomToolDefinition;
    fn call(&self, arguments: Value) -> Result<McpToolResult, String>;
}

/// Progressive-disclosure JSON-RPC 2.0 MCP server backed by [`CommandCatalog`] and
/// [`CommandExecutor`].
pub struct CatalogMcpServer {
    catalog: Arc<dyn CommandCatalog>,
    executor: Arc<dyn CommandExecutor>,
    config: CatalogServerConfig,
    extensions: Vec<(CustomToolDefinition, Arc<dyn CustomToolHandler>)>,
}

impl CatalogMcpServer {
    pub fn with_config(
        catalog: Arc<dyn CommandCatalog>,
        executor: Arc<dyn CommandExecutor>,
        config: CatalogServerConfig,
    ) -> Self {
        Self {
            catalog,
            executor,
            config,
            extensions: Vec::new(),
        }
    }

    pub fn register_extension(
        &mut self,
        handler: Arc<dyn CustomToolHandler>,
    ) -> Result<(), String> {
        let def = handler.definition();
        if def.name.is_empty()
            || def.name == "cmd_catalog"
            || def.name == "cmd_exec"
            || self.extensions.iter().any(|(d, _)| d.name == def.name)
        {
            return Err(format!("duplicate or reserved tool name `{}`", def.name));
        }
        self.extensions.push((def, handler));
        Ok(())
    }

    /// Process one JSON-RPC 2.0 message, returning `None` for notifications.
    pub fn handle_message(&mut self, message: Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC notifications omit `id` and must never receive a reply.
        let id = id?;

        match method {
            "initialize" => {
                let protocol = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": protocol,
                        "capabilities": { "tools": {} },
                        "serverInfo": {
                            "name": self.config.server_name,
                            "version": self.config.server_version,
                        },
                    },
                }))
            }
            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {},
            })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": self.list_tools(),
                },
            })),
            "tools/call" => Some(self.call_tool(id, params)),
            _ => Some(rpc_error(id, -32601, format!("Method not found: {method}"))),
        }
    }

    fn list_tools(&self) -> Vec<Value> {
        let _ = self.config.mode;
        let mut tools = vec![
            json!({
                "name": "cmd_catalog",
                "description": "Discover Cadio commands progressively: call with no args for domain counts, with domain/query to search, or with ids for full JSON schemas.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "domain": { "type": "string" },
                        "query": { "type": "string" },
                        "ids": { "type": "array", "items": { "type": "string" } },
                        "limit": { "type": "integer", "minimum": 0 }
                    },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "cmd_exec",
                "description": "Execute a single Cadio command (`id` + `params`) or atomic batch (`steps`) with optional `if_revision` lock and `observe_mode`.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "params": { "type": "object" },
                        "steps": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string" },
                                    "params": { "type": "object" }
                                },
                                "required": ["id"]
                            }
                        },
                        "if_revision": { "type": "integer", "minimum": 0 },
                        "strict": { "type": "boolean" },
                        "observe_mode": { "type": "string", "enum": ["delta", "full", "none"] }
                    },
                    "additionalProperties": false
                }
            }),
        ];
        for (def, _) in &self.extensions {
            let mut entry = json!({
                "name": def.name,
                "description": def.description,
                "inputSchema": def.input_schema,
            });
            if let Some(annotations) = &def.annotations
                && let Some(obj) = entry.as_object_mut()
            {
                obj.insert("annotations".to_owned(), annotations.clone());
            }
            tools.push(entry);
        }
        tools
    }

    fn call_tool(&self, id: Value, params: Value) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return rpc_error(id, -32602, "missing tool name".to_owned());
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        match name {
            "cmd_catalog" => match serde_json::from_value::<CatalogQuery>(arguments) {
                Ok(query) => {
                    let response = self.catalog.query_catalog(&query);
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": McpToolResult::json(&response).into_json(),
                    })
                }
                Err(err) => rpc_error(id, -32602, format!("invalid cmd_catalog arguments: {err}")),
            },
            "cmd_exec" => match serde_json::from_value::<ExecRequest>(arguments) {
                Ok(request) => {
                    let response = self.executor.execute(&request);
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": McpToolResult::json(&response).into_json(),
                    })
                }
                Err(err) => {
                    let refused = ExecResponse::refused(
                        0,
                        None,
                        ExecRefusal::new(
                            "invalid_params",
                            format!("invalid cmd_exec arguments: {err}"),
                        ),
                    );
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": McpToolResult::json(&refused).into_json(),
                    })
                }
            },
            other => {
                let Some((_, handler)) = self.extensions.iter().find(|(d, _)| d.name == other)
                else {
                    return rpc_error(id, -32602, format!("Unknown tool: {other}"));
                };
                let result = match handler.call(arguments) {
                    Ok(res) => res.into_json(),
                    Err(err) => json!({
                        "content": [{ "type": "text", "text": err }],
                        "isError": true,
                    }),
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": result,
                })
            }
        }
    }
}

fn rpc_error(id: Value, code: i32, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        },
    })
}

/// Pure-safe-Rust RFC 4648 standard base64 encoder for inline PNG MCP image blocks.
fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_facade::{CadioCatalogAdapter, decode_base64};
    use nsh_ui_agent::catalog::ExecStepOutcome;

    struct StubExecutor;
    impl CommandExecutor for StubExecutor {
        fn execute(&self, request: &ExecRequest) -> ExecResponse {
            match request.normalized_steps() {
                Ok(steps) => ExecResponse::ok(
                    1,
                    steps
                        .into_iter()
                        .enumerate()
                        .map(|(i, s)| ExecStepOutcome {
                            step: i,
                            id: s.id,
                            ok: true,
                            result: Some(json!({ "echo": s.params })),
                            refusal: None,
                        })
                        .collect(),
                ),
                Err(refusal) => ExecResponse::refused(0, None, refusal),
            }
        }
    }

    struct StubExtension;
    impl CustomToolHandler for StubExtension {
        fn definition(&self) -> CustomToolDefinition {
            CustomToolDefinition::new(
                "cadio_eval",
                "Evaluate test extension",
                json!({ "type": "object" }),
            )
            .with_annotations(json!({ "readOnlyHint": false }))
        }

        fn call(&self, _arguments: Value) -> Result<McpToolResult, String> {
            Ok(McpToolResult::blocks(vec![
                McpContentBlock::text(r#"{"ok":true}"#),
                McpContentBlock::png(b"\x89PNG\r\n\x1a\nhello".to_vec()),
            ]))
        }
    }

    #[test]
    fn compact_catalog_server_handles_initialize_list_query_exec_and_extensions() {
        let catalog = Arc::new(CadioCatalogAdapter::builtin());
        let executor = Arc::new(StubExecutor);
        let config = CatalogServerConfig::default()
            .with_server_info("cadio", "0.1.0")
            .with_mode(CatalogToolMode::Compact);
        let mut server = CatalogMcpServer::with_config(catalog, executor, config);
        server
            .register_extension(Arc::new(StubExtension))
            .expect("register extension");

        // Notification yields no reply.
        assert!(
            server
                .handle_message(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
                .is_none()
        );

        let init = server
            .handle_message(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26" }
            }))
            .expect("init reply");
        assert_eq!(init["result"]["serverInfo"]["name"], json!("cadio"));

        let list = server
            .handle_message(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
            .expect("tools/list reply");
        let list_bytes = serde_json::to_string(&list["result"]).expect("serialize");
        assert!(list_bytes.len() <= 8_000, "list len={}", list_bytes.len());
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|t| t["name"].as_str().expect("name"))
            .collect();
        assert_eq!(names, vec!["cmd_catalog", "cmd_exec", "cadio_eval"]);

        let cat = server
            .handle_message(json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "cmd_catalog", "arguments": { "ids": ["doc.create_body"] } }
            }))
            .expect("catalog reply");
        let cat_body: Value =
            serde_json::from_str(cat["result"]["content"][0]["text"].as_str().expect("text"))
                .expect("json");
        assert_eq!(cat_body["descriptors"][0]["id"], json!("doc.create_body"));

        let exec = server
            .handle_message(json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "cmd_exec", "arguments": { "id": "observe.document" } }
            }))
            .expect("exec reply");
        assert_eq!(exec["result"]["isError"], json!(false));

        let ext = server
            .handle_message(json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "cadio_eval", "arguments": {} }
            }))
            .expect("ext reply");
        assert_eq!(ext["result"]["isError"], json!(false));
        let img = &ext["result"]["content"][1];
        assert_eq!(img["mimeType"], json!("image/png"));
        assert_eq!(
            decode_base64(img["data"].as_str().expect("b64")).expect("decode"),
            b"\x89PNG\r\n\x1a\nhello"
        );

        let unknown = server
            .handle_message(json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "does.not.exist", "arguments": {} }
            }))
            .expect("unknown tool reply");
        assert_eq!(unknown["error"]["code"], json!(-32602));

        let ping = server
            .handle_message(json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" }))
            .expect("ping reply");
        assert_eq!(ping["result"], json!({}));
    }
}

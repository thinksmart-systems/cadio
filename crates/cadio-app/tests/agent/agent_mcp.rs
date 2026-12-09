//! The MCP bridge: the registry as tools, refusals as results, and nothing else on the wire.

use std::io::Cursor;
use std::path::PathBuf;

use serde_json::{Value, json};

use cadio_app::agent::Host;
use cadio_app::mcp::{self, Backend};
use cadio_app::session::Registry;

/// Send messages, return the answers as parsed JSON, one per line.
fn exchange(backend: &mut Backend, messages: &[Value], allow: &[PathBuf]) -> Vec<Value> {
    let mut input = String::new();
    for message in messages {
        input.push_str(&serde_json::to_string(message).expect("a message"));
        input.push('\n');
    }
    let mut output = Vec::new();
    mcp::serve(Cursor::new(input.into_bytes()), &mut output, backend, allow)
        .expect("the loop runs");
    String::from_utf8(output)
        .expect("answers are UTF-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("an answer is JSON"))
        .collect()
}

fn owned() -> Backend {
    Backend::Owned(Box::new(Host::new()))
}

fn request(id: u32, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn call_tool(id: u32, name: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
}

#[test]
fn initialize_names_the_protocol_and_the_server() {
    let answers = exchange(
        &mut owned(),
        &[request(
            1,
            "initialize",
            json!({ "protocolVersion": "2025-06-18" }),
        )],
        &[],
    );
    assert_eq!(answers.len(), 1, "{answers:?}");
    let result = &answers[0]["result"];
    assert_eq!(result["serverInfo"]["name"], json!("cadio"));
    assert!(result["protocolVersion"].as_str().is_some());
    assert!(result["capabilities"]["tools"].is_object());
}

#[test]
fn the_tools_are_the_registry() {
    let registry = Registry::new(cadio_app::session::builtin());
    let answers = exchange(
        &mut owned(),
        &[
            request(1, "initialize", json!({})),
            request(2, "tools/list", json!({})),
            request(3, "ping", json!({})),
        ],
        &[],
    );
    let tools = answers[1]["result"]["tools"]
        .as_array()
        .expect("tools")
        .clone();
    let listed: std::collections::BTreeSet<String> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name").to_owned())
        .collect();
    let registered: std::collections::BTreeSet<String> = registry
        .commands()
        .iter()
        .map(|command| command.id.to_owned())
        .collect();
    assert_eq!(listed.len(), registered.len(), "one tool per command");
    assert_eq!(listed, registered, "and the same names");
    for tool in &tools {
        assert!(
            tool["inputSchema"].is_object(),
            "{} declares its parameters: {tool}",
            tool["name"]
        );
    }
    assert_eq!(answers[2]["result"], json!({}), "ping answers");
}

#[test]
fn a_refusal_is_a_result_with_its_kind_and_changes_nothing() {
    let mut backend = owned();
    let answers = exchange(
        &mut backend,
        &[
            call_tool(
                1,
                "doc.save",
                json!({ "path": "/etc/cadios-mcp-would-write-here.cadio" }),
            ),
            call_tool(2, "observe.document", json!({})),
        ],
        &[PathBuf::from("/tmp/cadio-mcp-allowed")],
    );
    let refused = &answers[0]["result"];
    assert_eq!(refused["isError"], json!(true), "{refused}");
    assert_eq!(refused["structuredContent"]["kind"], json!("path_refused"));
    let text = refused["content"][0]["text"]
        .as_str()
        .expect("a text block");
    assert!(text.contains("path_refused"), "{text}");
    assert!(!std::path::Path::new("/etc/cadios-mcp-would-write-here.cadio").exists());

    let document = &answers[1]["result"]["structuredContent"];
    assert_eq!(document["revision"], json!(0), "the refusal moved nothing");
}

#[test]
fn an_unknown_tool_is_a_protocol_error() {
    let answers = exchange(&mut owned(), &[call_tool(1, "doc.invent", json!({}))], &[]);
    assert_eq!(answers[0]["error"]["code"], json!(-32602), "{answers:?}");
    assert!(
        answers[0]["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("doc.invent")
    );
}

#[test]
fn an_unknown_method_is_a_protocol_error() {
    let answers = exchange(
        &mut owned(),
        &[request(1, "resources/list", json!({}))],
        &[],
    );
    assert_eq!(answers[0]["error"]["code"], json!(-32601), "{answers:?}");
}

#[test]
fn a_notification_is_never_answered() {
    let answers = exchange(
        &mut owned(),
        &[
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            request(7, "ping", json!({})),
        ],
        &[],
    );
    assert_eq!(answers.len(), 1, "one answer for one request: {answers:?}");
    assert_eq!(answers[0]["id"], json!(7));
}

#[test]
fn a_call_takes_the_allow_paths_the_client_states() {
    let mut backend = owned();
    let directory = std::env::temp_dir().join(format!("cadio-mcp-allow-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a folder");
    let wanted = directory.join("from-mcp.cadio");
    let answers = exchange(
        &mut backend,
        &[call_tool(
            1,
            "doc.save",
            json!({
                "path": wanted.display().to_string(),
                "allow_paths": [directory.display().to_string()],
            }),
        )],
        // The bridge's own policy allows something else entirely; the call's policy wins.
        &[PathBuf::from("/tmp/cadio-mcp-not-this")],
    );
    assert_eq!(answers[0]["result"]["isError"], json!(false), "{answers:?}");
    assert!(
        wanted.exists(),
        "the file was written where the call allowed"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_bridge_with_no_window_names_the_socket_it_looked_for() {
    let empty = std::env::temp_dir().join(format!("cadio-mcp-empty-{}", std::process::id()));
    std::fs::create_dir_all(&empty).expect("a folder");
    let error = match Backend::live_in(&empty) {
        Ok(_) => panic!("nothing is listening"),
        Err(error) => error,
    };
    assert!(
        error.contains("no Cadio window is listening"),
        "the sentence says what is missing: {error}"
    );
    assert!(
        error.contains(&empty.join("agent.sock").display().to_string()),
        "and names the socket: {error}"
    );
    let _ = std::fs::remove_dir_all(&empty);
}

/// Every registry id is callable through the bridge: a refusal is a value, and no id is a protocol
/// error. This is the other direction of "the tools are the registry" — the list proves the names,
/// this proves each name answers.
#[test]
fn every_registry_id_answers_as_a_tool() {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut messages = vec![request(1, "initialize", json!({}))];
    for (index, command) in registry.commands().iter().enumerate() {
        messages.push(call_tool(100 + index as u32, command.id, json!({})));
    }
    let answers = exchange(&mut owned(), &messages, &[]);
    assert_eq!(answers.len(), messages.len(), "one answer per call");
    let mut protocol_errors = Vec::new();
    for (command, answer) in registry.commands().iter().zip(answers.iter().skip(1)) {
        if answer.get("error").is_some() {
            protocol_errors.push(format!("{}: {}", command.id, answer["error"]));
            continue;
        }
        let result = &answer["result"];
        assert!(
            result["content"].is_array(),
            "{} answers content: {result}",
            command.id
        );
    }
    assert!(
        protocol_errors.is_empty(),
        "every registry id is a tool: {protocol_errors:?}"
    );
}

/// The kernel's own sentence reaches the client, not a paraphrase of it: a wall thicker than the body
/// is refused by the kernel, and the bridge carries that text through.
#[test]
fn a_kernel_refusal_reaches_the_client_in_its_own_words() {
    let mut backend = owned();
    let answers = exchange(
        &mut backend,
        &[
            call_tool(
                1,
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            ),
            call_tool(2, "doc.shell", json!({ "id": "f1", "wall": 6.0 })),
        ],
        &[],
    );
    assert_eq!(answers[0]["result"]["isError"], json!(false), "{answers:?}");
    let refused = &answers[1]["result"];
    assert_eq!(refused["isError"], json!(true), "{refused}");
    let text = refused["content"][0]["text"]
        .as_str()
        .expect("a text block");
    assert!(
        text.contains("thicker than the body"),
        "the kernel's own sentence, not a paraphrase: {text}"
    );
}

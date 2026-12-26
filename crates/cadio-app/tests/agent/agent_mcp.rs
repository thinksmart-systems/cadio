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
fn raw_tools_narrows_allow_paths_and_rejects_out_of_bounds_widening() {
    let mut backend = owned();
    let root = std::env::temp_dir().join(format!("cadio-mcp-allow-{}", std::process::id()));
    let sub = root.join("sub");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&sub).expect("a folder");
    let narrowed_file = sub.join("from-mcp.cadio");
    let escaped_file = root.join("outside-sub.cadio");

    // 1. Out-of-bounds widening to `/etc` or `/` is deterministically refused.
    let refused = exchange(
        &mut backend,
        &[
            call_tool(
                1,
                "doc.save",
                json!({
                    "path": "/etc/cadio-raw-escape.cadio",
                    "allow_paths": ["/etc"],
                }),
            ),
            call_tool(
                2,
                "doc.save",
                json!({
                    "path": escaped_file.display().to_string(),
                    "allow_paths": ["/"],
                }),
            ),
        ],
        std::slice::from_ref(&sub),
    );
    for (idx, answer) in refused.iter().enumerate() {
        assert_eq!(
            answer["result"]["isError"],
            json!(true),
            "call {idx}: {answer:?}"
        );
        assert_eq!(
            answer["result"]["structuredContent"]["kind"],
            json!("path_refused"),
            "call {idx}: {answer:?}"
        );
    }
    assert!(!escaped_file.exists(), "escaped file must not be written");

    // 2. Narrowing to a subdirectory inside the server ceiling succeeds.
    let allowed = exchange(
        &mut backend,
        &[call_tool(
            3,
            "doc.save",
            json!({
                "path": narrowed_file.display().to_string(),
                "allow_paths": [sub.display().to_string()],
            }),
        )],
        std::slice::from_ref(&root),
    );
    assert_eq!(allowed[0]["result"]["isError"], json!(false), "{allowed:?}");
    assert!(
        narrowed_file.exists(),
        "narrowed allow_paths inside ceiling must succeed"
    );
    let _ = std::fs::remove_dir_all(&root);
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

/// Send messages to compact MCP facade mode, returning parsed JSON-RPC answers.
fn exchange_compact(backend: &mut Backend, messages: &[Value], allow: &[PathBuf]) -> Vec<Value> {
    let mut input = String::new();
    for message in messages {
        input.push_str(&serde_json::to_string(message).expect("a message"));
        input.push('\n');
    }
    let mut output = Vec::new();
    mcp::serve_with_mode(
        Cursor::new(input.into_bytes()),
        &mut output,
        backend,
        allow,
        mcp::McpMode::Compact,
    )
    .expect("compact loop runs");
    String::from_utf8(output)
        .expect("answers are UTF-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("an answer is JSON"))
        .collect()
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "cadio-compact-mcp-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn compact_tools_list_stays_within_8000_bytes_and_raw_tools_matches_registry_1to1() {
    let registry = Registry::new(cadio_app::session::builtin());
    let answers = exchange_compact(
        &mut owned(),
        &[
            request(1, "initialize", json!({ "protocolVersion": "2025-03-26" })),
            request(2, "tools/list", json!({})),
            call_tool(3, "cmd_catalog", json!({})),
            call_tool(
                4,
                "cmd_catalog",
                json!({ "ids": ["doc.create_body", "doc.export_step"] }),
            ),
        ],
        &[],
    );

    let list_result = &answers[1]["result"];
    let bytes = serde_json::to_string(list_result)
        .expect("serialize tools/list")
        .len();
    assert!(
        bytes <= 8_000,
        "compact tools/list exceeded 8,000-byte budget: {bytes} bytes"
    );
    let names: Vec<&str> = list_result["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| t["name"].as_str().expect("tool name"))
        .collect();
    assert_eq!(
        names,
        vec!["cmd_catalog", "cmd_exec", "cadio_eval", "cadio_inspect"]
    );

    let overview: Value = serde_json::from_str(
        answers[2]["result"]["content"][0]["text"]
            .as_str()
            .expect("overview text"),
    )
    .expect("overview JSON");
    assert_eq!(overview["total"], json!(registry.commands().len()));

    let lookup: Value = serde_json::from_str(
        answers[3]["result"]["content"][0]["text"]
            .as_str()
            .expect("lookup text"),
    )
    .expect("lookup JSON");
    let descriptors = lookup["descriptors"].as_array().expect("descriptors");
    assert_eq!(descriptors.len(), 2);
    let create_cmd = registry.get("doc.create_body").expect("doc.create_body");
    assert_eq!(descriptors[0]["params_schema"], create_cmd.params_schema());
    assert_eq!(descriptors[0]["result_schema"], create_cmd.result_schema());
}

#[test]
fn cadio_eval_fused_build_export_and_inline_png_succeeds_in_one_turn() {
    let dir = temp_test_dir("fused");
    let step_path = dir.join("part.step");
    let png_path = dir.join("preview.png");

    let answers = exchange_compact(
        &mut owned(),
        &[call_tool(
            1,
            "cadio_eval",
            json!({
                "steps": [
                    {
                        "id": "doc.create_body",
                        "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                    }
                ],
                "out": [
                    step_path.display().to_string(),
                    png_path.display().to_string()
                ],
                "size": 128
            }),
        )],
        std::slice::from_ref(&dir),
    );

    let result = &answers[0]["result"];
    assert_eq!(result["isError"], json!(false), "{result}");
    let content = result["content"].as_array().expect("content blocks");
    let payload: Value =
        serde_json::from_str(content[0]["text"].as_str().expect("text")).expect("payload JSON");
    assert_eq!(payload["ok"], json!(true), "{payload}");
    assert_eq!(payload["revision"], json!(1));
    assert!(step_path.exists(), "STEP file was written");
    assert!(png_path.exists(), "PNG file was written");
    let png_on_disk = std::fs::read(&png_path).expect("read png");
    assert!(
        png_on_disk.starts_with(b"\x89PNG\r\n\x1a\n"),
        "disk file is a valid PNG"
    );

    let img_block = content
        .iter()
        .find(|b| b["type"] == json!("image"))
        .expect("inline image block");
    assert_eq!(img_block["mimeType"], json!("image/png"));
    assert!(!img_block["data"].as_str().unwrap_or_default().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_eval_refuses_out_of_scope_path_before_any_mutation() {
    let dir = temp_test_dir("path-refused");
    let forbidden = "/etc/cadio-compact-mcp-must-not-exist.step";
    let mut backend = owned();

    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [
                        {
                            "id": "doc.create_body",
                            "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                        }
                    ],
                    "out": [forbidden]
                }),
            ),
            call_tool(2, "cadio_inspect", json!({ "mode": "full" })),
        ],
        std::slice::from_ref(&dir),
    );

    let eval_payload: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("eval text"),
    )
    .expect("eval JSON");
    assert_eq!(eval_payload["ok"], json!(false));
    assert_eq!(eval_payload["refusal"]["kind"], json!("path_refused"));
    assert!(!std::path::Path::new(forbidden).exists());

    let inspect_payload: Value = serde_json::from_str(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("inspect text"),
    )
    .expect("inspect JSON");
    assert_eq!(
        inspect_payload["revision"],
        json!(0),
        "out-of-scope path must refuse before mutating document"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_eval_rolls_back_mid_batch_kernel_refusal_and_stale_revision_with_zero_writes() {
    let dir = temp_test_dir("rollback");
    let step_a = dir.join("should-not-write-kernel.step");
    let step_b = dir.join("should-not-write-stale.step");
    let mut backend = owned();

    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [
                        {
                            "id": "doc.create_body",
                            "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                        },
                        {
                            "id": "doc.shell",
                            "params": { "id": "f1", "wall": 6.0 }
                        }
                    ],
                    "out": [step_a.display().to_string()]
                }),
            ),
            call_tool(
                2,
                "cadio_eval",
                json!({
                    "if_revision": 99,
                    "steps": [
                        {
                            "id": "doc.create_body",
                            "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                        }
                    ],
                    "out": [step_b.display().to_string()]
                }),
            ),
            call_tool(3, "cadio_inspect", json!({ "mode": "full" })),
        ],
        std::slice::from_ref(&dir),
    );

    let kernel_refusal: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("kernel refusal text"),
    )
    .expect("kernel refusal JSON");
    assert_eq!(kernel_refusal["ok"], json!(false));
    assert_eq!(kernel_refusal["failed_step"], json!(1));
    assert!(!step_a.exists(), "mid-batch refusal must write zero files");

    let stale_refusal: Value = serde_json::from_str(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("stale refusal text"),
    )
    .expect("stale refusal JSON");
    assert_eq!(stale_refusal["ok"], json!(false));
    assert_eq!(stale_refusal["refusal"]["kind"], json!("stale_revision"));
    assert!(!step_b.exists(), "stale revision must write zero files");

    let inspect: Value = serde_json::from_str(
        answers[2]["result"]["content"][0]["text"]
            .as_str()
            .expect("inspect text"),
    )
    .expect("inspect JSON");
    assert_eq!(
        inspect["bodies"],
        json!([]),
        "document rolled back cleanly to zero bodies: {inspect}"
    );
    assert_eq!(inspect["report"]["bodies"], json!(0));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_inspect_reports_delta_and_sync_staleness_and_clears_after_reexport() {
    let dir = temp_test_dir("staleness");
    let step_path = dir.join("part.step");
    let step_str = step_path.display().to_string();
    let mut backend = owned();

    let answers = exchange_compact(
        &mut backend,
        &[
            // 1. Build body f1 and export part.step at rev 1.
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [
                        {
                            "id": "doc.create_body",
                            "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                        }
                    ],
                    "out": [step_str]
                }),
            ),
            // 2. Mutate document to rev 2 by adding a second body f2.
            call_tool(
                2,
                "cmd_exec",
                json!({
                    "id": "doc.create_body",
                    "params": { "width": 8.0, "height": 8.0, "below": 4.0, "above": 4.0 },
                    "observe_mode": "none"
                }),
            ),
            // 3. Inspect delta -> f1 is unchanged (collapsed), f2 is changed, part.step is stale.
            call_tool(3, "cadio_inspect", json!({})),
            // 4. Re-export part.step at rev 2.
            call_tool(
                4,
                "cmd_exec",
                json!({
                    "id": "doc.export_step",
                    "params": { "path": step_path.display().to_string() },
                    "observe_mode": "none"
                }),
            ),
            // 5. Inspect again -> sync staleness is cleared.
            call_tool(5, "cadio_inspect", json!({})),
        ],
        std::slice::from_ref(&dir),
    );

    let stale_inspect: Value = serde_json::from_str(
        answers[2]["result"]["content"][0]["text"]
            .as_str()
            .expect("stale inspect text"),
    )
    .expect("stale inspect JSON");
    assert_eq!(stale_inspect["revision"], json!(2));
    assert_eq!(stale_inspect["unchanged_count"], json!(1));
    assert_eq!(
        stale_inspect["changed_bodies"]
            .as_array()
            .expect("changed_bodies")
            .len(),
        1
    );
    let sync_before = stale_inspect["sync"].as_array().expect("sync array");
    assert_eq!(sync_before.len(), 1, "{stale_inspect}");
    let marker = sync_before[0].as_str().expect("marker str");
    assert!(
        marker.contains("part.step") && marker.contains("rev1") && marker.contains("rev2"),
        "marker should name artifact and both revisions: {marker}"
    );

    let fresh_inspect: Value = serde_json::from_str(
        answers[4]["result"]["content"][0]["text"]
            .as_str()
            .expect("fresh inspect text"),
    )
    .expect("fresh inspect JSON");
    assert_eq!(
        fresh_inspect["sync"],
        json!([]),
        "re-exporting at rev 2 must clear staleness: {fresh_inspect}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_eval_dsl_preserves_record_identities_and_references() {
    let dsl = r#"
pub fn plate() -> Part {
    Part::new("p")
        .box_("b", 20.0, 10.0, 5.0, 5.0)
        .cut_hole("h", "b", 3.0)
}
"#;
    let answers = exchange_compact(
        &mut owned(),
        &[call_tool(1, "cadio_eval", json!({ "dsl": dsl }))],
        &[],
    );
    let payload: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("dsl text"),
    )
    .expect("dsl JSON");
    assert_eq!(payload["ok"], json!(true), "{payload}");
    assert!(
        payload["revision"].as_u64().expect("revision") > 0,
        "DSL eval must advance revision monotonically rather than resetting to 0: {payload}"
    );
    let vol = payload["observation"]["report"]["volume"]
        .as_f64()
        .expect("volume");
    let expected = 2000.0 - std::f64::consts::PI * 9.0 * 10.0;
    assert!(
        (vol - expected).abs() < 1e-2,
        "expected bored plate volume ~{expected}, got {vol}"
    );
}

#[test]
fn cadio_eval_refuses_failing_dsl_rule_in_strict_mode_before_mutation() {
    let dir = temp_test_dir("rule-fail");
    let step_path = dir.join("should-not-write.step");
    let dsl = r#"
pub fn oversized() -> Part {
    Part::new("p")
        .box_("b", 20.0, 10.0, 5.0, 5.0)
        .rule(Rule::envelope(mm(10.0), mm(200.0), mm(50.0)))
}
"#;
    let mut backend = owned();
    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "dsl": dsl,
                    "strict": true,
                    "out": [step_path.display().to_string()]
                }),
            ),
            call_tool(2, "cadio_inspect", json!({ "mode": "full" })),
        ],
        std::slice::from_ref(&dir),
    );
    let eval_payload: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("eval text"),
    )
    .expect("eval JSON");
    assert_eq!(eval_payload["ok"], json!(false), "{eval_payload}");
    assert_eq!(eval_payload["refusal"]["kind"], json!("rule_failed"));
    assert!(!step_path.exists(), "failing rule must write zero files");

    let inspect: Value = serde_json::from_str(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("inspect text"),
    )
    .expect("inspect JSON");
    assert_eq!(inspect["revision"], json!(0));
    assert_eq!(inspect["bodies"], json!([]));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_eval_preserves_existing_file_when_later_promotion_fails() {
    let dir = temp_test_dir("promote-backup");
    let existing_step = dir.join("existing.step");
    std::fs::write(&existing_step, b"ORIGINAL-STEP-SENTINEL").expect("write sentinel");
    // A directory at the second destination causes staging to succeed and promotion rename to fail.
    let blocking_dir = dir.join("blocked.stl");
    std::fs::create_dir_all(&blocking_dir).expect("create blocking dir");
    let mut backend = owned();

    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [
                        {
                            "id": "doc.create_body",
                            "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                        }
                    ],
                    "out": [
                        existing_step.display().to_string(),
                        blocking_dir.display().to_string()
                    ]
                }),
            ),
            call_tool(2, "cadio_inspect", json!({ "mode": "full" })),
        ],
        std::slice::from_ref(&dir),
    );

    let eval_payload: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("eval text"),
    )
    .expect("eval JSON");
    assert_eq!(eval_payload["ok"], json!(false), "{eval_payload}");
    assert_eq!(
        std::fs::read(&existing_step).expect("sentinel still present"),
        b"ORIGINAL-STEP-SENTINEL",
        "pre-existing destination must be restored intact when a later promotion fails"
    );
    let inspect: Value = serde_json::from_str(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("inspect text"),
    )
    .expect("inspect JSON");
    assert_eq!(inspect["bodies"], json!([]));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_eval_rolls_back_geometry_and_staged_files_when_second_output_fails() {
    let dir = temp_test_dir("stage-rollback");
    let first_step = dir.join("first.step");
    let missing_stl = dir.join("no-such-subdir").join("second.stl");
    let mut backend = owned();

    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [
                        {
                            "id": "doc.create_body",
                            "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }
                        }
                    ],
                    "out": [
                        first_step.display().to_string(),
                        missing_stl.display().to_string()
                    ]
                }),
            ),
            call_tool(2, "cadio_inspect", json!({ "mode": "full" })),
        ],
        std::slice::from_ref(&dir),
    );

    let eval_payload: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("eval text"),
    )
    .expect("eval JSON");
    assert_eq!(eval_payload["ok"], json!(false), "{eval_payload}");
    assert!(
        !first_step.exists(),
        "earlier output must not be left behind"
    );
    assert!(!missing_stl.exists());
    // Ensure no `.cadio-stage-*` temp files remain in `dir`.
    let leftover: Vec<_> = std::fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .collect();
    assert!(leftover.is_empty(), "leftover staged files: {leftover:?}");

    let inspect: Value = serde_json::from_str(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("inspect text"),
    )
    .expect("inspect JSON");
    assert_eq!(
        inspect["bodies"],
        json!([]),
        "geometry must be rolled back when fused export fails: {inspect}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cadio_inspect_detects_in_place_geometry_edit_and_supports_part_drill_down() {
    let mut backend = owned();
    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cmd_exec",
                json!({
                    "id": "doc.create_body",
                    "params": { "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 },
                    "observe_mode": "none"
                }),
            ),
            // Baseline observation of f1 (volume = 2000).
            call_tool(2, "cadio_inspect", json!({})),
            // In-place geometry edit on f1 (cut through-hole).
            call_tool(
                3,
                "cmd_exec",
                json!({
                    "id": "doc.cut_hole",
                    "params": { "id": "f1", "radius": 3.0 },
                    "observe_mode": "none"
                }),
            ),
            // Delta inspection MUST report f1 in `changed_bodies` (not unchanged).
            call_tool(4, "cadio_inspect", json!({})),
            // Part drill-down by `id` must return exact feature metrics without invalid_params.
            call_tool(5, "cadio_inspect", json!({ "id": "f1" })),
        ],
        &[],
    );

    let delta: Value = serde_json::from_str(
        answers[3]["result"]["content"][0]["text"]
            .as_str()
            .expect("delta text"),
    )
    .expect("delta JSON");
    assert_eq!(delta["unchanged_count"], json!(0), "{delta}");
    let changed = delta["changed_bodies"].as_array().expect("changed_bodies");
    assert_eq!(changed.len(), 1, "{delta}");
    assert_eq!(changed[0]["id"], json!("f1"));
    assert!(
        changed[0]["volume"].as_f64().expect("volume") < 1900.0,
        "hole cut reduced f1 volume: {changed:?}"
    );

    let drill: Value = serde_json::from_str(
        answers[4]["result"]["content"][0]["text"]
            .as_str()
            .expect("drill text"),
    )
    .expect("drill JSON");
    assert_eq!(drill["part"]["id"], json!("f1"), "{drill}");
    assert!(drill["part"]["faces"].as_u64().is_some(), "{drill}");
    assert!(drill["part"]["volume"].as_f64().is_some(), "{drill}");
}

#[test]
fn cadio_eval_rejects_nested_plan_and_indirect_dispatch_before_mutation() {
    let mut backend = owned();
    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [
                        {
                            "id": "plan.run",
                            "params": {
                                "steps": [
                                    { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } }
                                ]
                            }
                        }
                    ]
                }),
            ),
            call_tool(
                2,
                "cadio_eval",
                json!({
                    "steps": [
                        { "id": "ui.palette_run", "params": { "command": "doc.undo" } }
                    ]
                }),
            ),
            call_tool(
                3,
                "cadio_eval",
                json!({
                    "steps": [
                        { "id": "system.press", "params": { "name": "undo" } }
                    ]
                }),
            ),
            call_tool(
                4,
                "cadio_eval",
                json!({
                    "steps": [
                        { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } },
                        { "id": "agent.close", "params": {} }
                    ]
                }),
            ),
            call_tool(
                5,
                "cadio_eval",
                json!({
                    "steps": [
                        { "id": "doc.cancel_body", "params": {} }
                    ]
                }),
            ),
            call_tool(
                6,
                "cadio_eval",
                json!({
                    "steps": [
                        { "id": "doc.begin_body", "params": {} }
                    ]
                }),
            ),
            call_tool(7, "cadio_inspect", json!({})),
        ],
        &[],
    );

    for idx in 0..6 {
        let eval_resp: Value = serde_json::from_str(
            answers[idx]["result"]["content"][0]["text"]
                .as_str()
                .expect("eval text"),
        )
        .expect("eval JSON");
        assert_eq!(eval_resp["ok"], json!(false), "{eval_resp}");
        assert_eq!(eval_resp["refusal"]["kind"], json!("invalid_params"));
        assert_eq!(eval_resp["revision"], json!(0));
    }

    let inspect_resp: Value = serde_json::from_str(
        answers[6]["result"]["content"][0]["text"]
            .as_str()
            .expect("inspect text"),
    )
    .expect("inspect JSON");
    assert_eq!(inspect_resp["revision"], json!(0), "{inspect_resp}");
}

#[test]
fn cadio_eval_and_plan_run_enforce_allow_paths_ceiling_and_preserve_outer_journal() {
    let mut backend = owned();
    let root = std::env::temp_dir().join(format!("cadio-mcp-ceiling-{}", std::process::id()));
    let sub = root.join("sub");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&sub).expect("sub dir");
    let ok_step = sub.join("ok.step");

    // 1. `cadio_eval` rejects widening to `/etc` or `/` before mutating document or disk.
    // 2. `cmd_exec("plan.run")` rejects widening `plan.allow_paths` to `/etc` or `/`.
    // 3. `cadio_eval` allows narrowing to `sub` inside `root`.
    // 4. `cmd_exec("plan.run")` preserves outer `agent.journal` entries.
    let answers = exchange_compact(
        &mut backend,
        &[
            call_tool(
                1,
                "cadio_eval",
                json!({
                    "steps": [{ "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } }],
                    "out": ["/etc/cadio-eval-escape.step"],
                    "allow_paths": ["/etc"],
                }),
            ),
            call_tool(
                2,
                "cadio_eval",
                json!({
                    "steps": [{ "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } }],
                    "allow_paths": ["/"],
                }),
            ),
            call_tool(
                3,
                "cmd_exec",
                json!({
                    "id": "plan.run",
                    "params": {
                        "steps": [{ "id": "doc.save", "params": { "path": "/etc/cadio-plan-escape.cadio" } }],
                        "allow_paths": ["/etc"],
                    }
                }),
            ),
            call_tool(
                4,
                "cmd_exec",
                json!({
                    "id": "plan.run",
                    "params": {
                        "steps": [{ "id": "doc.save", "params": { "path": "/etc/cadio-plan-root.cadio" } }],
                        "allow_paths": ["/"],
                    }
                }),
            ),
            call_tool(
                5,
                "cadio_eval",
                json!({
                    "steps": [{ "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } }],
                    "out": [ok_step.display().to_string()],
                    "allow_paths": [sub.display().to_string()],
                }),
            ),
            call_tool(
                6,
                "cmd_exec",
                json!({
                    "id": "plan.run",
                    "params": {
                        "steps": [{ "id": "agent.journal", "params": {} }],
                    }
                }),
            ),
        ],
        std::slice::from_ref(&root),
    );

    for idx in 0..4 {
        let resp: Value = serde_json::from_str(
            answers[idx]["result"]["content"][0]["text"]
                .as_str()
                .expect("text"),
        )
        .expect("json");
        assert_eq!(resp["ok"], json!(false), "call {idx}: {resp}");
        assert_eq!(
            resp["refusal"]["kind"],
            json!("path_refused"),
            "call {idx}: {resp}"
        );
    }

    let ok_resp: Value = serde_json::from_str(
        answers[4]["result"]["content"][0]["text"]
            .as_str()
            .expect("ok eval text"),
    )
    .expect("ok eval json");
    assert_eq!(ok_resp["ok"], json!(true), "{ok_resp}");
    assert!(ok_step.exists(), "narrowed cadio_eval export must succeed");

    let journal_plan: Value = serde_json::from_str(
        answers[5]["result"]["content"][0]["text"]
            .as_str()
            .expect("plan journal text"),
    )
    .expect("plan journal json");
    assert_eq!(journal_plan["ok"], json!(true), "{journal_plan}");
    let entries = journal_plan["results"][0]["result"]["steps"][0]["result"]["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("missing outer journal entries inside plan.run: {journal_plan}"));
    assert!(
        !entries.is_empty(),
        "plan.run must preserve outer agent.journal entries: {journal_plan}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn relative_server_ceiling_normalizes_for_generated_plans_while_rejecting_relative_client_scope() {
    let mut backend = owned();
    let answers = exchange_compact(
        &mut backend,
        &[
            // Multi-step `cmd_exec` generates an internal `plan.run` carrying the server ceiling.
            call_tool(
                1,
                "cmd_exec",
                json!({
                    "steps": [
                        { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } },
                        { "id": "observe.document", "params": {} }
                    ]
                }),
            ),
            // `cadio_eval` without client `allow_paths` inherits the normalized server ceiling.
            call_tool(
                2,
                "cadio_eval",
                json!({
                    "steps": [
                        { "id": "doc.create_body", "params": { "width": 5.0, "height": 5.0, "below": 2.0, "above": 2.0 } }
                    ]
                }),
            ),
            // Explicit relative client `allow_paths` is still rejected fail-closed.
            call_tool(
                3,
                "cadio_eval",
                json!({
                    "steps": [{ "id": "observe.document", "params": {} }],
                    "allow_paths": ["."],
                }),
            ),
        ],
        &[PathBuf::from(".")],
    );

    let batch_resp: Value = serde_json::from_str(
        answers[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("batch text"),
    )
    .expect("batch json");
    assert_eq!(batch_resp["ok"], json!(true), "{batch_resp}");

    let eval_ok: Value = serde_json::from_str(
        answers[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("eval ok text"),
    )
    .expect("eval ok json");
    assert_eq!(eval_ok["ok"], json!(true), "{eval_ok}");

    let eval_rel: Value = serde_json::from_str(
        answers[2]["result"]["content"][0]["text"]
            .as_str()
            .expect("eval rel text"),
    )
    .expect("eval rel json");
    assert_eq!(eval_rel["ok"], json!(false), "{eval_rel}");
    assert_eq!(eval_rel["refusal"]["kind"], json!("path_refused"));
}

#[test]
fn view_capture_strips_base64_from_text_and_structured_content() {
    // 1. `--raw-tools`: base64 appears exactly once (image block only); text is compact JSON
    //    and structuredContent carries only metadata (`width`, `height`, `mime_type`, `sha256`, `bytes`).
    let mut raw_backend = owned();
    let raw_answers = exchange(
        &mut raw_backend,
        &[
            call_tool(
                1,
                "doc.create_body",
                json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            ),
            call_tool(
                2,
                "view.capture",
                json!({ "width": 64, "height": 64, "backend": "software" }),
            ),
        ],
        &[],
    );
    let raw_result = &raw_answers[1]["result"];
    assert_eq!(raw_result["isError"], json!(false), "{raw_result}");
    let raw_content = raw_result["content"].as_array().expect("raw content");
    let raw_img = raw_content
        .iter()
        .find(|b| b["type"] == json!("image"))
        .expect("raw image block");
    let raw_b64 = raw_img["data"].as_str().expect("raw base64");
    assert_eq!(raw_img["mimeType"], json!("image/png"));
    assert!(!raw_b64.is_empty());

    let raw_text = raw_content
        .iter()
        .find(|b| b["type"] == json!("text"))
        .and_then(|b| b["text"].as_str())
        .expect("raw text block");
    assert!(
        !raw_text.contains('\n'),
        "raw text JSON must be compact: {raw_text}"
    );
    assert!(
        !raw_text.contains(raw_b64),
        "raw text must not duplicate base64"
    );
    let raw_meta: Value = serde_json::from_str(raw_text).expect("raw meta json");
    let raw_structured = &raw_result["structuredContent"];
    assert_eq!(&raw_meta, raw_structured);
    assert_eq!(raw_structured["width"], json!(64));
    assert_eq!(raw_structured["height"], json!(64));
    assert_eq!(raw_structured["mime_type"], json!("image/png"));
    assert!(raw_structured["bytes"].as_u64().unwrap_or(0) > 0);
    assert_eq!(
        raw_structured["sha256"].as_str().map(str::len),
        Some(64),
        "sha256 must be 64-char hex: {raw_structured}"
    );
    assert!(raw_structured.get("data").is_none());
    let raw_wire = serde_json::to_string(&raw_answers[1]).expect("wire");
    assert_eq!(
        raw_wire.matches(raw_b64).count(),
        1,
        "base64 must appear at most once in --raw-tools reply"
    );

    // 2. Compact `cmd_exec` (single-step and multi-step batch): hoists `view.capture` into an
    //    MCP `image` block and strips raw base64 from the JSON text block.
    let mut compact_backend = owned();
    let compact_answers = exchange_compact(
        &mut compact_backend,
        &[
            call_tool(
                1,
                "cmd_exec",
                json!({
                    "id": "view.capture",
                    "params": { "width": 64, "height": 64, "backend": "software" },
                }),
            ),
            call_tool(
                2,
                "cmd_exec",
                json!({
                    "steps": [
                        { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } },
                        { "id": "view.capture", "params": { "width": 64, "height": 64, "backend": "software" } },
                    ],
                }),
            ),
        ],
        &[],
    );

    for (idx, step_idx) in [(0usize, 0usize), (1usize, 1usize)] {
        let result = &compact_answers[idx]["result"];
        assert_eq!(result["isError"], json!(false), "call {idx}: {result}");
        let content = result["content"].as_array().expect("compact content");
        let img = content
            .iter()
            .find(|b| b["type"] == json!("image"))
            .expect("hoisted image block");
        let b64 = img["data"].as_str().expect("hoisted base64");
        assert_eq!(img["mimeType"], json!("image/png"));
        assert!(!b64.is_empty());

        let text = content
            .iter()
            .find(|b| b["type"] == json!("text"))
            .and_then(|b| b["text"].as_str())
            .expect("compact text block");
        assert!(
            !text.contains(b64),
            "cmd_exec text block must not contain base64"
        );
        let parsed: Value = serde_json::from_str(text).expect("compact text json");
        let cap_meta = &parsed["results"][step_idx]["result"];
        assert_eq!(cap_meta["width"], json!(64));
        assert_eq!(cap_meta["height"], json!(64));
        assert_eq!(cap_meta["mime_type"], json!("image/png"));
        assert!(cap_meta["bytes"].as_u64().unwrap_or(0) > 0);
        assert_eq!(cap_meta["sha256"].as_str().map(str::len), Some(64));
        assert!(cap_meta.get("data").is_none());

        let wire = serde_json::to_string(&compact_answers[idx]).expect("wire");
        assert_eq!(
            wire.matches(b64).count(),
            1,
            "base64 must appear exactly once in cmd_exec reply"
        );
    }
}

#[test]
fn raw_tools_plan_run_preserves_and_propagates_allow_paths_while_refusing_widening() {
    let mut backend = owned();
    let root = std::env::temp_dir().join(format!("cadio-mcp-raw-plan-{}", std::process::id()));
    let sub = root.join("sub");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&sub).expect("mkdir sub");

    let explicit_save = sub.join("explicit.cadio");
    let inherited_save = root.join("inherited.cadio");

    let answers = exchange(
        &mut backend,
        &[
            // 1. Explicit narrowed allow_paths on raw-tools plan.run must NOT be stripped.
            call_tool(
                1,
                "plan.run",
                json!({
                    "steps": [{
                        "id": "doc.save",
                        "params": { "path": explicit_save.display().to_string() }
                    }],
                    "allow_paths": [sub.display().to_string()],
                }),
            ),
            // 2. Omitted allow_paths on raw-tools plan.run inherits the server ceiling.
            call_tool(
                2,
                "plan.run",
                json!({
                    "steps": [{
                        "id": "doc.save",
                        "params": { "path": inherited_save.display().to_string() }
                    }],
                }),
            ),
            // 3. Widening allow_paths outside the server ceiling still fails closed.
            call_tool(
                3,
                "plan.run",
                json!({
                    "steps": [{
                        "id": "doc.save",
                        "params": { "path": "/etc/cadio-raw-plan-escape.cadio" }
                    }],
                    "allow_paths": ["/etc"],
                }),
            ),
        ],
        std::slice::from_ref(&root),
    );

    assert_eq!(
        answers[0]["result"]["isError"],
        json!(false),
        "{:?}",
        answers[0]
    );
    assert!(
        explicit_save.exists(),
        "explicit narrowed raw-tools plan.run save must succeed"
    );
    assert_eq!(
        answers[1]["result"]["isError"],
        json!(false),
        "{:?}",
        answers[1]
    );
    assert!(
        inherited_save.exists(),
        "inherited raw-tools plan.run save must succeed"
    );
    assert_eq!(
        answers[2]["result"]["isError"],
        json!(true),
        "{:?}",
        answers[2]
    );
    assert_eq!(
        answers[2]["result"]["structuredContent"]["kind"],
        json!("path_refused")
    );

    let _ = std::fs::remove_dir_all(&root);
}

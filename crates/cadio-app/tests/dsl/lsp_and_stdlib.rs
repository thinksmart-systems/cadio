//! Integration tests for `cadio lsp` (in-memory JSON-RPC + spawned `cadio lsp` child process)
//! and live evaluation of `cadio_design::stdlib` mechanical parts inside the DSL workbench.

use std::io::{BufReader, Cursor};
use std::process::{Command, Stdio};

use cadio_app::Shell;
use cadio_app::lsp::{LspServer, read_lsp_message, serve, write_lsp_message};
use cadio_design::stdlib::{
    ball_bearing, hex_bolt, snap_cantilever, socket_head_cap_screw, t_slot_extrusion, washer,
};
use cadio_design::{Placement, lift_document};
use cadio_kernel::mass;
use cadio_model::Unit;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    app_cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(
        gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(900.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(true, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(1.0);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), app_cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn call(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    visual.update(|window, cx| window.render_frame(cx));
    out
}

fn frame_messages(messages: &[Value]) -> Vec<u8> {
    let mut buf = Vec::new();
    for msg in messages {
        write_lsp_message(&mut buf, msg).expect("frame lsp message");
    }
    buf
}

fn read_all_lsp_messages(bytes: &[u8]) -> Vec<Value> {
    let mut reader = BufReader::new(Cursor::new(bytes));
    let mut out = Vec::new();
    while let Some(msg) = read_lsp_message(&mut reader).expect("read lsp message") {
        out.push(msg);
    }
    out
}

#[test]
fn lsp_in_memory_diagnostics_completions_hover_and_lifecycle() {
    let uri = "file:///tmp/enclosure.rs";
    let syntax_err =
        "use cadio_design::Part;\npub fn p() -> Part {\n    let x = ;\n    Part::new(\"p\")\n}\n";
    let eval_err = "use cadio_design::Part;\npub fn p() -> Part {\n    unknown_fn()\n}\n";
    let rule_err = r#"use cadio_design::{Part, Rule, mm};
pub fn plate() -> Part {
    Part::new("plate")
        .box_("b", 20.0, 20.0, 0.5, 0.5)
        .rule(Rule::MinWall(mm(4.0)))
}
"#;
    let valid_src = r#"use cadio_design::{Part, Placement, Rule, mm};
pub fn plate() -> Part {
    Part::new("plate")
        .box_("b", 20.0, 20.0, 2.5, 2.5)
        .rule(Rule::MinWall(mm(4.0)))
}
"#;
    let stdlib_prefix_src = "fn demo() { stdlib::";

    let requests = vec![
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "languageId": "rust", "version": 1, "text": syntax_err } }
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": eval_err }] }
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 3 }, "contentChanges": [{ "text": rule_err }] }
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 4 }, "contentChanges": [{ "text": valid_src }] }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 3, "character": 9 } }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 4, "character": 16 } }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 4, "character": 29 } }
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 5 }, "contentChanges": [{ "text": stdlib_prefix_src }] }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 0, "character": 20 } }
        }),
        json!({ "jsonrpc": "2.0", "id": 6, "method": "shutdown", "params": null }),
        json!({ "jsonrpc": "2.0", "method": "exit", "params": null }),
    ];

    let input = frame_messages(&requests);
    let mut output = Vec::new();
    let exit_code = serve(BufReader::new(Cursor::new(input)), &mut output).expect("serve lsp");
    assert_eq!(exit_code, 0);

    let messages = read_all_lsp_messages(&output);
    // initialize(1), didOpen, didChange(eval), didChange(rule), didChange(valid),
    // completion(2), hover(3), hover(4), didChange(stdlib_prefix), completion(5), shutdown(6)
    assert_eq!(
        messages.len(),
        11,
        "unexpected message count: {messages:#?}"
    );

    // 1. initialize
    assert_eq!(messages[0]["id"], json!(1));
    assert_eq!(
        messages[0]["result"]["serverInfo"]["name"],
        json!("cadio-lsp")
    );
    assert_eq!(
        messages[0]["result"]["capabilities"]["hoverProvider"],
        json!(true)
    );

    // 2. syntax error diagnostic
    assert_eq!(
        messages[1]["method"],
        json!("textDocument/publishDiagnostics")
    );
    let syn_diags = messages[1]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(syn_diags.len(), 1);
    assert_eq!(syn_diags[0]["severity"], json!(1));
    assert!(syn_diags[0]["range"]["start"]["line"].as_u64().unwrap() >= 2);

    // 3. eval error diagnostic on line 2 (0-based)
    let eval_diags = messages[2]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(eval_diags.len(), 1);
    assert_eq!(eval_diags[0]["range"]["start"]["line"], json!(2));
    assert_eq!(eval_diags[0]["range"]["start"]["character"], json!(4));

    // 4. rule error diagnostic for MinWall violation
    let rule_diags = messages[3]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(rule_diags.len(), 1, "{rule_diags:#?}");
    assert_eq!(rule_diags[0]["source"], json!("cadio-rule"));
    assert_eq!(rule_diags[0]["range"]["start"]["line"], json!(4));

    // 5. valid DSL clears diagnostics
    let valid_diags = messages[4]["params"]["diagnostics"].as_array().unwrap();
    assert!(
        valid_diags.is_empty(),
        "expected empty diagnostics: {valid_diags:#?}"
    );

    // 6. completion contains required symbols
    let items = messages[5]["result"]["items"].as_array().unwrap();
    let labels: Vec<&str> = items.iter().filter_map(|i| i["label"].as_str()).collect();
    for expected in [
        "Part",
        "Placement",
        "Rule",
        "rules!",
        "stdlib::hex_bolt",
        "stdlib::socket_head_cap_screw",
        "stdlib::washer",
        "stdlib::ball_bearing",
        "stdlib::t_slot_extrusion",
        "stdlib::snap_cantilever",
        "box_",
        "extrude_to_limit",
        "fillet_tritangent",
    ] {
        assert!(
            labels.contains(&expected),
            "missing completion `{expected}`"
        );
    }

    // 7. hover on Rule::MinWall and mm
    let hover_rule = messages[6]["result"]["contents"]["value"].as_str().unwrap();
    assert!(hover_rule.contains("MinWall") || hover_rule.contains("wall"));
    let hover_mm = messages[7]["result"]["contents"]["value"].as_str().unwrap();
    assert!(hover_mm.contains("millimetre"));

    // 8. completion after `stdlib::` returns stdlib component names
    let stdlib_items = messages[9]["result"]["items"].as_array().unwrap();
    let stdlib_labels: Vec<&str> = stdlib_items
        .iter()
        .filter_map(|i| i["label"].as_str())
        .collect();
    assert!(stdlib_labels.contains(&"hex_bolt"));
    assert!(stdlib_labels.contains(&"t_slot_extrusion"));

    // 9. shutdown
    assert_eq!(messages[10]["id"], json!(6));
    assert_eq!(messages[10]["result"], Value::Null);

    // Direct LspServer handler check: exit without shutdown sets code 1
    let mut abrupt = LspServer::new();
    abrupt.handle_message(&json!({ "jsonrpc": "2.0", "method": "exit" }));
    assert_eq!(abrupt.exit_code(), Some(1));
}

#[test]
fn lsp_spawned_child_process_speaks_content_length_stdio() {
    let bin = env!("CARGO_BIN_EXE_cadio");
    let mut child = Command::new(bin)
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn `cadio lsp`");

    let mut stdin = child.stdin.take().expect("child stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("child stdout"));

    // initialize
    write_lsp_message(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
    )
    .unwrap();
    let init_resp = read_lsp_message(&mut stdout)
        .unwrap()
        .expect("init response");
    assert_eq!(init_resp["id"], json!(1));
    assert_eq!(
        init_resp["result"]["serverInfo"]["name"],
        json!("cadio-lsp")
    );

    // initialized + didOpen with broken DSL
    let uri = "file:///tmp/spawn_test.rs";
    write_lsp_message(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
    )
    .unwrap();
    write_lsp_message(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": uri,
                    "languageId": "rust",
                    "version": 1,
                    "text": "use cadio_design::Part;\npub fn p() -> Part { nope() }\n"
                }
            }
        }),
    )
    .unwrap();
    let bad_diag = read_lsp_message(&mut stdout)
        .unwrap()
        .expect("publishDiagnostics");
    assert_eq!(bad_diag["method"], json!("textDocument/publishDiagnostics"));
    assert_eq!(
        bad_diag["params"]["diagnostics"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        bad_diag["params"]["diagnostics"][0]["range"]["start"]["line"],
        json!(1)
    );

    // didChange to valid DSL -> empty diagnostics
    write_lsp_message(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{
                    "text": "use cadio_design::Part;\npub fn p() -> Part { Part::new(\"p\").box_(\"b\", 12.0, 8.0, 2.0, 2.0) }\n"
                }]
            }
        }),
    )
    .unwrap();
    let ok_diag = read_lsp_message(&mut stdout)
        .unwrap()
        .expect("empty diagnostics");
    assert!(
        ok_diag["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // completion + hover
    write_lsp_message(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 1, "character": 0 } }
        }),
    )
    .unwrap();
    let comp_resp = read_lsp_message(&mut stdout).unwrap().expect("completion");
    assert!(
        comp_resp["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == json!("fillet_tritangent"))
    );

    write_lsp_message(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 1, "character": 22 } }
        }),
    )
    .unwrap();
    let hover_resp = read_lsp_message(&mut stdout).unwrap().expect("hover");
    assert!(
        hover_resp["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Part")
    );

    // shutdown + exit
    write_lsp_message(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 4, "method": "shutdown", "params": null }),
    )
    .unwrap();
    let shut_resp = read_lsp_message(&mut stdout).unwrap().expect("shutdown");
    assert_eq!(shut_resp["id"], json!(4));

    write_lsp_message(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "exit", "params": null }),
    )
    .unwrap();
    drop(stdin);

    let status = child.wait().expect("wait for cadio lsp");
    assert!(status.success(), "expected exit 0, got {status:?}");
}

#[gpui_kit::test]
fn stdlib_components_evaluate_live_in_dsl_workbench(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(app_cx);

    let parts = [
        hex_bolt("bolt", 6.0, 16.0, 4.0, Placement::origin()).unwrap(),
        socket_head_cap_screw("shcs", 10.0, 6.0, 6.0, 16.0, 5.0, Placement::origin()).unwrap(),
        washer("washer", 6.4, 12.0, 1.6, Placement::origin()).unwrap(),
        ball_bearing("bearing", 8.0, 22.0, 7.0, Placement::origin()).unwrap(),
        t_slot_extrusion("rail", 20.0, 60.0, Placement::origin()).unwrap(),
        snap_cantilever("snap", 14.0, 5.0, 1.6, 2.5, 1.4, Placement::origin()).unwrap(),
    ];

    for part in &parts {
        let expected_vol = mass::volume(&part.body().expect("part body builds"));
        let lifted = lift_document(&part.program(Unit::Millimetre));
        assert!(
            lifted.is_complete(),
            "{}: expected complete lift, got {:?}",
            part.name(),
            lifted.unlifted
        );

        let applied = call(
            &mut visual,
            &handle,
            "doc.apply_rust_dsl",
            json!({ "source": lifted.source }),
        )
        .unwrap_or_else(|e| panic!("{}: apply_rust_dsl failed: {e}", part.name()));
        assert!(applied["records"].as_u64().unwrap() >= 1);

        let report = call(&mut visual, &handle, "observe.report", json!({})).expect("report");
        assert!(report["bodies"].as_u64().unwrap() >= 1);
        let wb_vol = handle
            .update(&mut visual, |shell, _, _| {
                let last_body = shell
                    .session()
                    .features()
                    .iter()
                    .rev()
                    .find_map(|f| f.body.as_ref())
                    .expect("workbench built body");
                mass::volume(last_body)
            })
            .expect("read workbench volume");
        assert!(
            (wb_vol - expected_vol).abs() / expected_vol < 1e-3,
            "{}: workbench volume {wb_vol} vs expected {expected_vol}",
            part.name()
        );

        let observed = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("dsl");
        assert_eq!(observed["complete"], json!(true));
    }
}

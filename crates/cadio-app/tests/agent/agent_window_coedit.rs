//! Concurrent desktop UI + agent co-editing safety:
//! - Optimistic revision conflict refusal (`if_revision` mismatch preserves window edits)
//! - UI state synchronization after valid agent mutations (and dirty text buffer protection)
//! - Stop & async rebuild cancel safety
//! - Path policy / sandbox enforcement on the window channel
//! - Malformed JSON / socket / MCP frame resilience

use super::native::Mounted;
use super::window::{TempDirGuard, client, listen, mounted};
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use cadio_app::agent::{self, Request, Response};
use cadio_app::mcp::{self, Backend};

fn agent_call(
    ui: &mut Mounted,
    socket: &Path,
    token: &str,
    id: &str,
    params: Value,
    if_revision: Option<u64>,
    allow_paths: Vec<PathBuf>,
) -> Response {
    let socket = socket.to_path_buf();
    let token = token.to_owned();
    let id = id.to_owned();
    client(ui, move || {
        agent::channel::call(
            &socket,
            &Request {
                id,
                params,
                token,
                if_revision,
                allow_paths,
            },
        )
        .expect("channel answers")
    })
}

#[test]
fn optimistic_revision_conflict_refuses_and_leaves_window_edits_intact() {
    let tmp = TempDirGuard::new("rev-conflict");
    let mut ui = mounted(&tmp.0);
    let (socket, token) = listen(&mut ui, &tmp.0);

    // Human edits in the window: create f1 (rev 0 -> 1), select f1, and type dirty source buffer.
    ui.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("window create_body");
    ui.call("select.entity", json!({ "entity": "f1" }))
        .expect("select f1");
    let user_draft = "# cadio-document 2\n# user unsaved draft\n";
    ui.call("ui.set_text", json!({ "text": user_draft }))
        .expect("set dirty text");

    // Agent sends a call planned against stale revision 0 -> must refuse with zero mutation.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let refused = client(&mut ui, move || {
        agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.create_body".to_owned(),
                params: json!({ "width": 50.0 }),
                token: tok_c,
                if_revision: Some(0),
                allow_paths: Vec::new(),
            },
        )
        .expect("channel answers")
    });
    assert!(!refused.ok, "{refused:?}");
    let err = refused.error.as_ref().expect("error payload");
    assert_eq!(err["kind"], json!("stale_revision"));
    assert!(
        err["message"]
            .as_str()
            .unwrap_or_default()
            .contains("nothing was applied")
    );

    // Window state, user's f1 body, selection, and dirty text buffer remain intact.
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().revision(), 1);
        assert_eq!(shell.session().features().len(), 1);
        assert_eq!(shell.session().features()[0].id, "f1");
        assert_eq!(shell.session().selected_feature_id(), Some("f1"));
        assert_eq!(shell.snapshot().text_source, user_draft);
        assert!(
            ui.has("outcome:refusal_card"),
            "the refused window operation has a visible recovery card"
        );
        assert!(
            shell
                .snapshot()
                .agent
                .journal
                .iter()
                .any(|entry| entry.command == "doc.create_body" && !entry.ok)
        );
    }

    // Agent refreshes revision via observe.document and retries with if_revision: Some(1) -> succeeds.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let retried = client(&mut ui, move || {
        let doc = agent::channel::call(
            &sock_c,
            &Request {
                id: "observe.document".to_owned(),
                params: json!({}),
                token: tok_c.clone(),
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("observe");
        let rev = doc.result.unwrap()["revision"].as_u64().unwrap();
        assert_eq!(rev, 1);
        agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.create_body".to_owned(),
                params: json!({ "width": 50.0 }),
                token: tok_c,
                if_revision: Some(rev),
                allow_paths: Vec::new(),
            },
        )
        .expect("retry")
    });
    assert!(retried.ok, "{retried:?}");
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().revision(), 2);
        assert_eq!(shell.session().features().len(), 2);
    }

    ui.call("agent.close", json!({})).expect("close");
}

#[test]
fn ui_state_syncs_after_agent_mutation_and_protects_dirty_buffer() {
    let tmp = TempDirGuard::new("ui-sync");
    let mut ui = mounted(&tmp.0);
    let (socket, token) = listen(&mut ui, &tmp.0);

    // Open Source pane and Agent pane in the desktop shell.
    ui.call("ui.toggle_text", json!({})).expect("open text");
    ui.call("ui.toggle_agent", json!({})).expect("open agent");

    // Clean buffer: agent creates a body and cuts a hole -> window source buffer & scene sync!
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let agent_res = client(&mut ui, move || {
        let r1 = agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.create_body".to_owned(),
                params: json!({ "width": 24.0, "height": 14.0, "below": 5.0, "above": 5.0 }),
                token: tok_c.clone(),
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("create");
        let r2 = agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.cut_hole".to_owned(),
                params: json!({ "id": "f1", "radius": 3.0 }),
                token: tok_c.clone(),
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("cut_hole");
        let prog = agent::channel::call(
            &sock_c,
            &Request {
                id: "observe.program".to_owned(),
                params: json!({}),
                token: tok_c,
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("program");
        (r1, r2, prog)
    });
    assert!(agent_res.0.ok && agent_res.1.ok && agent_res.2.ok);
    let expected_program_text = agent_res.2.result.unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();

    {
        let shell = ui.state.borrow();
        let ui = shell.snapshot();
        assert!(ui.text_open);
        assert!(ui.agent_open);
        assert_eq!(ui.text_source, expected_program_text);
        assert_eq!(shell.session().revision(), 2);
        assert!(!shell.session().scene().is_empty());
        assert!(ui.agent.calls >= 3);
        assert!(
            ui.agent
                .journal
                .iter()
                .any(|e| e.command == "doc.cut_hole" && e.ok && e.mutated)
        );
    }

    // Now simulate human unsaved edits in the text buffer (`text_dirty = true`).
    let unsaved_human_text = "# cadio-document 2\n# human editing in progress\n";
    ui.call("ui.set_text", json!({ "text": unsaved_human_text }))
        .expect("human dirty text");

    // Agent adds a second body -> session updates, but human's dirty text_buffer is NOT clobbered!
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let added = client(&mut ui, move || {
        agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.create_cylinder".to_owned(),
                params: json!({ "radius": 4.0, "height": 8.0 }),
                token: tok_c,
                if_revision: Some(2),
                allow_paths: Vec::new(),
            },
        )
        .expect("create_cylinder")
    });
    assert!(added.ok, "{added:?}");

    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().revision(), 3);
        assert_eq!(shell.session().features().len(), 2);
        assert_eq!(shell.snapshot().text_source, unsaved_human_text);
    }

    ui.call("agent.close", json!({})).expect("close");
}

#[test]
fn stop_and_cancel_safety_on_window_channel() {
    let tmp = TempDirGuard::new("stop-cancel");
    let mut ui = mounted(&tmp.0);
    let (socket, token) = listen(&mut ui, &tmp.0);

    // Operator issues agent.stop in the window.
    ui.call("agent.stop", json!({})).expect("agent.stop");

    // Next agent mutation is refused with `stopped` and zero mutation; following call succeeds.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let (stopped, resumed) = client(&mut ui, move || {
        let first = agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.create_body".to_owned(),
                params: json!({}),
                token: tok_c.clone(),
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("stopped call");
        let second = agent::channel::call(
            &sock_c,
            &Request {
                id: "doc.create_body".to_owned(),
                params: json!({}),
                token: tok_c,
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("resumed call");
        (first, second)
    });
    assert!(!stopped.ok);
    assert_eq!(stopped.error.as_ref().unwrap()["kind"], json!("stopped"));
    assert!(resumed.ok, "{resumed:?}");

    // Async rebuild + immediate cancel leaves document at rev 1 without corrupting agent channel.
    ui.call("ui.rebuild_async", json!({ "delay_ms": 200 }))
        .expect("queue rebuild");
    let cancelled = ui
        .call("ui.rebuild_cancel", json!({}))
        .expect("cancel rebuild");
    assert_eq!(cancelled["cancelled"], json!(true));

    let sock_c = socket.clone();
    let tok_c = token.clone();
    let status = client(&mut ui, move || {
        agent::channel::call(
            &sock_c,
            &Request {
                id: "observe.document".to_owned(),
                params: json!({}),
                token: tok_c,
                if_revision: None,
                allow_paths: Vec::new(),
            },
        )
        .expect("observe after cancel")
    });
    assert!(status.ok);
    assert_eq!(status.result.unwrap()["revision"], json!(1));

    ui.call("agent.close", json!({})).expect("close");
}

#[test]
fn window_channel_enforces_path_sandbox_and_survives_malformed_frames() {
    let tmp = TempDirGuard::new("sandbox-frames");
    let allowed = tmp.path("allowed");
    let outside = tmp.path("outside");
    std::fs::create_dir_all(&allowed).expect("allowed");
    std::fs::create_dir_all(&outside).expect("outside");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, allowed.join("escape_link")).expect("symlink");

    let mut ui = mounted(&tmp.path("agent"));
    let (socket, token) = listen(&mut ui, &tmp.path("agent"));

    // 1. Path policy checks on window channel: empty allow_paths, relative path, outside path,
    //    and symlink escape (Unix) or parent-dir traversal escape (Windows).
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let allowed_c = allowed.clone();
    let outside_file = outside.join("nope.cadio");
    let outside_file_c = outside_file.clone();
    #[cfg(unix)]
    let escape_target = allowed.join("escape_link").join("via_link.cadio");
    #[cfg(not(unix))]
    let escape_target = allowed.join("..").join("outside").join("via_link.cadio");
    let valid_file = allowed.join("ok.cadio");
    let valid_file_c = valid_file.clone();

    let (r_empty, r_rel, r_out, r_sym, r_ok) = client(&mut ui, move || {
        let call_save = |path: String, allow: Vec<PathBuf>| {
            agent::channel::call(
                &sock_c,
                &Request {
                    id: "doc.save".to_owned(),
                    params: json!({ "path": path }),
                    token: tok_c.clone(),
                    if_revision: None,
                    allow_paths: allow,
                },
            )
            .expect("save answer")
        };
        (
            call_save(valid_file_c.display().to_string(), Vec::new()),
            call_save("rel.cadio".to_owned(), vec![allowed_c.clone()]),
            call_save(
                outside_file_c.display().to_string(),
                vec![allowed_c.clone()],
            ),
            call_save(escape_target.display().to_string(), vec![allowed_c.clone()]),
            call_save(valid_file_c.display().to_string(), vec![allowed_c]),
        )
    });
    for refused in [&r_empty, &r_rel, &r_out, &r_sym] {
        assert!(!refused.ok, "expected path_refused: {refused:?}");
        assert_eq!(
            refused.error.as_ref().unwrap()["kind"],
            json!("path_refused")
        );
    }
    assert!(!outside_file.exists());
    assert!(!outside.join("via_link.cadio").exists());
    assert!(r_ok.ok, "{r_ok:?}");
    assert!(valid_file.exists());

    // 2. Malformed JSON, unknown Request field, wrong token, and oversized line resilience on window socket.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let (bad_json_resp, bad_field_resp, followup_resp, bad_tok_resp, oversized_resp) =
        client(&mut ui, move || {
            let mut s1 = agent::LocalStream::connect(&sock_c).expect("conn 1");
            let good =
                json!({ "id": "observe.document", "params": {}, "token": tok_c }).to_string();
            let unknown_req_field =
                json!({ "id": "observe.document", "params": {}, "token": tok_c, "rogue": 1 })
                    .to_string();
            writeln!(s1, "this is {{ not json").unwrap();
            writeln!(s1, "{unknown_req_field}").unwrap();
            writeln!(s1, "{good}").unwrap();
            s1.flush().unwrap();
            let mut reader = BufReader::new(s1);
            let mut l1 = String::new();
            let mut l2 = String::new();
            let mut l3 = String::new();
            reader.read_line(&mut l1).unwrap();
            reader.read_line(&mut l2).unwrap();
            reader.read_line(&mut l3).unwrap();

            let r_bad_tok = agent::channel::call(
                &sock_c,
                &Request {
                    id: "observe.document".to_owned(),
                    params: json!({}),
                    token: "wrong-token".to_owned(),
                    if_revision: None,
                    allow_paths: Vec::new(),
                },
            )
            .expect("bad token resp");

            let mut s2 = agent::LocalStream::connect(&sock_c).expect("conn 2");
            let huge = "x".repeat(agent::channel::MAX_LINE + 16);
            let _ = s2.write_all(huge.as_bytes());
            let mut l_huge = String::new();
            BufReader::new(s2).read_line(&mut l_huge).unwrap();

            (
                serde_json::from_str::<Response>(l1.trim()).unwrap(),
                serde_json::from_str::<Response>(l2.trim()).unwrap(),
                serde_json::from_str::<Response>(l3.trim()).unwrap(),
                r_bad_tok,
                serde_json::from_str::<Response>(l_huge.trim()).unwrap(),
            )
        });

    assert!(!bad_json_resp.ok);
    assert_eq!(bad_json_resp.error.unwrap()["kind"], json!("bad_request"));
    assert!(!bad_field_resp.ok);
    assert_eq!(bad_field_resp.error.unwrap()["kind"], json!("bad_request"));
    assert!(followup_resp.ok, "{followup_resp:?}");
    assert!(!bad_tok_resp.ok);
    assert_eq!(bad_tok_resp.error.unwrap()["kind"], json!("unauthorized"));
    assert!(!oversized_resp.ok);
    assert_eq!(oversized_resp.error.unwrap()["kind"], json!("too_large"));

    // 3. MCP bridge attached to live window socket survives malformed JSON-RPC frames and keeps serving.
    let agent_dir_c = tmp.path("agent");
    let allowed_c = allowed.clone();
    let mcp_answers = client(&mut ui, move || {
        let mut backend = Backend::live_in(&agent_dir_c).expect("live backend");
        let input = [
            "not-json-at-all",
            r#"{"jsonrpc":"2.0","id":1,"method":"unknown/method","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"no.such.tool","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"doc.create_body","arguments":{"width":15.0}}}"#,
        ]
        .join("\n")
            + "\n";
        let mut output = Vec::new();
        mcp::serve(
            Cursor::new(input.into_bytes()),
            &mut output,
            &mut backend,
            &[allowed_c],
        )
        .expect("mcp serve");
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(mcp_answers.len(), 4);
    assert_eq!(mcp_answers[0]["error"]["code"], json!(-32700));
    assert_eq!(mcp_answers[1]["error"]["code"], json!(-32601));
    assert_eq!(mcp_answers[2]["error"]["code"], json!(-32602));
    assert_eq!(mcp_answers[3]["result"]["isError"], json!(false));

    {
        assert_eq!(ui.state.borrow().session().features().len(), 1);
    }
    ui.call("agent.close", json!({})).expect("close");
}

#[test]
fn pcb_enclosure_week2_coedit_interrupt_checks_undo_and_replay() {
    let tmp = TempDirGuard::new("pcb-week2");
    let mut ui = mounted(&tmp.0);
    let (socket, token) = listen(&mut ui, &tmp.0);
    let allow_tmp = vec![tmp.0.clone()];

    // 1-2. Open the Week 2 enclosure in the live native shell.
    let example = std::fs::canonicalize(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/verified-edits/pcb_enclosure.cadio"),
    )
    .expect("example path");
    let example_text = example.display().to_string();
    ui.call("doc.open", json!({ "path": example_text }))
        .expect("open pcb enclosure");

    // 3. Human selects the housing occurrence; inspector and driving inputs follow f26.
    ui.call("select.entity", json!({ "entity": "f26" }))
        .expect("select housing occurrence f26");
    let base_revision = {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().selected_feature_id(), Some("f26"));
        assert_eq!(shell.session().selected_feature_ids(), ["f26"]);
        let (id, inputs) = shell
            .session()
            .selected_body_inputs()
            .expect("f26 driving inputs");
        assert_eq!(id, "f26");
        assert_eq!(inputs.iter().map(String::as_str).collect::<Vec<_>>(), ["H"]);
        assert_eq!(
            shell.session().parameters().get("H").map(String::as_str),
            Some("30")
        );
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&30.0));
        assert_eq!(shell.session().active_configuration(), None);
        shell.session().revision()
    };
    assert!(ui.has("inspector:param:H"));
    assert!(ui.has("inspector:param:seat_gap"));
    assert_eq!(ui.input_value("inspector:param:H:input"), "30");
    assert_eq!(ui.text_count("\u{2022} H"), 1);
    assert_eq!(ui.text_count("\u{2022} seat_gap"), 0);
    assert_eq!(ui.text_count("Inputs \u{00b7} f26 \u{00b7} base"), 1);

    let doc = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.document",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(doc.ok, "{doc:?}");
    let doc = doc.result.expect("document observation");
    assert_eq!(doc["revision"].as_u64(), Some(base_revision));
    assert_eq!(doc["path"], json!(example_text));
    assert!(
        doc["features"]
            .as_array()
            .expect("features")
            .iter()
            .any(|feature| feature["id"] == json!("f26"))
    );
    let observed_ui = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.ui",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(observed_ui.ok, "{observed_ui:?}");
    let picks = observed_ui.result.expect("ui observation")["selection"]
        .as_array()
        .expect("selection picks")
        .clone();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0]["entity"], json!("f26"));
    assert_eq!(picks[0]["kind"], json!("entity"));

    // Activating Standard keeps f26's H highlight and labels the active configuration.
    ui.call("doc.activate_configuration", json!({ "name": "Standard" }))
        .expect("activate Standard");
    let standard_revision = {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().active_configuration(), Some("Standard"));
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&30.0));
        assert_eq!(shell.session().selected_feature_id(), Some("f26"));
        shell.session().revision()
    };
    assert!(ui.has("inspector:config:Standard"));
    assert_eq!(ui.text_count("Inputs \u{00b7} f26 \u{00b7} Standard"), 1);
    assert_eq!(ui.text_count("\u{2022} H"), 1);
    assert_eq!(ui.text_count("\u{2022} seat_gap"), 0);
    let standard_doc = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.document",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(standard_doc.ok, "{standard_doc:?}");
    assert_eq!(
        standard_doc.result.unwrap()["revision"].as_u64(),
        Some(standard_revision)
    );
    assert_eq!(
        ui.call("doc.undo", json!({})).expect("undo Standard")["changed"],
        json!(true)
    );
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().active_configuration(), None);
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&30.0));
        assert_eq!(shell.session().selected_feature_id(), Some("f26"));
    }

    // 4. Human interrupt -> stale-revision refusal -> agent replan.
    let rev0_doc = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.document",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(rev0_doc.ok, "{rev0_doc:?}");
    let rev0 = rev0_doc.result.unwrap()["revision"].as_u64().expect("rev0");
    ui.call("doc.activate_configuration", json!({ "name": "OldCover" }))
        .expect("human activates OldCover");
    let rev1 = {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().active_configuration(), Some("OldCover"));
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&38.0));
        let rev1 = shell.session().revision();
        assert!(rev1 > rev0, "human edit advanced revision {rev0} -> {rev1}");
        rev1
    };
    let lint = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.lint",
        json!({ "include_contacts": true }),
        None,
        Vec::new(),
    );
    assert!(lint.ok, "{lint:?}");
    let lint = lint.result.expect("OldCover lint");
    assert_eq!(lint["clean"], json!(false));
    let findings = lint["findings"].as_array().expect("findings");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["code"], json!("intersecting"));
    assert_eq!(findings[0]["bodies"], json!(["f24", "f26"]));

    let before_params = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.parameters",
        json!({}),
        None,
        Vec::new(),
    )
    .result
    .expect("parameters before refusal");
    let before_undo = ui.state.borrow().session().undo_depth();
    let refused = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.set_parameter",
        json!({ "name": "H", "expr": "38" }),
        Some(rev0),
        Vec::new(),
    );
    assert!(!refused.ok, "{refused:?}");
    let err = refused.error.as_ref().expect("stale revision error");
    assert_eq!(err["kind"], json!("stale_revision"));
    assert!(
        err["message"]
            .as_str()
            .unwrap_or_default()
            .contains("nothing was applied")
    );
    let after_params = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.parameters",
        json!({}),
        None,
        Vec::new(),
    )
    .result
    .expect("parameters after refusal");
    assert_eq!(
        after_params, before_params,
        "stale refusal mutated parameters"
    );
    let after_doc = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.document",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(after_doc.ok, "{after_doc:?}");
    assert_eq!(after_doc.result.unwrap()["revision"].as_u64(), Some(rev1));
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().revision(), rev1);
        assert_eq!(shell.session().undo_depth(), before_undo);
        assert_eq!(shell.session().active_configuration(), Some("OldCover"));
        assert_eq!(
            shell.session().parameters().get("H").map(String::as_str),
            Some("30")
        );
        assert!(shell.snapshot().agent.journal.iter().any(|entry| {
            entry.command == "doc.set_parameter"
                && !entry.ok
                && !entry.mutated
                && entry.kind.as_deref() == Some("stale_revision")
        }));
    }
    assert!(ui.has("outcome:refusal_card"));

    // 5. Floating vs Seated assembly checks over the live session.
    ui.call("doc.activate_configuration", json!({ "name": "Floating" }))
        .expect("activate Floating");
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().active_configuration(), Some("Floating"));
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&38.0));
        assert_eq!(
            shell.session().evaluated_parameters().get("seat_gap"),
            Some(&2.0)
        );
    }
    let lint = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.lint",
        json!({ "include_contacts": true }),
        None,
        Vec::new(),
    );
    assert!(lint.ok, "{lint:?}");
    let lint = lint.result.expect("Floating lint");
    assert_eq!(lint["clean"], json!(false));
    let findings = lint["findings"].as_array().expect("Floating findings");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["code"], json!("fit_mismatch"));
    assert_eq!(findings[0]["bodies"], json!(["f24", "f26"]));
    assert!((findings[0]["value"].as_f64().expect("gap value") - 2.0).abs() < 1e-6);
    let floating_bom = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.bom",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(floating_bom.ok, "{floating_bom:?}");
    let floating_volume: f64 = floating_bom
        .result
        .expect("Floating BOM")
        .as_array()
        .expect("BOM rows")
        .iter()
        .map(|row| row["volume"].as_f64().expect("BOM row volume"))
        .sum();
    assert!(floating_volume > 0.0);

    ui.call("doc.activate_configuration", json!({ "name": "Seated" }))
        .expect("activate Seated");
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().active_configuration(), Some("Seated"));
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&38.0));
        assert_eq!(
            shell.session().evaluated_parameters().get("seat_gap"),
            Some(&0.0)
        );
    }
    let lint = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.lint",
        json!({ "include_contacts": true }),
        None,
        Vec::new(),
    );
    assert!(lint.ok, "{lint:?}");
    let lint = lint.result.expect("Seated lint");
    assert_eq!(lint["clean"], json!(true));
    assert_eq!(
        lint["contacts"].as_array().expect("Seated contacts").len(),
        66
    );
    let seated_bom = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.bom",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(seated_bom.ok, "{seated_bom:?}");
    let seated_volume: f64 = seated_bom
        .result
        .expect("Seated BOM")
        .as_array()
        .expect("BOM rows")
        .iter()
        .map(|row| row["volume"].as_f64().expect("BOM row volume"))
        .sum();
    assert!(
        (seated_volume - floating_volume).abs() < 1e-6,
        "aggregate BOM volume alone cannot detect the floating cover: {seated_volume} vs {floating_volume}"
    );

    // Return to the Standard base (H=30) through the human undo history.
    for _ in 0..3 {
        let undone = ui.call("doc.undo", json!({})).expect("undo configuration");
        assert_eq!(undone["changed"], json!(true));
    }
    {
        let shell = ui.state.borrow();
        assert_eq!(shell.session().active_configuration(), None);
        assert_eq!(shell.session().evaluated_parameters().get("H"), Some(&30.0));
        assert_eq!(
            shell.session().evaluated_parameters().get("seat_gap"),
            Some(&0.0)
        );
        assert_eq!(shell.session().selected_feature_id(), Some("f26"));
    }

    // 6. Agent replans on the fresh revision, then checks undo/redo and file replay.
    let fresh_doc = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.document",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(fresh_doc.ok, "{fresh_doc:?}");
    let fresh = fresh_doc.result.expect("fresh document");
    let fresh_revision = fresh["revision"].as_u64().expect("fresh revision");
    assert_eq!(
        fresh_revision,
        ui.state.borrow().session().revision(),
        "agent and shell share revision"
    );
    let applied = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.set_parameter",
        json!({ "name": "H", "expr": "38" }),
        Some(fresh_revision),
        Vec::new(),
    );
    assert!(applied.ok, "{applied:?}");
    assert_eq!(applied.result.unwrap()["value"], json!(38.0));

    let lint = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.lint",
        json!({ "include_contacts": true }),
        None,
        Vec::new(),
    );
    assert!(lint.ok, "{lint:?}");
    let lint = lint.result.expect("H=38 lint");
    assert_eq!(lint["clean"], json!(true));
    assert_eq!(lint["contacts"].as_array().expect("contacts").len(), 66);

    let bom = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.bom",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(bom.ok, "{bom:?}");
    let bom = bom.result.expect("BOM");
    let mut quantities: Vec<_> = bom
        .as_array()
        .expect("BOM rows")
        .iter()
        .map(|row| row["quantity"].as_u64().expect("quantity"))
        .collect();
    quantities.sort_unstable();
    assert_eq!(quantities, [1, 1, 1, 1, 4, 4]);

    let drawing_38 = tmp.path("pcb-38.svg");
    let exported = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.export_drawing_sheet",
        json!({ "sheet": "PCB", "path": drawing_38.display().to_string() }),
        None,
        allow_tmp.clone(),
    );
    assert!(exported.ok, "{exported:?}");
    let svg = std::fs::read_to_string(&drawing_38).expect("H=38 drawing");
    for label in ["38.00", "13.00", "6.00", "Ø3.20"] {
        assert!(
            svg.contains(&format!(">{label}</text>")),
            "H=38 drawing lost {label}"
        );
    }

    // Single-step undo returns to H=30 and refreshes the drawing and lint.
    let undone = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.undo",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(undone.ok, "{undone:?}");
    let undone = undone.result.expect("undo result");
    assert_eq!(undone["changed"], json!(true));
    assert_eq!(undone["undo_depth"], json!(0));
    let params = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.parameters",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(params.ok, "{params:?}");
    let h = params.result.expect("parameters after undo")["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .find(|entry| entry["name"] == json!("H"))
        .cloned()
        .expect("H parameter");
    assert_eq!(h["value"], json!(30.0));
    let lint = agent_call(
        &mut ui,
        &socket,
        &token,
        "observe.lint",
        json!({ "include_contacts": true }),
        None,
        Vec::new(),
    );
    assert!(lint.ok, "{lint:?}");
    let lint = lint.result.expect("undone lint");
    assert_eq!(lint["clean"], json!(true));
    assert_eq!(lint["contacts"].as_array().expect("contacts").len(), 66);
    let drawing_30 = tmp.path("pcb-30.svg");
    let exported = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.export_drawing_sheet",
        json!({ "sheet": "PCB", "path": drawing_30.display().to_string() }),
        None,
        allow_tmp.clone(),
    );
    assert!(exported.ok, "{exported:?}");
    let svg = std::fs::read_to_string(&drawing_30).expect("H=30 drawing");
    assert!(svg.contains(">30.00</text>"), "H=30 drawing lost 30.00");

    // Redo, save, export STEP, reopen, and prove replay exports byte-identical STEP.
    let redone = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.redo",
        json!({}),
        None,
        Vec::new(),
    );
    assert!(redone.ok, "{redone:?}");
    assert_eq!(redone.result.unwrap()["changed"], json!(true));
    let saved = tmp.path("pcb-seated-38.cadio");
    let step_live = tmp.path("pcb-seated-live.step");
    let step_reopened = tmp.path("pcb-seated-reopened.step");
    let save = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.save",
        json!({ "path": saved.display().to_string() }),
        None,
        allow_tmp.clone(),
    );
    assert!(save.ok, "{save:?}");
    assert!(saved.is_file());
    let exported = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.export_step",
        json!({ "path": step_live.display().to_string() }),
        None,
        allow_tmp.clone(),
    );
    assert!(exported.ok, "{exported:?}");
    assert!(step_live.is_file());
    let reopened = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.open",
        json!({ "path": saved.display().to_string() }),
        None,
        allow_tmp.clone(),
    );
    assert!(reopened.ok, "{reopened:?}");
    let replayed = agent_call(
        &mut ui,
        &socket,
        &token,
        "doc.export_step",
        json!({ "path": step_reopened.display().to_string() }),
        None,
        allow_tmp,
    );
    assert!(replayed.ok, "{replayed:?}");
    assert_eq!(
        std::fs::read(&step_live).expect("live STEP"),
        std::fs::read(&step_reopened).expect("replayed STEP"),
        "reopened .cadio must export byte-identical STEP"
    );

    ui.call("agent.close", json!({})).expect("close");
}

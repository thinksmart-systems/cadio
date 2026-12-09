//! Concurrent desktop UI + agent co-editing safety:
//! - Optimistic revision conflict refusal (`if_revision` mismatch preserves window edits)
//! - UI state synchronization after valid agent mutations (and dirty text buffer protection)
//! - Stop & async rebuild cancel safety
//! - Path policy / sandbox enforcement on the window channel
//! - Malformed JSON / socket / MCP frame resilience

use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::agent::{self, Request, Response};
use cadio_app::mcp::{self, Backend};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("cadio-coedit-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_window_with_agent<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
) -> (
    gpui_kit::Entity<Shell>,
    &'a mut gpui_kit::VisualTestContext,
    PathBuf,
    String,
) {
    let agent_dir = dir.to_path_buf();
    let (view, visual) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::new(window, cx);
        shell.set_agent_directory(agent_dir);
        shell.set_frame_pump(false);
        shell
    });
    visual.update(|window, cx| window.render_frame(cx));
    visual.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("agent.listen", json!({}), cx).expect("listen")
        })
    });

    let socket = dir.join("agent.sock");
    let token_path = dir.join("agent.token");
    for _ in 0..200 {
        visual.update(|window, cx| window.render_frame(cx));
        if agent::channel::listening(&socket) && token_path.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        agent::channel::listening(&socket),
        "window socket listening"
    );
    let token = std::fs::read_to_string(&token_path)
        .expect("read token")
        .trim()
        .to_owned();
    (view, visual, socket, token)
}

fn shell_call(
    visual: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = visual.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|o| o.result)
                .map_err(|e| e.to_json())
        })
    });
    visual.update(|window, cx| window.render_frame(cx));
    out
}

fn send_on_window<F, T>(visual: &mut gpui_kit::VisualTestContext, f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let handle = std::thread::spawn(f);
    for _ in 0..400 {
        visual.update(|window, cx| window.render_frame(cx));
        if handle.is_finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(handle.is_finished(), "window answered concurrent client");
    let out = handle.join().expect("client thread");
    visual.update(|window, cx| window.render_frame(cx));
    out
}

#[gpui_kit::test]
fn optimistic_revision_conflict_refuses_and_leaves_window_edits_intact(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("rev-conflict");
    let (view, visual, socket, token) = open_window_with_agent(cx, &tmp.0);

    // Human edits in the window: create f1 (rev 0 -> 1), select f1, and type dirty source buffer.
    shell_call(
        visual,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("window create_body");
    shell_call(visual, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    let user_draft = "# cadio-document 2\n# user unsaved draft\n";
    shell_call(visual, &view, "ui.set_text", json!({ "text": user_draft }))
        .expect("set dirty text");

    // Agent sends a call planned against stale revision 0 -> must refuse with zero mutation.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let refused = send_on_window(visual, move || {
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
    visual.update(|_, cx| {
        let shell = view.read(cx);
        assert_eq!(shell.session().revision(), 1);
        assert_eq!(shell.session().features().len(), 1);
        assert_eq!(shell.session().features()[0].id, "f1");
        assert_eq!(shell.session().selected_feature_id(), Some("f1"));
        assert_eq!(shell.ui_snapshot(cx).text_source, user_draft);
        assert!(
            shell
                .last_outcome()
                .is_some_and(|s| s.contains("doc.create_body")),
            "window shows refusal outcome: {:?}",
            shell.last_outcome()
        );
    });

    // Agent refreshes revision via observe.document and retries with if_revision: Some(1) -> succeeds.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let retried = send_on_window(visual, move || {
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
    visual.update(|_, cx| {
        let shell = view.read(cx);
        assert_eq!(shell.session().revision(), 2);
        assert_eq!(shell.session().features().len(), 2);
    });

    shell_call(visual, &view, "agent.close", json!({})).expect("close");
}

#[gpui_kit::test]
fn ui_state_syncs_after_agent_mutation_and_protects_dirty_buffer(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("ui-sync");
    let (view, visual, socket, token) = open_window_with_agent(cx, &tmp.0);

    // Open Source pane and Agent pane in the desktop shell.
    shell_call(visual, &view, "ui.toggle_text", json!({})).expect("open text");
    shell_call(visual, &view, "ui.toggle_agent", json!({})).expect("open agent");

    // Clean buffer: agent creates a body and cuts a hole -> window source buffer & scene sync!
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let agent_res = send_on_window(visual, move || {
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

    visual.update(|_, cx| {
        let shell = view.read(cx);
        let ui = shell.ui_snapshot(cx);
        assert!(ui.text_open);
        assert!(ui.agent_open);
        assert_eq!(ui.text_source, expected_program_text);
        assert_eq!(shell.session().revision(), 2);
        assert!(!shell.viewport_scene().is_empty());
        assert!(ui.agent.calls >= 3);
        assert!(
            ui.agent
                .journal
                .iter()
                .any(|e| e.command == "doc.cut_hole" && e.ok && e.mutated)
        );
    });

    // Now simulate human unsaved edits in the text buffer (`text_dirty = true`).
    let unsaved_human_text = "# cadio-document 2\n# human editing in progress\n";
    shell_call(
        visual,
        &view,
        "ui.set_text",
        json!({ "text": unsaved_human_text }),
    )
    .expect("human dirty text");

    // Agent adds a second body -> session updates, but human's dirty text_buffer is NOT clobbered!
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let added = send_on_window(visual, move || {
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

    visual.update(|_, cx| {
        let shell = view.read(cx);
        assert_eq!(shell.session().revision(), 3);
        assert_eq!(shell.session().features().len(), 2);
        assert_eq!(shell.ui_snapshot(cx).text_source, unsaved_human_text);
    });

    shell_call(visual, &view, "agent.close", json!({})).expect("close");
}

#[gpui_kit::test]
fn stop_and_cancel_safety_on_window_channel(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("stop-cancel");
    let (view, visual, socket, token) = open_window_with_agent(cx, &tmp.0);

    // Operator issues agent.stop in the window.
    shell_call(visual, &view, "agent.stop", json!({})).expect("agent.stop");

    // Next agent mutation is refused with `stopped` and zero mutation; following call succeeds.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let (stopped, resumed) = send_on_window(visual, move || {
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
    shell_call(
        visual,
        &view,
        "ui.rebuild_async",
        json!({ "delay_ms": 200 }),
    )
    .expect("queue rebuild");
    let cancelled =
        shell_call(visual, &view, "ui.rebuild_cancel", json!({})).expect("cancel rebuild");
    assert_eq!(cancelled["cancelled"], json!(true));

    let sock_c = socket.clone();
    let tok_c = token.clone();
    let status = send_on_window(visual, move || {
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

    shell_call(visual, &view, "agent.close", json!({})).expect("close");
}

#[gpui_kit::test]
fn window_channel_enforces_path_sandbox_and_survives_malformed_frames(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("sandbox-frames");
    let allowed = tmp.path("allowed");
    let outside = tmp.path("outside");
    std::fs::create_dir_all(&allowed).expect("allowed");
    std::fs::create_dir_all(&outside).expect("outside");
    std::os::unix::fs::symlink(&outside, allowed.join("escape_link")).expect("symlink");

    let (view, visual, socket, token) = open_window_with_agent(cx, &tmp.path("agent"));

    // 1. Path policy checks on window channel: empty allow_paths, relative path, outside path, symlink escape.
    let sock_c = socket.clone();
    let tok_c = token.clone();
    let allowed_c = allowed.clone();
    let outside_file = outside.join("nope.cadio");
    let outside_file_c = outside_file.clone();
    let symlink_target = allowed.join("escape_link").join("via_link.cadio");
    let valid_file = allowed.join("ok.cadio");
    let valid_file_c = valid_file.clone();

    let (r_empty, r_rel, r_out, r_sym, r_ok) = send_on_window(visual, move || {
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
            call_save(
                symlink_target.display().to_string(),
                vec![allowed_c.clone()],
            ),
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
        send_on_window(visual, move || {
            let mut s1 = std::os::unix::net::UnixStream::connect(&sock_c).expect("conn 1");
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

            let mut s2 = std::os::unix::net::UnixStream::connect(&sock_c).expect("conn 2");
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
    let mcp_answers = send_on_window(visual, move || {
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

    visual.update(|_, cx| {
        assert_eq!(view.read(cx).session().features().len(), 1);
    });
    shell_call(visual, &view, "agent.close", json!({})).expect("close");
}

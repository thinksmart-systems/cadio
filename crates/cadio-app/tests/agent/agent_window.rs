//! A running window answers the channel on its own thread — tested in process.

use std::path::Path;

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

use cadio_app::Shell;
use cadio_app::agent::{self, Request};

fn window<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
) -> (gpui_kit::Entity<Shell>, &'a mut gpui_kit::VisualTestContext) {
    let dir = dir.to_path_buf();
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::new(window, cx);
        shell.set_agent_directory(dir);
        // The test owns the frame clock: the harness runs a requested frame immediately, so a window
        // that kept asking for the next one would never return from `render_frame`.
        shell.set_frame_pump(false);
        shell
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn frame(cx: &mut gpui_kit::VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
}

fn ask(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let answer = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    });
    answer.unwrap_or_else(|error| error)
}

#[gpui_kit::test]
fn the_window_answers_a_client_on_its_own_channel(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("cadio-agent-window-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = window(cx, &dir);

    // Closed until the operator says so.
    let closed = ask(cx, &view, "agent.status", json!({}));
    assert_eq!(closed["listening"], json!(false), "{closed}");

    ask(cx, &view, "agent.listen", json!({}));
    let socket = dir.join("agent.sock");
    for _ in 0..100 {
        frame(cx);
        if agent::channel::listening(&socket) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        agent::channel::listening(&socket),
        "the window opened {}",
        socket.display()
    );

    // A client on a thread of its own — what a client process is. It must not be this thread: the
    // window only answers while it paints, so a client that painted would wait on itself.
    let token = std::fs::read_to_string(dir.join("agent.token")).expect("a token");
    let client = {
        let socket = socket.clone();
        let token = token.trim().to_owned();
        std::thread::spawn(move || {
            agent::channel::call(
                &socket,
                &Request {
                    id: "agent.status".to_owned(),
                    params: json!({}),
                    token,
                    if_revision: None,
                    allow_paths: Vec::new(),
                },
            )
        })
    };
    for _ in 0..200 {
        frame(cx);
        if client.is_finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(client.is_finished(), "the window answered");
    let answer = client
        .join()
        .expect("the client thread")
        .expect("the channel answers");
    assert!(answer.ok, "{answer:?}");
    let state = answer.result.expect("a status");
    assert_eq!(state["listening"], json!(true), "{state}");
    assert!(
        state["clients"].as_u64().unwrap_or(0) >= 1,
        "the client that asked is counted: {state}"
    );

    // Closing removes the socket rather than leaving a door with nobody behind it.
    ask(cx, &view, "agent.close", json!({}));
    for _ in 0..200 {
        frame(cx);
        if !socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!socket.exists(), "the socket is gone");
    let _ = std::fs::remove_dir_all(&dir);
}

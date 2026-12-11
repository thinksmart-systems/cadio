//! The native workbench answers a client on its own authenticated Unix socket.
use super::window::{TempDirGuard, client, listen, mounted};
use cadio_app::agent::{self, Request};
use serde_json::json;

#[test]
fn the_window_answers_a_client_on_its_own_channel() {
    let temp = TempDirGuard::new("listener");
    let mut ui = mounted(&temp.0);
    let closed = ui.call("agent.status", json!({})).unwrap();
    assert_eq!(closed["listening"], json!(false));
    let (socket, token) = listen(&mut ui, &temp.0);
    let remote = socket.clone();
    let answer = client(&mut ui, move || {
        agent::channel::call(
            &remote,
            &Request {
                id: "agent.status".into(),
                params: json!({}),
                token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(answer.ok, "{answer:?}");
    let state = answer.result.expect("a status");
    assert_eq!(state["listening"], json!(true), "{state}");
    assert!(
        state["clients"].as_u64().unwrap_or(0) >= 1,
        "the client that asked is counted: {state}"
    );

    // Closing removes the socket rather than leaving a door with nobody behind it.
    ui.call("agent.close", json!({})).unwrap();
    assert!(!socket.exists(), "the socket is gone");
}

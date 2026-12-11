//! What a person can see of the channel, and what a stop does.

use serde_json::{Value, json};

use cadio_app::agent::{Host, Request, Response};

fn call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

#[test]
fn a_stop_refuses_the_next_command_and_applies_nothing() {
    let mut host = Host::new();
    let asked = call(&mut host, "agent.stop", json!({}));
    assert!(asked.ok, "{asked:?}");

    let refused = call(&mut host, "doc.create_body", json!({}));
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("stopped")
    );
    let message = refused.error.as_ref().unwrap()["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        message.contains("nothing was applied"),
        "the sentence is the guarantee: {message}"
    );

    // The document is where it was, and the stop was spent on that one command.
    let document = call(&mut host, "observe.document", json!({}));
    assert_eq!(document.result.expect("a document")["revision"], json!(0));
    let applied = call(&mut host, "doc.create_body", json!({}));
    assert!(
        applied.ok,
        "the stop was a boundary, not a lock: {applied:?}"
    );
}

#[test]
fn a_stopped_command_is_in_the_journal_with_its_kind() {
    let mut host = Host::new();
    call(&mut host, "agent.stop", json!({}));
    call(&mut host, "doc.create_body", json!({}));
    let journal = call(&mut host, "agent.journal", json!({}));
    let entries = journal.result.expect("a journal")["entries"]
        .as_array()
        .expect("entries")
        .clone();
    assert_eq!(entries[0]["command"], json!("doc.create_body"));
    assert_eq!(entries[0]["kind"], json!("stopped"));
    assert_eq!(entries[0]["revision_before"], entries[0]["revision_after"]);
}

#[test]
fn a_session_nobody_asked_to_listen_says_so() {
    let mut host = Host::new();
    let status = call(&mut host, "agent.status", json!({}));
    let state = status.result.expect("a status");
    assert_eq!(state["listening"], json!(false), "{state}");
    assert!(state["socket"].is_null() || state.get("socket").is_none());
    assert_eq!(state["calls"], json!(0));
}

#[test]
fn listening_is_a_request_the_session_records() {
    let mut host = Host::new();
    // A headless host cannot listen: the window is the thing with a socket. The verb still records
    // the wish, and the status it answers is the truth — not listening — rather than a promise.
    let asked = call(&mut host, "agent.listen", json!({}));
    assert!(asked.ok, "{asked:?}");
    assert_eq!(asked.result.expect("a status")["listening"], json!(false));
    assert_eq!(host.session_mut().take_agent_request(), Some(true));
}

#[test]
fn the_record_names_the_entity_a_call_was_about() {
    let mut host = Host::new();
    call(&mut host, "doc.create_body", json!({}));
    let cut = call(
        &mut host,
        "doc.cut_hole",
        json!({ "id": "f1", "radius": 3.0 }),
    );
    assert!(cut.ok, "{cut:?}");
    let journal = call(&mut host, "agent.journal", json!({}));
    let entries = journal.result.expect("a journal")["entries"]
        .as_array()
        .expect("entries")
        .clone();
    // Newest first: the cut names its body, and the call before it named none.
    assert_eq!(entries[0]["command"], json!("doc.cut_hole"));
    assert_eq!(entries[0]["target"], json!("f1"));
    assert!(entries[1].get("target").is_none(), "{:?}", entries[1]);
}

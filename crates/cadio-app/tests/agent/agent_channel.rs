//! The agent channel: who may call, what it may touch, and what it leaves behind.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use cadio_app::agent::{self, Channel, Host, Request, Response};
use cadio_app::session::Registry;

struct Serving {
    dir: PathBuf,
    socket: PathBuf,
    token: String,
}

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A channel answered by a host of its own, in a directory of its own.
///
/// The host lives on the serving thread, because a session is a single-threaded thing: a document has
/// one history, and this is also what the window does. Tests reach it the way a client does.
fn serving(tag: &str) -> Serving {
    let dir = std::env::temp_dir().join(format!("cadio-agent-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let channel = Channel::open_in(&dir).expect("a channel opens");
    let socket = channel.socket().to_path_buf();
    let token = channel.token().to_owned();

    std::thread::spawn(move || {
        let mut host = Host::new();
        let _ = channel.serve(move |request| host.call(request));
    });

    // Wait until the listener answers, so a test never races the thread it started.
    for _ in 0..500 {
        if agent::channel::listening(&socket) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Serving { dir, socket, token }
}

fn send(socket: &Path, request: Request) -> Response {
    agent::channel::call(socket, &request).expect("the channel answers")
}

fn call(socket: &Path, token: &str, id: &str, params: Value) -> Response {
    send(
        socket,
        Request {
            id: id.to_owned(),
            params,
            token: token.to_owned(),
            if_revision: None,
            allow_paths: Vec::new(),
        },
    )
}

fn revision(socket: &Path, token: &str) -> u64 {
    let document = call(socket, token, "observe.document", json!({}));
    document.result.expect("a document")["revision"]
        .as_u64()
        .expect("a revision")
}

#[test]
fn a_wrong_token_is_refused_before_anything_runs() {
    let serving = serving("token");
    let refused = send(
        &serving.socket,
        Request {
            id: "doc.create_body".to_owned(),
            params: json!({}),
            token: "not-the-token".to_owned(),
            if_revision: None,
            allow_paths: Vec::new(),
        },
    );
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("unauthorized")
    );

    // And the same call with the token the launch wrote does run.
    let applied = call(
        &serving.socket,
        &serving.token,
        "doc.create_body",
        json!({}),
    );
    assert!(applied.ok, "{applied:?}");
    assert_eq!(revision(&serving.socket, &serving.token), 1);
}

#[cfg(unix)]
#[test]
fn the_socket_and_the_token_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let serving = serving("private");
    for path in [serving.socket.clone(), serving.dir.join("agent.token")] {
        let mode = std::fs::metadata(&path)
            .expect("the file exists")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "{} is {mode:o}", path.display());
    }
}

#[test]
fn loopback_endpoint_validation_rejects_non_loopback_hosts_without_connecting() {
    let dir = std::env::temp_dir().join(format!("cadio-loopback-refuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    for bad in ["0.0.0.0:12345", "192.168.1.5:12345", "localhost:12345"] {
        let ep = dir.join("bad.sock");
        std::fs::write(&ep, format!("{bad}\n")).expect("write");
        let err = agent::transport::read_loopback_endpoint(&ep)
            .expect_err("non-loopback endpoint must be refused");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        #[cfg(windows)]
        {
            let conn_err = agent::LocalStream::connect(&ep)
                .err()
                .expect("LocalStream::connect must refuse non-loopback endpoint");
            assert_eq!(conn_err.kind(), std::io::ErrorKind::PermissionDenied);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_path_outside_the_policy_is_refused_and_writes_nothing() {
    let serving = serving("outside");
    let wanted = serving.dir.join("kept.cadio");
    let escaped = serving
        .dir
        .parent()
        .expect("temp parent")
        .join("cadios-agent-would-write-here.cadio");
    let refused = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": escaped.display().to_string() }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: vec![serving.dir.clone()],
        },
    );
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("path_refused")
    );
    assert!(!escaped.exists(), "nothing was written outside the policy");
    assert_eq!(
        revision(&serving.socket, &serving.token),
        0,
        "nothing changed"
    );

    // Inside the policy the same command is allowed to run.
    let applied = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": wanted.display().to_string() }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: vec![serving.dir.clone()],
        },
    );
    assert!(applied.ok, "{applied:?}");
    assert!(wanted.exists(), "the file inside the policy was written");
}

#[test]
fn a_relative_path_and_a_missing_policy_are_both_refused() {
    let serving = serving("relative");
    let relative = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": "saved.cadio" }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: vec![serving.dir.clone()],
        },
    );
    assert!(!relative.ok, "{relative:?}");
    assert!(
        relative.error.as_ref().unwrap()["message"]
            .as_str()
            .unwrap_or_default()
            .contains("absolute"),
        "{relative:?}"
    );

    let unscoped = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": serving.dir.join("saved.cadio").display().to_string() }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: Vec::new(),
        },
    );
    assert!(!unscoped.ok, "{unscoped:?}");
    assert!(
        unscoped.error.as_ref().unwrap()["message"]
            .as_str()
            .unwrap_or_default()
            .contains("allow_paths"),
        "{unscoped:?}"
    );
}

#[test]
fn an_unknown_command_is_refused_as_a_value() {
    let serving = serving("unknown");
    let refused = call(
        &serving.socket,
        &serving.token,
        "doc.invent_something",
        json!({}),
    );
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("unknown_command")
    );
    assert_eq!(revision(&serving.socket, &serving.token), 0);
}

#[test]
fn an_oversized_line_is_refused_and_the_client_is_closed() {
    use std::io::{BufRead, BufReader, Write};
    let serving = serving("large");
    let mut stream = agent::LocalStream::connect(&serving.socket).expect("connected");
    let filler = "x".repeat(agent::channel::MAX_LINE + 8);
    // Writing more than the cap without a newline is the case: the channel must not buffer forever.
    let _ = stream.write_all(filler.as_bytes());
    let mut line = String::new();
    let read = BufReader::new(stream).read_line(&mut line);
    assert!(
        read.is_ok(),
        "the channel answered rather than dropping: {read:?}"
    );
    let answer: Response = serde_json::from_str(line.trim()).expect("an answer line");
    assert!(!answer.ok);
    assert_eq!(
        answer
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("too_large")
    );
}

#[test]
fn a_call_leaves_one_journal_entry_with_both_revisions() {
    let serving = serving("journal");
    let applied = call(
        &serving.socket,
        &serving.token,
        "doc.create_body",
        json!({}),
    );
    assert!(applied.ok, "{applied:?}");
    let refused = call(
        &serving.socket,
        &serving.token,
        "doc.invent_something",
        json!({}),
    );
    assert!(!refused.ok);

    let journal = call(&serving.socket, &serving.token, "agent.journal", json!({}));
    assert!(journal.ok, "the journal answers: {journal:?}");
    let entries = journal.result.expect("a journal")["entries"]
        .as_array()
        .expect("entries")
        .clone();
    assert_eq!(entries.len(), 2, "{entries:?}");
    let newest = &entries[0];
    assert_eq!(newest["command"], json!("doc.invent_something"));
    assert_eq!(newest["ok"], json!(false));
    assert_eq!(newest["kind"], json!("unknown_command"));
    assert_eq!(newest["revision_before"], newest["revision_after"]);

    let applied = &entries[1];
    assert_eq!(applied["command"], json!("doc.create_body"));
    assert_eq!(applied["revision_before"], json!(0));
    assert_eq!(applied["revision_after"], json!(1));
    assert!(
        applied["digest"]
            .as_str()
            .is_some_and(|digest| digest.len() == 16)
    );
}

#[test]
fn the_scoped_commands_are_the_reviewed_ones() {
    let registry = Registry::new(cadio_app::session::builtin());
    let derived = agent::policy::scoped_commands(&registry);

    // Reviewed by hand: every command here reads or writes a file or a directory, and the set must
    // equal what the schemas derive. A new file command fails this until it is reviewed and added —
    // and a command whose `path` is geometry (a sweep's polyline) is correctly absent.
    let reviewed: std::collections::BTreeSet<String> = [
        "doc.save",
        "doc.open",
        "doc.recover",
        "doc.compare",
        "doc.patch",
        "doc.apply_patch",
        "doc.export_stl",
        "doc.export_step",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_flat_pattern_dxf",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.export_gcode",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_drawing",
        "doc.import_dxf",
        "doc.import_svg",
        "doc.register_custom_feature",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
        "observe.review_sheet",
        "view.material",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(derived, reviewed);
}

#[test]
fn a_headless_host_runs_the_commands_a_window_does() {
    let mut host = Host::new();
    let made = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(made.ok, "{made:?}");
    let report = host.call(Request {
        id: "observe.report".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    let volume = report.result.expect("a report")["volume"]
        .as_f64()
        .expect("a volume");
    assert!((volume - 2000.0).abs() < 1e-6, "20 x 10 x 10 is {volume}");
}

#[test]
fn a_call_planned_against_an_older_revision_refuses_and_applies_nothing() {
    let serving = serving("revision");
    let made = call(
        &serving.socket,
        &serving.token,
        "doc.create_body",
        json!({}),
    );
    assert!(made.ok, "{made:?}");
    assert_eq!(revision(&serving.socket, &serving.token), 1);

    let refused = send(
        &serving.socket,
        Request {
            id: "doc.create_body".to_owned(),
            params: json!({ "width": 40.0 }),
            token: serving.token.clone(),
            // Written against the revision before the person's own body landed.
            if_revision: Some(0),
            allow_paths: Vec::new(),
        },
    );
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("stale_revision")
    );
    let message = refused.error.as_ref().unwrap()["message"]
        .as_str()
        .unwrap_or_default();
    assert!(message.contains("nothing was applied"), "{message}");

    // The person's body is the one that survived, and the agent's call changed nothing.
    assert_eq!(revision(&serving.socket, &serving.token), 1);
    let document = call(
        &serving.socket,
        &serving.token,
        "observe.document",
        json!({}),
    );
    let features = document.result.expect("a document")["features"]
        .as_array()
        .expect("features")
        .clone();
    assert_eq!(features.len(), 1, "{features:?}");

    // Having re-read, the same call with the current revision applies.
    let retried = send(
        &serving.socket,
        Request {
            id: "doc.create_body".to_owned(),
            params: json!({ "width": 40.0 }),
            token: serving.token.clone(),
            if_revision: Some(1),
            allow_paths: Vec::new(),
        },
    );
    assert!(retried.ok, "{retried:?}");
    assert_eq!(revision(&serving.socket, &serving.token), 2);
}

#[test]
fn a_plan_written_against_another_revision_does_not_start() {
    let plan = cadio_app::session::plan::Plan {
        steps: Vec::new(),
        if_revision: Some(7),
        allow_paths: Vec::new(),
    };
    let report = cadio_app::session::plan::run(&plan);
    assert!(!report.ok);
    assert_eq!(report.failed_at, Some(0));
    assert_eq!(
        report.steps[0]
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("stale_revision")
    );
    assert!(
        report.steps[0]
            .error
            .as_ref()
            .and_then(|error| error["message"].as_str())
            .unwrap_or_default()
            .contains("nothing was applied")
    );

    // A plan that names the revision it is on runs.
    let ok = cadio_app::session::plan::run(&cadio_app::session::plan::Plan {
        steps: Vec::new(),
        if_revision: Some(0),
        allow_paths: Vec::new(),
    });
    assert!(ok.ok);
}

/// One connection, several lines: a client that pipelines must get an answer for each line, in order.
#[test]
fn two_requests_written_at_once_are_both_answered() {
    use std::io::{BufRead, BufReader, Write};
    let serving = serving("pipeline");
    let mut stream = agent::LocalStream::connect(&serving.socket).expect("connected");
    let first = format!(
        r#"{{"id":"doc.create_body","params":{{}},"token":{}}}"#,
        serde_json::json!(serving.token)
    );
    let second = format!(
        r#"{{"id":"observe.document","params":{{}},"token":{}}}"#,
        serde_json::json!(serving.token)
    );
    // Both lines in one write, which is what a client that batches does.
    stream
        .write_all(format!("{first}\n{second}\n").as_bytes())
        .expect("written");
    let mut reader = BufReader::new(stream);
    let mut answers = Vec::new();
    for _ in 0..2 {
        let mut line = String::new();
        reader.read_line(&mut line).expect("an answer");
        answers.push(serde_json::from_str::<Response>(line.trim()).expect("a response"));
    }
    assert!(answers[0].ok, "{:?}", answers[0]);
    assert!(answers[1].ok, "{:?}", answers[1]);
    assert_eq!(
        answers[1].result.as_ref().expect("a document")["revision"],
        json!(1),
        "the second line was run, not swallowed by the first's buffer"
    );
}

/// A line that is not JSON is answered, and the connection is still good for the next line.
#[test]
fn a_line_that_is_not_json_is_answered_and_the_connection_carries_on() {
    use std::io::{BufRead, BufReader, Write};
    let serving = serving("badjson");
    let mut stream = agent::LocalStream::connect(&serving.socket).expect("connected");
    let good = format!(
        r#"{{"id":"observe.document","params":{{}},"token":{}}}"#,
        serde_json::json!(serving.token)
    );
    stream
        .write_all(format!("this is not json\n{good}\n").as_bytes())
        .expect("written");
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).expect("the refusal");
    let refused: Response = serde_json::from_str(first.trim()).expect("a response");
    assert!(!refused.ok);
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("bad_request")
    );
    let mut second = String::new();
    reader.read_line(&mut second).expect("the second answer");
    let answered: Response = serde_json::from_str(second.trim()).expect("a response");
    assert!(answered.ok, "{answered:?}");
}

/// A plan is a sequence: if the document moves between two of its steps, the next step refuses and
/// says which revisions it expected and found.
#[test]
fn a_plan_whose_document_changes_between_steps_refuses_the_next_one() {
    use cadio_app::agent::AgentCore;
    use cadio_app::session::{Registry, Session, UiSnapshot, plan};

    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let mut core = AgentCore::new();
    let plan = plan::Plan {
        steps: vec![
            cadio_app::session::driver::Request {
                id: "doc.create_body".to_owned(),
                params: json!({ "width": 10.0 }),
            },
            cadio_app::session::driver::Request {
                id: "doc.create_body".to_owned(),
                params: json!({ "width": 30.0 }),
            },
        ],
        if_revision: Some(0),
        allow_paths: Vec::new(),
    };

    // Between the two steps, someone else edits the document — which is what a person does. The step
    // that follows carries the revision the plan expects, so it is refused by the same gate the
    // channel uses, not by a comparison the runner makes on the side.
    let report = plan::run_steps(&plan, &mut session, &registry, &mut core, |session| {
        registry
            .call(
                "doc.create_body",
                json!({ "width": 99.0 }),
                session,
                &UiSnapshot::default(),
            )
            .expect("the person's edit");
    });

    assert!(!report.ok);
    assert_eq!(report.failed_at, Some(1), "{:?}", report.steps);
    assert_eq!(
        report.steps[1]
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("stale_revision")
    );
    assert!(
        report.steps[1]
            .error
            .as_ref()
            .and_then(|error| error["message"].as_str())
            .unwrap_or_default()
            .contains("nothing was applied")
    );
    // The first step and the person's edit are what the document holds; the straddling step is not.
    let features = report.document["features"].as_array().expect("features");
    assert_eq!(features.len(), 2, "{features:?}");
    // And the plan does not undo its own first step either, because that step is *under* the person's
    // edit: withdrawing it would discard the edit. The report says what it did rather than claiming a
    // rollback that would have taken the person's work with it.
    assert!(!report.rolled_back, "nothing was undone, and it says so");
}

/// A symlink inside the allowed folder that points outside it must not be a way out: the path is
/// checked where it lands, not where it is written.
#[cfg(unix)]
#[test]
fn a_symlink_inside_the_policy_cannot_point_outside_it() {
    let serving = serving("symlink");
    let outside = serving.dir.join("outside");
    let allowed = serving.dir.join("allowed");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::create_dir_all(&allowed).expect("allowed");
    std::os::unix::fs::symlink(&outside, allowed.join("escape")).expect("a symlink");

    let escaped = allowed.join("escape").join("escaped.cadio");
    let refused = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": escaped.display().to_string() }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: vec![allowed.clone()],
        },
    );
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("path_refused")
    );
    assert!(
        !escaped.exists(),
        "nothing was written through the link to {}",
        outside.display()
    );
    assert_eq!(
        revision(&serving.socket, &serving.token),
        0,
        "nothing changed"
    );

    // The same folder without the link is still usable.
    let fine = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": allowed.join("kept.cadio").display().to_string() }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: vec![allowed.clone()],
        },
    );
    assert!(fine.ok, "{fine:?}");
    assert!(allowed.join("kept.cadio").exists());
}

/// The cap is on the line, so a request padded to past it and then closed is still refused — JSON
/// allows trailing whitespace, and a padded request is a valid one.
#[test]
fn a_request_line_over_the_cap_is_refused_even_when_it_ends() {
    use std::io::{BufRead, BufReader, Write};
    let serving = serving("padded");
    let mut stream = agent::LocalStream::connect(&serving.socket).expect("connected");
    let body = format!(
        r#"{{"id":"observe.document","params":{{}},"token":{}}}"#,
        serde_json::json!(serving.token)
    );
    let padding = " ".repeat(agent::channel::MAX_LINE + 8 - body.len());
    stream
        .write_all(format!("{body}{padding}\n").as_bytes())
        .expect("written");
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .expect("an answer");
    let answer: Response = serde_json::from_str(line.trim()).expect("a response");
    assert!(!answer.ok);
    assert_eq!(
        answer
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("too_large")
    );
}

#[test]
fn parent_traversal_inside_the_policy_cannot_point_outside_it() {
    let serving = serving("traversal");
    let outside = serving.dir.join("outside");
    let allowed = serving.dir.join("allowed");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::create_dir_all(&allowed).expect("allowed");

    let escaped = allowed.join("..").join("outside").join("escaped.cadio");
    let refused = send(
        &serving.socket,
        Request {
            id: "doc.save".to_owned(),
            params: json!({ "path": escaped.display().to_string() }),
            token: serving.token.clone(),
            if_revision: None,
            allow_paths: vec![allowed.clone()],
        },
    );
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(
        refused
            .error
            .as_ref()
            .and_then(|error| error["kind"].as_str()),
        Some("path_refused")
    );
    assert!(!outside.join("escaped.cadio").exists());
}

#[test]
fn channel_open_in_creates_private_token_and_refuses_invalid_targets() {
    let base = std::env::temp_dir().join(format!("cadio-channel-perms-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let real_dir = base.join("real");
    std::fs::create_dir_all(&real_dir).expect("real dir");

    // A regular file path must be refused.
    let not_a_dir = base.join("plain-file");
    std::fs::write(&not_a_dir, b"not a dir").expect("plain file");
    let err = agent::channel::Channel::open_in(&not_a_dir)
        .err()
        .expect("plain file refused");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    #[cfg(unix)]
    {
        let link_dir = base.join("link");
        std::os::unix::fs::symlink(&real_dir, &link_dir).expect("symlink");

        // A symlinked directory must be refused.
        let err = agent::channel::Channel::open_in(&link_dir)
            .err()
            .expect("symlink dir refused");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

        // A pre-planted symlink at agent.token must be refused.
        let planted_dir = base.join("planted");
        std::fs::create_dir_all(&planted_dir).expect("planted dir");
        std::os::unix::fs::symlink(&not_a_dir, planted_dir.join("agent.token"))
            .expect("planted token symlink");
        let err = agent::channel::Channel::open_in(&planted_dir)
            .err()
            .expect("symlink token refused");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    // A normal directory opens with a 64-hex-char token (and 0700/0600 on Unix).
    let ch = agent::channel::Channel::open_in(&real_dir).expect("channel opens");
    assert_eq!(ch.token().len(), 64);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = std::fs::metadata(&real_dir)
            .expect("dir meta")
            .permissions()
            .mode()
            & 0o777;
        let tok_mode = std::fs::metadata(ch.token_path())
            .expect("token meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "agent dir mode must be 0700");
        assert_eq!(tok_mode, 0o600, "agent token mode must be 0600");
    }
    #[cfg(windows)]
    {
        let addr = agent::transport::read_loopback_endpoint(ch.socket())
            .expect("windows endpoint descriptor must be strict loopback");
        assert_eq!(
            addr.ip(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        );
        assert_ne!(addr.port(), 0);
    }
    drop(ch);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn error_contract_remediation_lockstep_and_agent_call_flags() {
    use cadio_app::agent::Host;
    use cadio_app::agent_cli::parse_call_args;
    use cadio_app::session::CommandError;

    // 1. `Unsupported` and kernel capability refusals emit `kind = "unsupported"`.
    let direct_unsupported = CommandError::Unsupported("not supported yet".to_owned()).to_json();
    assert_eq!(direct_unsupported["kind"], json!("unsupported"));
    let kernel_unsupported =
        CommandError::Refused("unsupported capability `fillet`: self-intersecting".to_owned())
            .to_json();
    assert_eq!(kernel_unsupported["kind"], json!("unsupported"));

    // 2. `UnknownParameter` emits `kind = "unknown_parameter"` + `remediation.suggested_parameter`.
    let unknown_param = CommandError::UnknownParameter {
        key: "widht".to_owned(),
        suggestion: Some("width".to_owned()),
    }
    .to_json();
    assert_eq!(unknown_param["kind"], json!("unknown_parameter"));
    assert_eq!(
        unknown_param["remediation"]["suggested_parameter"],
        json!("width")
    );

    // 3. Modeling refusal via `Host::call` exposes `RefusalCard` remediation (`targets`, `locate`, `reduce_50`).
    let mut host = Host::new();
    let created = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(created.ok, "{created:?}");
    let body_id = created.result.expect("body")["id"]
        .as_str()
        .expect("id")
        .to_owned();

    let refused = host.call(Request {
        id: "doc.fillet_four".to_owned(),
        params: json!({ "id": body_id, "radius": 50.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!refused.ok, "oversized fillet must refuse: {refused:?}");
    let err = refused.error.expect("error payload");
    assert!(
        matches!(err["kind"].as_str(), Some("refused" | "unsupported")),
        "unexpected kind: {err}"
    );
    let remediation = &err["remediation"];
    assert_eq!(remediation["targets"], json!([body_id]));
    assert_eq!(remediation["locate"], json!(body_id));
    assert_eq!(remediation["reduce_50"]["param"], json!("radius"));
    assert_eq!(remediation["reduce_50"]["current_value"], json!(50.0));
    assert_eq!(remediation["reduce_50"]["suggested_value"], json!(25.0));

    // 4. Lockstep: every canonical error kind is documented in both `SKILL.md` and `docs/agent-workflow.md`.
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let skill_md = std::fs::read_to_string(repo_root.join("skills/cadio/SKILL.md"))
        .expect("read skills/cadio/SKILL.md");
    let workflow_md = std::fs::read_to_string(repo_root.join("docs/agent-workflow.md"))
        .expect("read docs/agent-workflow.md");
    for kind in [
        "path_refused",
        "stale_revision",
        "stopped",
        "unsupported",
        "refused",
        "unknown_command",
        "unknown_parameter",
        "invalid_params",
    ] {
        let needle = format!("| `{kind}` |");
        assert!(
            skill_md.contains(&needle),
            "skills/cadio/SKILL.md missing `{kind}` in refusal table"
        );
        assert!(
            workflow_md.contains(&needle),
            "docs/agent-workflow.md missing `{kind}` in refusal table"
        );
    }

    // 5. `cadio agent call --if-revision <N> --allow <dir>` parsing.
    let tmp_root = std::env::temp_dir();
    let allow_a = tmp_root.join("a");
    let default_dir = tmp_root.join("default");
    let out_file = allow_a.join("out.cadio");
    let parsed = parse_call_args(
        vec![
            "--if-revision".to_owned(),
            "7".to_owned(),
            "--allow".to_owned(),
            allow_a.display().to_string(),
            "--allow".to_owned(),
            "./exports".to_owned(),
            "doc.save".to_owned(),
            json!({ "path": out_file.display().to_string() }).to_string(),
        ],
        default_dir.clone(),
    )
    .expect("valid agent call args");
    assert_eq!(parsed.id, "doc.save");
    assert_eq!(parsed.if_revision, Some(7));
    assert!(parsed.allow_paths.iter().all(|p| p.is_absolute()));
    assert_eq!(parsed.allow_paths.len(), 2);
    assert!(
        parsed.allow_paths[1].ends_with(Path::new("default").join("exports")),
        "relative --allow must resolve against caller cwd: {:?}",
        parsed.allow_paths
    );
    assert_eq!(
        parsed.params,
        json!({ "path": out_file.display().to_string() })
    );

    let default_only = parse_call_args(vec!["observe.document".to_owned()], default_dir.clone())
        .expect("default allow");
    assert_eq!(default_only.if_revision, None);
    assert_eq!(default_only.allow_paths, vec![default_dir.clone()]);

    assert!(
        parse_call_args(
            vec![
                "--if-revision".to_owned(),
                "abc".to_owned(),
                "observe.document".to_owned()
            ],
            default_dir.clone(),
        )
        .is_err()
    );
    assert!(
        parse_call_args(
            vec!["--unknown-flag".to_owned(), "observe.document".to_owned()],
            default_dir,
        )
        .is_err()
    );
}

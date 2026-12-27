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

#[test]
fn mounted_window_exposes_live_sdk_controls_and_executes_actions_over_socket() {
    let temp = TempDirGuard::new("sdk-bridge");
    let mut ui = mounted(&temp.0);
    let (socket, token) = listen(&mut ui, &temp.0);

    // 1. Unauthenticated requests to ui.sdk_snapshot / ui.sdk_act must be refused.
    let unauth_sock = socket.clone();
    let unauth = client(&mut ui, move || {
        agent::channel::call(
            &unauth_sock,
            &Request {
                id: "ui.sdk_snapshot".into(),
                params: json!({}),
                token: "wrong-token".into(),
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(
        !unauth.ok,
        "unauthenticated ui.sdk_snapshot must fail: {unauth:?}"
    );

    // 2. Authenticated ui.sdk_snapshot returns live mounted nsh-ui-sdk controls.
    let snap_sock = socket.clone();
    let snap_token = token.clone();
    let snap_resp = client(&mut ui, move || {
        agent::channel::call(
            &snap_sock,
            &Request {
                id: "ui.sdk_snapshot".into(),
                params: json!({ "limit": 0 }),
                token: snap_token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(snap_resp.ok, "ui.sdk_snapshot failed: {snap_resp:?}");
    let snap = snap_resp.result.expect("snapshot payload");
    assert_eq!(snap["mounted"], json!(true), "{snap}");
    let components = snap["components"].as_array().expect("components array");
    assert!(
        !components.is_empty(),
        "mounted Cadio window must register live nsh-ui-sdk controls"
    );
    assert!(
        components.iter().any(|c| {
            c.get("ref").and_then(|v| v.as_str()).is_some()
                && c.get("component").and_then(|v| v.as_str()) == Some("button")
                && c.get("actions")
                    .and_then(|v| v.as_array())
                    .is_some_and(|a| a.iter().any(|v| v == "press"))
        }),
        "expected mounted button controls with press action in snapshot: {components:?}"
    );

    // 3. Execute ui.sdk_act on the live UI thread without RefCell re-entrancy failure:
    //    open the Focus Create popover, start Cylinder, and commit via the nsh-ui-sdk registry.
    assert_eq!(ui.state.borrow().session().features().len(), 0);
    let act_sock = socket.clone();
    let act_token = token.clone();
    let act_resp = client(&mut ui, move || {
        agent::channel::call(
            &act_sock,
            &Request {
                id: "ui.sdk_act".into(),
                params: json!({
                    "steps": [
                        { "ref": "cadio.focus:create_trigger", "action": "press" }
                    ]
                }),
                token: act_token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(
        act_resp.ok,
        "ui.sdk_act (create_trigger) failed: {act_resp:?}"
    );
    let act = act_resp.result.expect("act payload");
    assert_eq!(act["mounted"], json!(true), "{act}");
    assert_eq!(act["ok"], json!(true), "{act}");
    assert_eq!(act["results"][0]["ok"], json!(true), "{act}");

    // Refresh frame so newly opened create popover controls mount into the live registry,
    // then press Cylinder through ui.sdk_act over agent.sock.
    ui.frame();
    let cyl_sock = socket.clone();
    let cyl_token = token.clone();
    let cyl_resp = client(&mut ui, move || {
        agent::channel::call(
            &cyl_sock,
            &Request {
                id: "ui.sdk_act".into(),
                params: json!({
                    "steps": [
                        { "ref": "cadio.focus:create:cylinder", "action": "press" }
                    ]
                }),
                token: cyl_token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(cyl_resp.ok, "ui.sdk_act (cylinder) failed: {cyl_resp:?}");
    let cyl = cyl_resp.result.expect("cylinder act payload");
    assert_eq!(cyl["mounted"], json!(true), "{cyl}");
    assert_eq!(cyl["ok"], json!(true), "{cyl}");
    assert_eq!(cyl["results"][0]["ok"], json!(true), "{cyl}");

    // Refresh frame so the Cylinder task commit button mounts, then commit it.
    ui.frame();
    let commit_sock = socket.clone();
    let commit_token = token.clone();
    let commit_resp = client(&mut ui, move || {
        agent::channel::call(
            &commit_sock,
            &Request {
                id: "ui.sdk_act".into(),
                params: json!({
                    "steps": [
                        { "ref": "cadio.task:commit", "action": "press" }
                    ]
                }),
                token: commit_token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(
        commit_resp.ok,
        "ui.sdk_act (task:commit) failed: {commit_resp:?}"
    );
    let commit = commit_resp.result.expect("commit act payload");
    assert_eq!(commit["mounted"], json!(true), "{commit}");
    assert_eq!(commit["ok"], json!(true), "{commit}");
    assert_eq!(commit["results"][0]["ok"], json!(true), "{commit}");
    assert_eq!(
        ui.state.borrow().session().features().len(),
        1,
        "pressing the live nsh-ui-sdk Cylinder button via ui.sdk_act must create a body in the running window"
    );

    // Single-step journal undo must refuse ui.sdk_act batches (which may contain multiple edits).
    let status = ui.call("agent.status", json!({})).unwrap();
    let sdk_seq = status["journal"]
        .as_array()
        .and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry["command"] == json!("ui.sdk_act"))
                .and_then(|entry| entry["sequence"].as_u64())
        })
        .expect("ui.sdk_act journal entry");
    let undo_err = ui
        .call("ui.agent_undo", json!({ "sequence": sdk_seq }))
        .expect_err("single-step ui.agent_undo must refuse ui.sdk_act batches");
    assert_eq!(undo_err["kind"], json!("refused"), "{undo_err}");

    // 4. Closed schema rejects unknown parameters on both commands.
    let bad_sock = socket.clone();
    let bad_token = token.clone();
    let bad_resp = client(&mut ui, move || {
        agent::channel::call(
            &bad_sock,
            &Request {
                id: "ui.sdk_snapshot".into(),
                params: json!({ "bogus": 1 }),
                token: bad_token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(
        !bad_resp.ok,
        "unknown parameter on ui.sdk_snapshot must be rejected: {bad_resp:?}"
    );

    ui.call("agent.close", json!({})).unwrap();
}

#[test]
fn sdk_act_enforces_allow_paths_and_refuses_reentrant_workbench_call() {
    let temp = TempDirGuard::new("sdk-policy");
    let doc_path = temp.path("saved.cadio");
    let mut ui = mounted(&temp.0);

    // Save an initial document so `cadio.appbar:save` has an existing save destination.
    ui.call("doc.create_body", json!({})).unwrap();
    ui.call("doc.save", json!({ "path": doc_path })).unwrap();
    let initial_bytes = std::fs::read_to_string(&doc_path).expect("saved file exists");

    // Mutate so the document is dirty and pressing Save would write new content if allowed.
    ui.call("doc.create_cylinder", json!({})).unwrap();
    assert!(ui.state.borrow().session().is_dirty());

    // Open the document switcher so `cadio.appbar:save` is mounted in the live registry.
    ui.call("ui.switcher", json!({})).unwrap();

    // Direct re-entrant call while Workbench is borrowed (e.g. Alan /mnt/cadio/ctl path)
    // must refuse cleanly rather than panicking on RefCell re-entry.
    let reentrant = ui.call(
        "ui.sdk_act",
        json!({ "steps": [{ "ref": "cadio.appbar:save", "action": "press" }] }),
    );
    assert!(
        reentrant.is_err(),
        "re-entrant ui.sdk_act while Workbench is borrowed must refuse cleanly: {reentrant:?}"
    );

    // Over agent.sock with empty allow_paths, pressing Save via ui.sdk_act must NOT write.
    let (socket, token) = listen(&mut ui, &temp.0);
    let deny_sock = socket.clone();
    let deny_token = token.clone();
    let deny_resp = client(&mut ui, move || {
        agent::channel::call(
            &deny_sock,
            &Request {
                id: "ui.sdk_act".into(),
                params: json!({
                    "steps": [{ "ref": "cadio.appbar:save", "action": "press" }]
                }),
                token: deny_token,
                if_revision: None,
                allow_paths: vec![],
            },
        )
        .unwrap()
    });
    assert!(deny_resp.ok, "ui.sdk_act transport failed: {deny_resp:?}");
    let deny = deny_resp.result.expect("deny act payload");
    assert_eq!(deny["mounted"], json!(true), "{deny}");
    assert_ne!(
        deny["results"][0]["error"],
        json!("not-found"),
        "cadio.appbar:save must be mounted for policy enforcement test: {deny}"
    );
    assert!(
        ui.state.borrow().session().is_dirty(),
        "ui.sdk_act Save with empty allow_paths must be refused by Policy"
    );
    assert_eq!(
        std::fs::read_to_string(&doc_path).unwrap(),
        initial_bytes,
        "denied ui.sdk_act Save must not overwrite the file on disk"
    );

    // With allow_paths covering the destination directory, pressing Save succeeds.
    let allow_sock = socket.clone();
    let allow_dir = temp.0.clone();
    let allow_resp = client(&mut ui, move || {
        agent::channel::call(
            &allow_sock,
            &Request {
                id: "ui.sdk_act".into(),
                params: json!({
                    "steps": [{ "ref": "cadio.appbar:save", "action": "press" }]
                }),
                token,
                if_revision: None,
                allow_paths: vec![allow_dir],
            },
        )
        .unwrap()
    });
    assert!(
        allow_resp.ok,
        "allowed ui.sdk_act Save failed: {allow_resp:?}"
    );
    let allow = allow_resp.result.expect("allow act payload");
    assert_eq!(allow["ok"], json!(true), "{allow}");
    assert!(
        !ui.state.borrow().session().is_dirty(),
        "ui.sdk_act Save with matching allow_paths should save cleanly"
    );
    assert_ne!(
        std::fs::read_to_string(&doc_path).unwrap(),
        initial_bytes,
        "allowed ui.sdk_act Save should write updated document"
    );

    ui.call("agent.close", json!({})).unwrap();
}

#[cfg(unix)]
#[test]
fn mounted_window_exposes_default_on_nsh_agent_socket_app_json_and_concurrent_ap_socket() {
    use cadio_app::agent::ApClient;
    use cadio_app::agent::ap_server::AP_SOCKET_NAME;
    use cadio_app::shell_nsh::co_use_ipc::{
        CADIO_APP_ID, CADIO_APP_NAME, NSH_AGENT_SOCKET_NAME, NSH_APP_MANIFEST_NAME,
    };
    use nsh_ui_agent::ipc::{IpcClient, IpcRequest};
    use std::os::unix::fs::PermissionsExt as _;

    let temp = TempDirGuard::new("couse");
    let nsh_sock = temp.0.join(NSH_AGENT_SOCKET_NAME);
    let manifest_path = temp.0.join(NSH_APP_MANIFEST_NAME);
    let ap_sock = temp.0.join(AP_SOCKET_NAME);

    {
        let mut ui = mounted(&temp.0);

        // 1. Both sockets and app.json exist immediately with 0600 permissions.
        assert!(nsh_sock.exists(), "cadio.sock must bind by default");
        assert!(
            manifest_path.exists(),
            "app.json must be emitted by default"
        );
        assert!(ap_sock.exists(), "cadio.ap.sock must bind by default");
        assert_eq!(
            std::fs::symlink_metadata(&nsh_sock)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::symlink_metadata(&manifest_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::symlink_metadata(&ap_sock)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );

        // 2. app.json carries dual-compatible fields for Alan desktopfs and nsh-ui-sdk.
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(manifest["protocol"], json!("nsh-agent/0.3"));
        assert_eq!(manifest["app"], json!(CADIO_APP_NAME));
        assert_eq!(manifest["app_id"], json!(CADIO_APP_ID));
        assert_eq!(manifest["pid"], json!(std::process::id()));
        assert!(manifest["uid"].as_u64().is_some());
        assert_eq!(
            manifest["socketPath"],
            json!(nsh_sock.display().to_string())
        );
        assert_eq!(manifest["socket"], json!(nsh_sock.display().to_string()));
        assert!(manifest["startedAtMs"].as_u64().unwrap_or(0) > 0);

        // 3. nsh-agent/0.3 ping, snapshot, query, and act work live over cadio.sock.
        let sock_for_ipc = nsh_sock.clone();
        let (ping_ok, snap_count, query_ok) = client(&mut ui, move || {
            let mut ipc = IpcClient::connect(&sock_for_ipc, std::time::Duration::from_secs(5))
                .expect("connect cadio.sock");
            let ping = ipc
                .send(&IpcRequest::new("1", "ping", json!({})))
                .expect("ping");
            let snap = ipc
                .send(&IpcRequest::new("2", "snapshot", json!({ "limit": 0 })))
                .expect("snapshot");
            let count = snap
                .result
                .as_ref()
                .and_then(|r| r["components"].as_array())
                .map_or(0, Vec::len);
            let query = ipc
                .send(&IpcRequest::new(
                    "3",
                    "query",
                    json!({ "component": "button" }),
                ))
                .expect("query");
            (ping.ok, count, query.ok)
        });
        assert!(ping_ok, "nsh-agent/0.3 ping must succeed");
        assert!(snap_count > 0, "nsh-agent/0.3 snapshot must list controls");
        assert!(query_ok, "nsh-agent/0.3 query must succeed");

        // 4. Discoverable cadio.ap.sock exposes /commands/catalog.json and /ctl concurrently.
        let sock_for_ap = ap_sock.clone();
        let (catalog_len, ctl_ok, rev_after) = client(&mut ui, move || {
            let mut ap = ApClient::connect(&sock_for_ap).expect("connect cadio.ap.sock");
            let catalog_raw = ap
                .read_path(&["commands", "catalog.json"])
                .expect("wire")
                .expect("catalog");
            let catalog: Vec<serde_json::Value> =
                serde_json::from_slice(&catalog_raw).expect("catalog json");
            let ctl_raw = ap
                .write_and_read(
                    &["ctl"],
                    br#"{"id":"doc.create_body","params":{"width":15,"height":10,"below":5,"above":5},"if_revision":0}"#,
                )
                .expect("wire")
                .expect("ctl");
            let ctl: serde_json::Value = serde_json::from_slice(&ctl_raw).expect("ctl json");
            let rev = ap
                .read_path(&["doc", "revision"])
                .expect("wire")
                .expect("rev");
            (catalog.len(), ctl["ok"] == json!(true), rev)
        });
        assert!(catalog_len > 100, "catalog.json must expose full registry");
        assert!(ctl_ok, "live window /ctl must apply mutation");
        assert_eq!(rev_after, b"1\n");
    }

    // 5. Dropping the mounted window cleanly removes app.json, cadio.sock, and cadio.ap.sock.
    assert!(
        !manifest_path.exists(),
        "app.json must be removed on unmount"
    );
    assert!(!nsh_sock.exists(), "cadio.sock must be removed on unmount");
    assert!(
        !ap_sock.exists(),
        "cadio.ap.sock must be removed on unmount"
    );
}

#[test]
fn pinned_viewport_annotation_is_observable_over_authenticated_unix_socket() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    }

    let source = r#"use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::new("bracket").box_("plate", 24.0.mm(), 20.0.mm(), 4.0.mm(), 4.0.mm())
}
"#;
    let temp = TempDirGuard::new("pin-socket");
    let mut ui = mounted(&temp.0);
    ui.call("doc.apply_rust_dsl", json!({ "source": source }))
        .unwrap();
    ui.call("view.named", json!({ "name": "front" })).unwrap();
    ui.call("view.fit", json!({})).unwrap();
    ui.frame();

    let vp = ui.handle("viewport");
    let center = [vp.width * 0.5, vp.height * 0.5];
    let pinned = ui
        .state
        .borrow_mut()
        .pin_and_submit(center, "chamfer front mounting edge 1mm")
        .expect("GPU pin on centered plate must succeed");
    assert_eq!(pinned.entity_id, "bracket/plate");
    assert_eq!(pinned.source_location.as_ref().map(|l| l.line), Some(4));

    let (socket, token) = listen(&mut ui, &temp.0);
    let remote = socket.clone();
    let resp = client(&mut ui, move || {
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
    assert!(resp.ok, "{resp:?}");
    let status = resp.result.expect("status result");
    let pins = status["pin_annotations"]
        .as_array()
        .expect("pin_annotations array on Unix socket agent.status");
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0]["entity_id"], json!("bracket/plate"));
    assert_eq!(pins[0]["face_id"], json!(pinned.face_id));
    assert_eq!(pins[0]["source_location"]["line"], json!(4));
    assert_eq!(pins[0]["comment"], json!("chamfer front mounting edge 1mm"));

    ui.call("agent.close", json!({})).unwrap();
}

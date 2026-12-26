//! End-to-end local IPC tests for Cadio's `/mnt/cadio` `aP` FileServer (`cadio.ap.sock`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use cadio_app::agent::ap_wire::{ApRequest, ErrorCode, Fid, FileKind, OpenMode};
use cadio_app::agent::{AP_SOCKET_NAME, ApClient, ApServer, CadioApFs, Host};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn scratch_dir() -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cadio-ap-test-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn unix_socket_exports_cadio_ap_tree_enforces_ro_and_preserves_stale_revision() {
    let dir = scratch_dir();
    let server = ApServer::open_in(&dir).expect("open cadio.ap.sock");
    let sock_path = server.socket().to_path_buf();
    assert_eq!(
        sock_path.file_name().and_then(|n| n.to_str()),
        Some(AP_SOCKET_NAME)
    );

    // Socket must be 0600 inside a 0700 private directory on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = std::fs::metadata(&dir)
            .expect("dir meta")
            .permissions()
            .mode()
            & 0o777;
        let sock_mode = std::fs::metadata(&sock_path)
            .expect("sock meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(sock_mode, 0o600);
    }

    let handle = thread::spawn(move || {
        let mut fs = CadioApFs::new(Host::new());
        server.serve_one(&mut fs).expect("serve client");
    });

    let mut client = ApClient::connect(&sock_path).expect("connect cadio.ap.sock");

    // 1. Walk & read directory layout.
    let root_listing =
        String::from_utf8(client.read_path(&[]).expect("wire").expect("read /")).expect("utf8");
    assert_eq!(root_listing, "ctl\ndoc\njournal\nplan\nview");

    let doc_listing = String::from_utf8(
        client
            .read_path(&["doc"])
            .expect("wire")
            .expect("read /doc"),
    )
    .expect("utf8");
    assert_eq!(doc_listing, "report.json\nrevision\ntree.json");

    // 2. Structural RO enforcement at open time.
    let rev_fid = client
        .walk(&["doc", "revision"])
        .expect("wire")
        .expect("walk");
    let err = client
        .call(ApRequest::Open {
            fid: rev_fid,
            mode: OpenMode::Write,
        })
        .expect("wire")
        .expect_err("write open on RO file must fail");
    assert_eq!(err, ErrorCode::NoAccess);
    client
        .call(ApRequest::Clunk { fid: rev_fid })
        .expect("wire")
        .expect("clunk");

    let create_fid = client.alloc_fid();
    let create_err = client
        .call(ApRequest::Create {
            fid: Fid::ROOT,
            newfid: create_fid,
            name: "injected".to_owned(),
            kind: FileKind::File,
        })
        .expect("wire")
        .expect_err("create must be unsupported");
    assert_eq!(create_err, ErrorCode::Unsupported);

    // 3. Initial revision is 0 and journal is empty.
    assert_eq!(
        client
            .read_path(&["doc", "revision"])
            .expect("wire")
            .expect("read rev"),
        b"0\n"
    );
    assert!(
        client
            .read_path(&["journal"])
            .expect("wire")
            .expect("read journal")
            .is_empty()
    );

    // 4. Create a 20x10x10 plate and cut a radius-3 through hole via /ctl.
    let create_bytes = client
        .write_and_read(
            &["ctl"],
            br#"{"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5},"if_revision":0}"#,
        )
        .expect("wire")
        .expect("ctl create");
    let create_resp: serde_json::Value = serde_json::from_slice(&create_bytes).expect("json");
    assert_eq!(create_resp["ok"], true);
    assert_eq!(create_resp["result"]["id"], "f1");

    let hole_bytes = client
        .write_and_read(
            &["ctl"],
            br#"{"id":"doc.cut_hole","params":{"id":"f1","radius":3},"if_revision":1}"#,
        )
        .expect("wire")
        .expect("ctl hole");
    let hole_resp: serde_json::Value = serde_json::from_slice(&hole_bytes).expect("json");
    assert_eq!(hole_resp["ok"], true);

    assert_eq!(
        client
            .read_path(&["doc", "revision"])
            .expect("wire")
            .expect("read rev"),
        b"2\n"
    );

    // 5. Read /doc/report.json and verify closed-form volume (2000 - 90*pi ≈ 1717.2567).
    let report_bytes = client
        .read_path(&["doc", "report.json"])
        .expect("wire")
        .expect("read report");
    let report: serde_json::Value = serde_json::from_slice(&report_bytes).expect("report json");
    let volume = report["volume"].as_f64().expect("numeric report volume");
    let expected = 2000.0 - 90.0 * std::f64::consts::PI;
    assert!(
        (volume - expected).abs() < 1e-2,
        "unexpected volume {volume}"
    );

    // 6. Stale if_revision refuses without mutating.
    let stale_bytes = client
        .write_and_read(
            &["ctl"],
            br#"{"id":"doc.create_body","params":{"width":40},"if_revision":1}"#,
        )
        .expect("wire")
        .expect("ctl stale");
    let stale_resp: serde_json::Value = serde_json::from_slice(&stale_bytes).expect("json");
    assert_eq!(stale_resp["ok"], false);
    assert_eq!(stale_resp["error"]["kind"], "stale_revision");
    assert_eq!(
        client
            .read_path(&["doc", "revision"])
            .expect("wire")
            .expect("read rev"),
        b"2\n"
    );

    // 7. Failing plan rolls back cleanly via /plan/run.
    let plan_bytes = client
        .write_and_read(
            &["plan", "run"],
            br#"{"steps":[{"id":"doc.create_body","params":{"width":5,"height":5,"below":1,"above":1}},{"id":"doc.cut_hole","params":{"id":"missing-body","radius":1}}],"if_revision":2}"#,
        )
        .expect("wire")
        .expect("plan run");
    let plan_resp: serde_json::Value = serde_json::from_slice(&plan_bytes).expect("plan json");
    assert_eq!(plan_resp["ok"], false);
    assert_eq!(plan_resp["rolled_back"], true);
    assert_eq!(plan_resp["failed_at"], 1);

    // 8. /view/capture.png returns PNG bytes (or Unsupported if headless host has no GPU adapter)
    //    and never advances revision.
    let rev_before_capture = client
        .read_path(&["doc", "revision"])
        .expect("wire")
        .expect("read rev");
    match client.read_path(&["view", "capture.png"]).expect("wire") {
        Ok(png) => {
            assert!(
                png.starts_with(b"\x89PNG\r\n\x1a\n"),
                "capture.png must begin with PNG signature"
            );
        }
        Err(ErrorCode::Unsupported) => {}
        Err(other) => panic!("unexpected capture.png error: {other:?}"),
    }
    let rev_after_capture = client
        .read_path(&["doc", "revision"])
        .expect("wire")
        .expect("read rev");
    assert_eq!(rev_before_capture, rev_after_capture);

    // 9. /journal contains chronological JSONL entries for the 4 calls above.
    let journal = String::from_utf8(
        client
            .read_path(&["journal"])
            .expect("wire")
            .expect("read journal"),
    )
    .expect("utf8");
    let lines: Vec<&str> = journal.lines().collect();
    assert_eq!(lines.len(), 4);
    let seqs: Vec<u64> = lines
        .iter()
        .map(|l| {
            serde_json::from_str::<serde_json::Value>(l).expect("json")["sequence"]
                .as_u64()
                .expect("seq")
        })
        .collect();
    assert_eq!(seqs, vec![1, 2, 3, 4]);

    // 10. Stat reports writable accurately.
    let ctl_stat = client.stat_path(&["ctl"]).expect("wire").expect("stat ctl");
    assert!(ctl_stat.writable);
    let rev_stat = client
        .stat_path(&["doc", "revision"])
        .expect("wire")
        .expect("stat rev");
    assert!(!rev_stat.writable);

    drop(client);
    handle.join().expect("server thread");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unix_socket_ap_enforces_root_allow_ceiling_on_ctl_and_plan_run() {
    let dir = scratch_dir();
    let sock_dir = dir.join("run");
    let allowed = dir.join("allowed");
    let sub = allowed.join("sub");
    std::fs::create_dir_all(&sub).expect("create allowed/sub");
    let server = ApServer::open_in(&sock_dir).expect("open cadio.ap.sock");
    let sock_path = server.socket().to_path_buf();
    let allowed_for_server = allowed.clone();

    let handle = thread::spawn(move || {
        let mut fs = CadioApFs::new(Host::new()).with_allow_paths(vec![allowed_for_server]);
        server.serve_one(&mut fs).expect("serve client");
    });

    let mut client = ApClient::connect(&sock_path).expect("connect cadio.ap.sock");

    // 1. `/ctl` rejects widening `allow_paths` to `/etc` or `/`.
    for bad_allow in ["/etc", "/"] {
        let payload = serde_json::json!({
            "id": "doc.save",
            "params": { "path": "/etc/cadio-ap-ctl-escape.cadio" },
            "allow_paths": [bad_allow],
        });
        let raw = client
            .write_and_read(&["ctl"], payload.to_string().as_bytes())
            .expect("wire")
            .expect("ctl response");
        let resp: serde_json::Value = serde_json::from_slice(&raw).expect("json");
        assert_eq!(resp["ok"], false, "{resp}");
        assert_eq!(resp["error"]["kind"], "path_refused", "{resp}");
    }

    // 2. `/plan/run` rejects widening `plan.allow_paths` to `/etc` or `/`.
    for bad_allow in ["/etc", "/"] {
        let payload = serde_json::json!({
            "steps": [{ "id": "doc.save", "params": { "path": "/etc/cadio-ap-plan-escape.cadio" } }],
            "allow_paths": [bad_allow],
        });
        let raw = client
            .write_and_read(&["plan", "run"], payload.to_string().as_bytes())
            .expect("wire")
            .expect("plan response");
        let resp: serde_json::Value = serde_json::from_slice(&raw).expect("json");
        assert_eq!(resp["ok"], false, "{resp}");
        assert_eq!(resp["error"]["kind"], "path_refused", "{resp}");
    }

    // 3. Narrowing to `allowed/sub` succeeds on both `/ctl` and `/plan/run`.
    let ctl_save = sub.join("from-ctl.cadio");
    let ctl_ok = client
        .write_and_read(
            &["ctl"],
            serde_json::json!({
                "id": "doc.save",
                "params": { "path": ctl_save.display().to_string() },
                "allow_paths": [sub.display().to_string()],
            })
            .to_string()
            .as_bytes(),
        )
        .expect("wire")
        .expect("ctl save");
    let ctl_resp: serde_json::Value = serde_json::from_slice(&ctl_ok).expect("json");
    assert_eq!(ctl_resp["ok"], true, "{ctl_resp}");
    assert!(ctl_save.exists());

    let plan_save = sub.join("from-plan.cadio");
    let plan_ok = client
        .write_and_read(
            &["plan", "run"],
            serde_json::json!({
                "steps": [{ "id": "doc.save", "params": { "path": plan_save.display().to_string() } }],
                "allow_paths": [sub.display().to_string()],
            })
            .to_string()
            .as_bytes(),
        )
        .expect("wire")
        .expect("plan save");
    let plan_resp: serde_json::Value = serde_json::from_slice(&plan_ok).expect("json");
    assert_eq!(plan_resp["ok"], true, "{plan_resp}");
    assert!(plan_save.exists());

    drop(client);
    handle.join().expect("server thread");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn alan_host_serve_mounts_cadio_ap_and_executes_modeling_loop() {
    let Some(alan_bin) = std::env::var_os("ALAN_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    else {
        eprintln!("skipping real alan host serve E2E test: set ALAN_BIN to a built alan binary");
        return;
    };

    let dir = scratch_dir();
    let sock_dir = dir.join("run");
    let state_dir = dir.join("alan-state");
    std::fs::create_dir_all(&state_dir).expect("create state dir");

    let server = ApServer::open_in(&sock_dir).expect("open cadio.ap.sock");
    let sock_path = server.socket().to_path_buf();
    let handle = thread::spawn(move || {
        let mut fs = CadioApFs::new(Host::new());
        let _ = server.serve_one(&mut fs);
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let config = alan_app_sdk::AlanRuntimeConfig::for_app("cadio")
            .with_state_dir(&state_dir)
            .with_mount("/mnt/cadio", &sock_path, alan_app_sdk::MountAccess::ReadWrite)
            .with_explicit_alan(&alan_bin)
            .with_ephemeral(true);

        let runtime = alan_app_sdk::AlanRuntime::spawn(config)
            .await
            .expect("spawn alan host serve with /mnt/cadio mount");
        let client = runtime.client();

        // 1. Read initial revision via Alan's mounted /mnt/cadio namespace.
        let rev0 = client
            .read_file("/mnt/cadio/doc/revision")
            .await
            .expect("read /mnt/cadio/doc/revision");
        assert_eq!(rev0, b"0\n");

        // 2. Execute a two-step modeling plan pinned to if_revision: 0 via /mnt/cadio/plan/run.
        let plan = br#"{"steps":[{"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},{"id":"doc.cut_hole","params":{"id":"f1","radius":3}}],"if_revision":0}"#;
        client
            .write_file("/mnt/cadio/plan/run", plan)
            .await
            .expect("write /mnt/cadio/plan/run");

        // 3. Verify revision advanced to 2 and report.json carries the closed-form volume.
        let rev2 = client
            .read_file("/mnt/cadio/doc/revision")
            .await
            .expect("read revision after plan");
        assert_eq!(rev2, b"2\n");

        let report_bytes = client
            .read_file("/mnt/cadio/doc/report.json")
            .await
            .expect("read /mnt/cadio/doc/report.json");
        let report: serde_json::Value =
            serde_json::from_slice(&report_bytes).expect("valid report JSON");
        let volume = report["volume"].as_f64().expect("numeric report volume");
        let expected = 2000.0 - 90.0 * std::f64::consts::PI;
        assert!(
            (volume - expected).abs() < 1e-2,
            "unexpected volume {volume}"
        );

        // 4. Verify /mnt/cadio/view/capture.png returns a valid PNG without mutating revision.
        match client.read_file("/mnt/cadio/view/capture.png").await {
            Ok(png) => assert!(
                png.starts_with(b"\x89PNG\r\n\x1a\n"),
                "capture.png must begin with PNG signature"
            ),
            Err(err) => {
                let msg = err.to_string();
                assert!(
                    msg.contains("unsupported"),
                    "unexpected capture.png error: {msg}"
                );
            }
        }
        assert_eq!(
            client
                .read_file("/mnt/cadio/doc/revision")
                .await
                .expect("rev after capture"),
            b"2\n"
        );

        // 5. Stale if_revision on /mnt/cadio/ctl must not mutate revision.
        client
            .write_file(
                "/mnt/cadio/ctl",
                br#"{"id":"doc.create_body","params":{"width":99},"if_revision":0}"#,
            )
            .await
            .expect("write stale /mnt/cadio/ctl");
        assert_eq!(
            client
                .read_file("/mnt/cadio/doc/revision")
                .await
                .expect("rev after stale ctl"),
            b"2\n"
        );
        let ctl_resp: serde_json::Value = serde_json::from_slice(
            &client
                .read_file("/mnt/cadio/ctl")
                .await
                .expect("read /mnt/cadio/ctl last response"),
        )
        .expect("valid ctl JSON");
        assert_eq!(ctl_resp["ok"], false);
        assert_eq!(ctl_resp["error"]["kind"], "stale_revision");

        // 6. Verify /mnt/cadio/journal recorded the plan.run and stale ctl calls.
        let journal = String::from_utf8(
            client
                .read_file("/mnt/cadio/journal")
                .await
                .expect("read /mnt/cadio/journal"),
        )
        .expect("utf8 journal");
        let entries: Vec<serde_json::Value> = journal
            .lines()
            .map(|l| serde_json::from_str(l).expect("journal json"))
            .collect();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["command"], "plan.run");
        assert_eq!(entries[1]["command"], "doc.create_body");
        assert_eq!(entries[1]["kind"], "stale_revision");

        runtime.shutdown().await.expect("shutdown alan host serve");
    });

    handle.join().expect("server thread");
    let _ = std::fs::remove_dir_all(&dir);
}

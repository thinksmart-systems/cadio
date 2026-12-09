//! 4-channel equivalence: the exact same non-trivial modeling, inspection, undo/redo, and export
//! sequence executed through:
//!   1. CLI batch (`cadio run <plan.json>`)
//!   2. Headless Unix socket daemon (`cadio agent serve`)
//!   3. MCP JSON-RPC (`cadio mcp --headless`)
//!   4. Desktop `Shell` window channel (`agent.listen` over its Unix socket)
//!
//! Asserts identical revisions, geometry/mass properties, result payloads, and exported files.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::agent::{self, Request};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("cadio-equiv-{tag}-{}-{nanos}", std::process::id()));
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

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Debug)]
struct ChannelRun {
    step_results: Vec<Value>,
    final_document: Value,
    report: Value,
    measure: Value,
    program: Value,
    stl_bytes: Vec<u8>,
    step_bytes: Vec<u8>,
    svg_bytes: Vec<u8>,
}

fn build_steps(export_dir: &Path) -> Vec<(String, Value)> {
    vec![
        (
            "doc.create_body".to_owned(),
            json!({ "width": 30.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
        ),
        (
            "doc.fillet".to_owned(),
            json!({ "id": "f1", "radius": 1.5 }),
        ),
        (
            "doc.cut_hole".to_owned(),
            json!({ "id": "f1", "radius": 4.0 }),
        ),
        (
            "doc.create_cylinder".to_owned(),
            json!({ "radius": 5.0, "height": 10.0 }),
        ),
        ("doc.undo".to_owned(), json!({})),
        ("doc.redo".to_owned(), json!({})),
        ("doc.delete_feature".to_owned(), json!({ "id": "f2" })),
        (
            "select.entity".to_owned(),
            json!({ "entity": "f1", "additive": false }),
        ),
        ("observe.measure".to_owned(), json!({})),
        ("observe.report".to_owned(), json!({})),
        ("observe.document".to_owned(), json!({})),
        ("observe.program".to_owned(), json!({})),
        (
            "doc.export_stl".to_owned(),
            json!({ "id": "f1", "path": export_dir.join("part.stl").display().to_string(), "binary": false }),
        ),
        (
            "doc.export_step".to_owned(),
            json!({ "id": "f1", "path": export_dir.join("part.step").display().to_string() }),
        ),
        (
            "doc.export_svg".to_owned(),
            json!({ "id": "f1", "path": export_dir.join("part.svg").display().to_string(), "view": "iso" }),
        ),
    ]
}

fn normalize_export_result(value: &Value) -> Value {
    let mut normalized = value.clone();
    if let Some(obj) = normalized.as_object_mut()
        && let Some(path) = obj.get("path").and_then(Value::as_str)
    {
        let file = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_owned();
        obj.insert("path".to_owned(), json!(file));
    }
    normalized
}

fn run_cli_batch(dir: &Path) -> ChannelRun {
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).expect("data dir");
    let steps = build_steps(dir);
    let plan_json = json!({
        "steps": steps.iter().map(|(id, params)| json!({ "id": id, "params": params })).collect::<Vec<_>>(),
        "allow_paths": [dir.display().to_string()],
    });
    let plan_path = dir.join("plan.json");
    std::fs::write(
        &plan_path,
        serde_json::to_string_pretty(&plan_json).unwrap(),
    )
    .expect("write plan");

    let output = Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args(["run", &plan_path.display().to_string()])
        .current_dir(dir)
        .env("CADIO_DATA_HOME", &data_dir)
        .output()
        .expect("run cadio run");
    assert!(
        output.status.success(),
        "cadio run failed ({}): stdout={}, stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report_json: Value = serde_json::from_slice(&output.stdout).expect("cadio run stdout JSON");
    assert_eq!(report_json["ok"], json!(true), "{report_json}");
    let step_results: Vec<Value> = report_json["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .map(|s| normalize_export_result(&s["result"]))
        .collect();

    ChannelRun {
        measure: step_results[8].clone(),
        report: step_results[9].clone(),
        final_document: step_results[10].clone(),
        program: step_results[11].clone(),
        step_results,
        stl_bytes: std::fs::read(dir.join("part.stl")).expect("read part.stl"),
        step_bytes: std::fs::read(dir.join("part.step")).expect("read part.step"),
        svg_bytes: std::fs::read(dir.join("part.svg")).expect("read part.svg"),
    }
}

fn run_agent_serve(dir: &Path) -> ChannelRun {
    let agent_dir = dir.join("agent");
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).expect("data dir");
    let child = Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args(["agent", "serve"])
        .current_dir(dir)
        .env("CADIO_AGENT_DIR", &agent_dir)
        .env("CADIO_DATA_HOME", &data_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cadio agent serve");
    let _guard = ChildGuard(child);

    let socket = agent_dir.join("agent.sock");
    let token_path = agent_dir.join("agent.token");
    for _ in 0..600 {
        if agent::channel::listening(&socket) && token_path.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        agent::channel::listening(&socket),
        "agent serve socket never became ready"
    );
    let token = std::fs::read_to_string(&token_path)
        .expect("read token")
        .trim()
        .to_owned();

    let mut step_results = Vec::new();
    for (id, params) in build_steps(dir) {
        let resp = agent::channel::call(
            &socket,
            &Request {
                id: id.clone(),
                params,
                token: token.clone(),
                if_revision: None,
                allow_paths: vec![dir.to_path_buf()],
            },
        )
        .unwrap_or_else(|e| panic!("socket call `{id}` failed: {e}"));
        assert!(resp.ok, "socket `{id}` refused: {resp:?}");
        step_results.push(normalize_export_result(&resp.result.unwrap()));
    }

    ChannelRun {
        measure: step_results[8].clone(),
        report: step_results[9].clone(),
        final_document: step_results[10].clone(),
        program: step_results[11].clone(),
        step_results,
        stl_bytes: std::fs::read(dir.join("part.stl")).expect("read part.stl"),
        step_bytes: std::fs::read(dir.join("part.step")).expect("read part.step"),
        svg_bytes: std::fs::read(dir.join("part.svg")).expect("read part.svg"),
    }
}

fn run_mcp_headless(dir: &Path) -> ChannelRun {
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).expect("data dir");
    let mut child = Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args(["mcp", "--headless", "--allow", &dir.display().to_string()])
        .current_dir(dir)
        .env("CADIO_DATA_HOME", &data_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cadio mcp");

    let mut stdin = child.stdin.take().expect("mcp stdin");
    let stdout = child.stdout.take().expect("mcp stdout");
    let mut reader = BufReader::new(stdout);

    let mut rpc = |id: Option<u64>, method: &str, params: Value| -> Option<Value> {
        let msg = match id {
            Some(req_id) => {
                json!({ "jsonrpc": "2.0", "id": req_id, "method": method, "params": params })
            }
            None => json!({ "jsonrpc": "2.0", "method": method, "params": params }),
        };
        writeln!(stdin, "{msg}").expect("write mcp");
        stdin.flush().expect("flush mcp");
        id?;
        let mut line = String::new();
        reader.read_line(&mut line).expect("read mcp response");
        Some(serde_json::from_str(line.trim()).expect("mcp response JSON"))
    };

    let init = rpc(
        Some(1),
        "initialize",
        json!({ "protocolVersion": "2025-06-18" }),
    )
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], json!("cadio"));
    rpc(None, "notifications/initialized", json!({}));

    let mut step_results = Vec::new();
    for (idx, (cmd_id, params)) in build_steps(dir).into_iter().enumerate() {
        let resp = rpc(
            Some(10 + idx as u64),
            "tools/call",
            json!({ "name": cmd_id, "arguments": params }),
        )
        .unwrap();
        let res = &resp["result"];
        assert_eq!(
            res["isError"],
            json!(false),
            "mcp `{cmd_id}` returned error: {resp}"
        );
        step_results.push(normalize_export_result(&res["structuredContent"]));
    }

    drop(stdin);
    let status = child.wait().expect("wait mcp");
    assert!(status.success(), "mcp exited {status}");

    ChannelRun {
        measure: step_results[8].clone(),
        report: step_results[9].clone(),
        final_document: step_results[10].clone(),
        program: step_results[11].clone(),
        step_results,
        stl_bytes: std::fs::read(dir.join("part.stl")).expect("read part.stl"),
        step_bytes: std::fs::read(dir.join("part.step")).expect("read part.step"),
        svg_bytes: std::fs::read(dir.join("part.svg")).expect("read part.svg"),
    }
}

fn run_shell_window(cx: &mut TestAppContext, dir: &Path) -> ChannelRun {
    let agent_dir = dir.join("agent");
    let (view, visual) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::new(window, cx);
        shell.set_agent_directory(agent_dir.clone());
        shell.set_frame_pump(false);
        shell
    });
    visual.update(|window, cx| window.render_frame(cx));

    visual.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("agent.listen", json!({}), cx).expect("listen")
        })
    });

    let socket = agent_dir.join("agent.sock");
    let token_path = agent_dir.join("agent.token");
    for _ in 0..200 {
        visual.update(|window, cx| window.render_frame(cx));
        if agent::channel::listening(&socket) && token_path.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(agent::channel::listening(&socket), "window socket ready");
    let token = std::fs::read_to_string(&token_path)
        .expect("token")
        .trim()
        .to_owned();

    let steps = build_steps(dir);
    let export_dir = dir.to_path_buf();
    let socket_c = socket.clone();
    let client = std::thread::spawn(move || {
        let mut out = Vec::new();
        for (id, params) in steps {
            let resp = agent::channel::call(
                &socket_c,
                &Request {
                    id: id.clone(),
                    params,
                    token: token.clone(),
                    if_revision: None,
                    allow_paths: vec![export_dir.clone()],
                },
            )
            .unwrap_or_else(|e| panic!("window socket `{id}` failed: {e}"));
            assert!(resp.ok, "window `{id}` refused: {resp:?}");
            out.push(normalize_export_result(&resp.result.unwrap()));
        }
        out
    });

    for _ in 0..1000 {
        visual.update(|window, cx| window.render_frame(cx));
        if client.is_finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(client.is_finished(), "window answered all requests");
    let step_results = client.join().expect("client thread");

    visual.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("agent.close", json!({}), cx).expect("close")
        })
    });
    for _ in 0..100 {
        visual.update(|window, cx| window.render_frame(cx));
        if !socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    ChannelRun {
        measure: step_results[8].clone(),
        report: step_results[9].clone(),
        final_document: step_results[10].clone(),
        program: step_results[11].clone(),
        step_results,
        stl_bytes: std::fs::read(dir.join("part.stl")).expect("read part.stl"),
        step_bytes: std::fs::read(dir.join("part.step")).expect("read part.step"),
        svg_bytes: std::fs::read(dir.join("part.svg")).expect("read part.svg"),
    }
}

#[gpui_kit::test]
fn all_four_channels_produce_identical_revisions_geometry_results_and_exports(
    cx: &mut TestAppContext,
) {
    let tmp = TempDirGuard::new("4ch");
    let d1 = tmp.path("cli_run");
    let d2 = tmp.path("agent_serve");
    let d3 = tmp.path("mcp");
    let d4 = tmp.path("window");
    for d in [&d1, &d2, &d3, &d4] {
        std::fs::create_dir_all(d).expect("channel dir");
    }

    let r_cli = run_cli_batch(&d1);
    let r_sock = run_agent_serve(&d2);
    let r_mcp = run_mcp_headless(&d3);
    let r_win = run_shell_window(cx, &d4);

    let runs = [
        ("agent_serve", &r_sock),
        ("mcp", &r_mcp),
        ("shell_window", &r_win),
    ];

    for (name, run) in runs {
        assert_eq!(
            run.step_results.len(),
            r_cli.step_results.len(),
            "{name} step count mismatch"
        );
        for (idx, (a, b)) in run
            .step_results
            .iter()
            .zip(r_cli.step_results.iter())
            .enumerate()
        {
            assert_eq!(a, b, "{name} step[{idx}] result diverged from cli_run");
        }
        assert_eq!(
            run.final_document, r_cli.final_document,
            "{name} final observe.document diverged"
        );
        assert_eq!(run.report, r_cli.report, "{name} observe.report diverged");
        assert_eq!(
            run.measure, r_cli.measure,
            "{name} observe.measure diverged"
        );
        assert_eq!(
            run.program, r_cli.program,
            "{name} observe.program diverged"
        );
        assert_eq!(
            run.stl_bytes, r_cli.stl_bytes,
            "{name} exported part.stl bytes diverged"
        );
        assert_eq!(
            run.step_bytes, r_cli.step_bytes,
            "{name} exported part.step bytes diverged"
        );
        assert_eq!(
            run.svg_bytes, r_cli.svg_bytes,
            "{name} exported part.svg bytes diverged"
        );
    }

    assert_eq!(r_cli.final_document["revision"], json!(8));
    assert_eq!(r_cli.report["bodies"], json!(1));
    assert!(r_cli.report["volume"].as_f64().unwrap() > 5000.0);
    assert!(!r_cli.stl_bytes.is_empty());
    assert!(String::from_utf8_lossy(&r_cli.step_bytes).contains("ISO-10303-21"));
    assert!(String::from_utf8_lossy(&r_cli.svg_bytes).contains("<svg"));
}

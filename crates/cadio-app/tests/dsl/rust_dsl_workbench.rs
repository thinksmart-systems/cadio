//! Public-interface integration tests for bidirectional Rust DSL lifting, Source dual-mode
//! workbench (`Program` / `Rust DSL`), picker `Cadio.toml` detection, and `cadio init --from`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "cadio-rust-dsl-wb-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn observe_rust_dsl_projects_complete_and_honest_partial_documents() {
    let mut app = super::mounted();

    let f1 = app
        .call(
            "doc.create_body",
            json!({ "width": 50.0, "height": 30.0, "below": 2.0, "above": 8.0 }),
        )
        .expect("create_body");
    let f1_id = f1["id"].as_str().expect("id").to_owned();
    app.call("doc.fillet", json!({ "id": f1_id, "radius": 2.0 }))
        .expect("fillet");

    let complete = app.call("observe.rust_dsl", json!({})).expect("rust dsl");
    assert_eq!(complete["complete"], json!(true));
    assert_eq!(complete["project_backed"], json!(false));
    assert_eq!(complete["unlifted"], json!([]));
    let src = complete["source"].as_str().expect("source string");
    assert!(src.contains("Part::new("));
    assert!(src.contains(&format!(".box_(\"{f1_id}\", 50.0, 30.0, 2.0, 8.0)")));
    assert!(src.contains(".fillet("));
    assert!(src.contains(&format!("\"{f1_id}\", 2.0)")));
    assert!(!src.contains("body_command("));
    assert!(!src.contains("Command::Fillet"));

    let benchmark = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/benchmarks/nema17_bracket.cadio");
    let text = std::fs::read_to_string(&benchmark).expect("read benchmark");
    app.call("doc.load_text", json!({ "text": text }))
        .expect("load nema17");
    let nema = app.call("observe.rust_dsl", json!({})).expect("nema17 dsl");
    assert_eq!(nema["complete"], json!(true));
    assert_eq!(nema["unlifted"], json!([]));
    let nema_src = nema["source"].as_str().expect("nema17 source");
    assert!(nema_src.contains("Sketch::on(Plane::XY)"));
    assert!(nema_src.contains(".constrain(|c| {"));
    assert!(nema_src.contains(".fillet(\"h3\", \"f1\", 1.5)"));
    assert!(
        nema_src.contains(".box_named(\"f2\", \"NEMA-17 Pilot Faceplate\", 42.3, 42.3, 2.5, 2.5)")
    );
    assert!(nema_src.contains(".cut_hole(\"h5\", \"f2\", 11.0)"));
    assert!(nema_src.contains(
        ".place_feature(\"h6\", \"f2\", Placement::at(mm(-2.5), mm(27.15), mm(0.0)).rolled(90.0))"
    ));
    assert!(nema_src.contains(".cylinder_named(\"f3\", \"M3x10 Mounting Bolt\", 1.5, 10.0)"));
    assert!(nema_src.contains(".hide(\"h8\", \"f3\", true)"));
    assert!(nema_src.contains("Assembly::new"));
    assert!(!nema_src.contains("// unlifted:"));
    assert!(!nema_src.contains("Command::CreateProfile"));
    assert!(!nema_src.contains("CreateBodyParams"));
    assert!(!nema_src.contains("arcs: Vec::new()"));

    // Genuine partial/unlifted document reports `complete: false` and explicit `unlifted` entries.
    app.call("doc.new", json!({ "discard": true }))
        .expect("new doc");
    let base = app
        .call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "below": 2.0, "above": 6.0 }),
        )
        .expect("create partial base");
    let base_id = base["id"].as_str().expect("base id").to_owned();
    app.call(
        "doc.set_suppressed",
        json!({ "id": base_id, "suppressed": true }),
    )
    .expect("suppress feature");
    let partial = app
        .call("observe.rust_dsl", json!({}))
        .expect("partial dsl");
    assert_eq!(partial["complete"], json!(false));
    let unlifted = partial["unlifted"].as_array().expect("unlifted array");
    assert!(
        unlifted
            .iter()
            .any(|item| item["command"] == json!("doc.set_suppressed")),
        "expected doc.set_suppressed reported unlifted: {unlifted:?}"
    );
    let partial_src = partial["source"].as_str().expect("partial source");
    assert!(partial_src.contains(&format!(".box_(\"{base_id}\", 30.0, 20.0, 2.0, 6.0)")));
    assert!(partial_src.contains("// unlifted:"));
}

#[test]
fn cli_init_from_scaffolds_a_project_the_native_workbench_can_open_after_trust() {
    let scratch = temp_dir("init-and-picker");
    let doc_path = scratch.join("box.cadio");
    let project_dir = scratch.join("box_design");
    let data_home = scratch.join("data");
    std::fs::create_dir_all(&data_home).expect("data home");

    let mut app = super::mounted();
    app.call(
        "doc.create_body",
        json!({ "width": 44.0, "height": 22.0, "below": 3.0, "above": 7.0 }),
    )
    .expect("create body");
    for (command, params) in [
        ("doc.set_parameter", json!({"name":"span","expr":"44"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"standard","parameters":{"span":44}}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"wide.2","parameters":{"span":70},"description":"机座 #2 | \"宽\"\n电机"}),
        ),
        ("doc.activate_configuration", json!({"name":"wide.2"})),
        // Only the two configured widths are manufacturable.
        ("doc.set_parameter", json!({"name":"span","expr":"0"})),
    ] {
        app.call(command, params).unwrap();
    }
    let table = app.call("observe.configurations", json!({})).unwrap();
    app.call("doc.save", json!({ "path": doc_path.to_string_lossy() }))
        .expect("save .cadio");

    let out = Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args([
            "init",
            &project_dir.to_string_lossy(),
            "--from",
            &doc_path.to_string_lossy(),
        ])
        .env("CADIO_DATA_HOME", &data_home)
        .output()
        .expect("run cadio init --from");
    assert!(
        out.status.success(),
        "cadio init --from failed: stdout={:?} stderr={:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(project_dir.join("Cadio.toml").is_file());
    assert!(project_dir.join("Cargo.toml").is_file());
    assert!(project_dir.join("src/lib.rs").is_file());
    assert!(project_dir.join("src/bin/design.rs").is_file());
    assert!(String::from_utf8_lossy(&out.stderr).is_empty());

    let mut native = cadio_app::shell_nsh::state::Workbench::new();
    assert!(
        native
            .call("design.open", json!({"path":project_dir}))
            .is_err()
    );
    native
        .call(
            "design.open",
            json!({"path":project_dir,"trust_builder":true,"cache":scratch.join("body-cache")}),
        )
        .unwrap();
    let design = native.call("observe.design", json!({})).unwrap().result;
    assert_ne!(design["status"], "run_failed", "{design}");
    assert!(
        !design["parts"]
            .as_array()
            .expect("project parts")
            .is_empty(),
        "{design}"
    );
    assert_eq!(
        native
            .call("observe.configurations", json!({}))
            .unwrap()
            .result,
        table
    );
    assert_eq!(
        native.call("observe.report", json!({})).unwrap().result["volume"],
        15400.
    );
    let manifest = project_dir.join("Cadio.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace(
            "active_configuration = \"wide.2\"",
            "active_configuration = \"standard\"",
        ),
    )
    .unwrap();
    native
        .call("design.open", json!({"path": project_dir}))
        .unwrap();
    assert_eq!(
        native.call("observe.report", json!({})).unwrap().result["volume"],
        9680.
    );
    // The inactive wide row fails even though the selected standard row passes.
    let source = project_dir.join("src/lib.rs");
    let text = std::fs::read_to_string(&source).unwrap();
    let end = text.rfind('}').unwrap();
    std::fs::write(&source,format!("{}        .rule(cadio_design::Rule::Mass {{ max_grams: 12.0, density: Some(0.001) }})\n}}\n",&text[..end])).unwrap();
    native
        .call("design.open", json!({"path":project_dir}))
        .unwrap();
    let report = native.call("observe.design", json!({})).unwrap().result;
    assert_eq!(report["status"], "findings", "{report}");
    let findings = report["findings"].as_array().unwrap();
    for (name, outcome) in [("standard", "ok"), ("wide.2", "FAIL")] {
        assert!(
            findings.iter().any(|row| row["kind"] == "sku"
                && row["value"] == name
                && row["outcome"] == outcome),
            "{report}"
        );
    }
    assert_eq!(
        native.call("observe.report", json!({})).unwrap().result["volume"],
        9680.
    );
    assert!(!project_dir.join("out").exists());
    let deliver = || {
        let target = cadio_app::session::design::shared_build_dir().unwrap();
        let _lock = cadio_app::session::design::BuilderLock::take(&target).unwrap();
        Command::new("cargo")
            .args(["run", "-q", "--bin", "design", "--", "export"])
            .current_dir(&project_dir)
            .env("CARGO_TARGET_DIR", target)
            .output()
            .unwrap()
    };
    let failed = deliver();
    assert_eq!(
        failed.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&failed.stderr)
    );
    assert!(!project_dir.join("out").exists());
    std::fs::write(&source, text).unwrap();
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace(
            "[export]",
            "[export]\nformats = [\"step\", \"svg\", \"pdf\"]",
        ),
    )
    .unwrap();
    let done = deliver();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    for (name, volume) in [("standard", 9680.), ("wide.2", 15400.)] {
        let dir = project_dir.join("out").join(name);
        let bill: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("bom.json")).unwrap()).unwrap();
        assert_eq!(bill["configuration"], name);
        assert_eq!(bill["total_volume"], volume);
        let id = bill["rows"][0]["definition"].as_str().unwrap();
        for ext in ["pdf", "svg", "step"] {
            assert!(dir.join(format!("{id}.{ext}")).is_file());
        }
    }
    std::fs::remove_dir_all(scratch).unwrap();
}

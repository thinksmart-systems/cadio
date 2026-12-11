//! Public-interface integration tests for bidirectional Rust DSL lifting, Source dual-mode
//! workbench (`Program` / `Rust DSL`), picker `Cadio.toml` detection, and `cadio init --from`.

use std::path::{Path, PathBuf};
use std::process::Command;

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    app_cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(
        gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(900.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(true, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(1.0);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), app_cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.render_frame(cx));
}

fn call(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    frame(visual);
    out
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    visual
        .update(|_, cx| handles::snapshot(cx))
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    visual
        .update(|_, cx| handles::snapshot(cx))
        .iter()
        .any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(h.x + h.width * 0.5),
        gpui_kit::px(h.y + h.height * 0.5),
    )
}

fn revision(visual: &mut VisualTestContext, handle: &gpui_kit::WindowHandle<Shell>) -> u64 {
    handle
        .update(visual, |shell, _, _| shell.session().revision())
        .expect("shell")
}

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

#[gpui_kit::test]
fn observe_rust_dsl_projects_complete_and_honest_partial_documents(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(app_cx);

    let f1 = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 50.0, "height": 30.0, "below": 2.0, "above": 8.0 }),
    )
    .expect("create_body");
    let f1_id = f1["id"].as_str().expect("id").to_owned();
    call(
        &mut visual,
        &handle,
        "doc.fillet",
        json!({ "id": f1_id, "radius": 2.0 }),
    )
    .expect("fillet");

    let complete = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("rust dsl");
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
    call(
        &mut visual,
        &handle,
        "doc.load_text",
        json!({ "text": text }),
    )
    .expect("load nema17");
    let nema = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("nema17 dsl");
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
    call(&mut visual, &handle, "doc.new", json!({ "discard": true })).expect("new doc");
    let base = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 30.0, "height": 20.0, "below": 2.0, "above": 6.0 }),
    )
    .expect("create partial base");
    let base_id = base["id"].as_str().expect("base id").to_owned();
    call(
        &mut visual,
        &handle,
        "doc.set_suppressed",
        json!({ "id": base_id, "suppressed": true }),
    )
    .expect("suppress feature");
    let partial = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("partial dsl");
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

#[gpui_kit::test]
fn source_pane_rust_dsl_mode_copy_hover_and_live_drag_scrub(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(app_cx);
    let body = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create box");
    let body_id = body["id"].as_str().expect("id").to_owned();

    // Open Source -> defaults to Program mode.
    call(&mut visual, &handle, "ui.toggle_text", json!({})).expect("open text pane");
    assert!(has_handle(&mut visual, "source:mode:program"));
    assert!(has_handle(&mut visual, "source:mode:rust"));
    assert!(has_handle(&mut visual, "source:line:1"));
    assert!(!has_handle(&mut visual, "source:copy_rust"));

    // Switch to Rust DSL mode.
    call(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "rust" }),
    )
    .expect("switch to rust mode");
    assert!(has_handle(&mut visual, "source:copy_rust"));
    assert!(has_handle(&mut visual, "source:rust:line:1"));

    // Header pills must fit inside the top strip of `panel:properties` without stacking/clipping.
    let dock = find_handle(&mut visual, "panel:properties");
    let insp_btn = find_handle(&mut visual, "inspector:tab:inspector");
    let rust_btn = find_handle(&mut visual, "source:mode:rust");
    let prog_btn = find_handle(&mut visual, "source:mode:program");
    let copy_btn_box = find_handle(&mut visual, "source:copy_rust");
    let split_btn = find_handle(&mut visual, "inspector:split");
    for btn in [&insp_btn, &rust_btn, &prog_btn, &copy_btn_box, &split_btn] {
        assert!(
            btn.y >= dock.y && btn.y + btn.height <= dock.y + 36.0 && btn.height <= 28.0,
            "header pill outside header strip: dock={dock:?} btn={btn:?}"
        );
    }
    assert!(
        insp_btn.x + insp_btn.width <= rust_btn.x && rust_btn.x + rust_btn.width <= prog_btn.x,
        "mode pills overlap: insp={insp_btn:?} rust={rust_btn:?} prog={prog_btn:?}"
    );
    assert!(
        (insp_btn.y - rust_btn.y).abs() <= 2.0
            && (rust_btn.y - prog_btn.y).abs() <= 2.0
            && (prog_btn.y - copy_btn_box.y).abs() <= 2.0
            && (copy_btn_box.y - split_btn.y).abs() <= 2.0,
        "header pills misaligned vertically: insp={insp_btn:?} rust={rust_btn:?} prog={prog_btn:?} copy={copy_btn_box:?} split={split_btn:?}"
    );

    let dsl = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("observe rust dsl");
    let rust_src = dsl["source"].as_str().expect("rust source");
    let feature_line = rust_src
        .lines()
        .enumerate()
        .find_map(|(i, line)| line.contains(".box_(").then_some(i + 1))
        .expect(".box_ line");

    // Clicking Copy writes lifted source to clipboard.
    let copy_btn = find_handle(&mut visual, "source:copy_rust");
    let copy_pt = centre(&copy_btn);
    visual.simulate_mouse_down(copy_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(copy_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard string");
    assert_eq!(copied, rust_src);

    // Hovering Rust DSL line preselects the 3D body without mutating revision.
    let rev0 = revision(&mut visual, &handle);
    let hover = call(
        &mut visual,
        &handle,
        "ui.source_hover",
        json!({ "line": feature_line }),
    )
    .expect("hover rust line");
    assert!(
        hover["entities"]
            .as_array()
            .expect("entities")
            .iter()
            .any(|v| v.as_str() == Some(body_id.as_str())),
        "expected hover on line {feature_line} to preselect `{body_id}`: {hover:?}"
    );
    assert_eq!(revision(&mut visual, &handle), rev0);

    // Dragging the first literal (`width = 20.0`) inside Rust DSL scrubs live then commits on release.
    let lit_handle = find_handle(
        &mut visual,
        &format!("source:rust:literal:{feature_line}:0"),
    );
    let start = centre(&lit_handle);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(start.x + gpui_kit::px(36.0), start.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    frame(&mut visual);
    assert_eq!(
        revision(&mut visual, &handle),
        rev0,
        "mid-drag scrub in Rust DSL mode must stay non-mutating"
    );
    visual.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(36.0), start.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);

    let rev1 = revision(&mut visual, &handle);
    assert!(rev1 > rev0, "mouse up must commit Rust DSL scrub");
    let updated = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("re-lifted");
    assert!(
        updated["source"]
            .as_str()
            .expect("updated src")
            .contains(&format!(".box_(\"{body_id}\", 20.75, 30.0, 5.0, 5.0)")),
        "expected re-lifted width 20.75, got: {}",
        updated["source"]
    );
}

#[gpui_kit::test]
fn cli_init_from_scaffolds_project_and_picker_opens_cadio_toml_dir(app_cx: &mut TestAppContext) {
    let scratch = temp_dir("init-and-picker");
    let doc_path = scratch.join("box.cadio");
    let project_dir = scratch.join("box_design");
    let data_home = scratch.join("data");
    std::fs::create_dir_all(&data_home).expect("data home");

    let (handle, mut visual) = open_shell_window(app_cx);
    call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 44.0, "height": 22.0, "below": 3.0, "above": 7.0 }),
    )
    .expect("create body");
    call(
        &mut visual,
        &handle,
        "doc.save",
        json!({ "path": doc_path.to_string_lossy() }),
    )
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

    // Open ui.picker with query set to a copy of the fixture project dir (with workspace
    // Cargo.lock for offline builds), click the DESIGN PROJECT entry, and confirm trusting it.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    let src_fixture = repo_root.join("fixtures/design/ereader");
    let fixture_dir = scratch.join("ereader_picker");
    std::fs::create_dir_all(fixture_dir.join("src/bin")).expect("fixture copy dir");
    let manifest = std::fs::read_to_string(src_fixture.join("Cargo.toml"))
        .expect("fixture Cargo.toml")
        .replace(
            "../../../crates/cadio-design",
            &repo_root.join("crates/cadio-design").display().to_string(),
        )
        .replace(
            "../../../crates/cadio-model",
            &repo_root.join("crates/cadio-model").display().to_string(),
        );
    std::fs::write(fixture_dir.join("Cargo.toml"), manifest).expect("write Cargo.toml");
    let workspace_lock = repo_root.join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, fixture_dir.join("Cargo.lock"));
    }
    std::fs::copy(
        src_fixture.join("Cadio.toml"),
        fixture_dir.join("Cadio.toml"),
    )
    .expect("copy Cadio.toml");
    std::fs::copy(
        src_fixture.join("src/lib.rs"),
        fixture_dir.join("src/lib.rs"),
    )
    .expect("copy lib.rs");
    std::fs::copy(
        src_fixture.join("src/bin/design.rs"),
        fixture_dir.join("src/bin/design.rs"),
    )
    .expect("copy design.rs");
    call(
        &mut visual,
        &handle,
        "ui.picker_query",
        json!({ "query": fixture_dir.to_string_lossy() }),
    )
    .expect("open picker with project dir");
    frame(&mut visual);
    let entry = find_handle(&mut visual, "picker:entry:0");
    let entry_pt = centre(&entry);
    visual.simulate_mouse_down(entry_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(entry_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    let confirm = find_handle(&mut visual, "confirm:trust_design");
    let confirm_pt = centre(&confirm);
    visual.simulate_mouse_down(confirm_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(confirm_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    let observed = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("observe");
    assert_eq!(observed["project_backed"], json!(true));
    assert!(
        observed["source"]
            .as_str()
            .expect("source")
            .contains("Part::new(\"frame\")")
    );
}

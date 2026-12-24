use cadio_app::{session::program::save, shell_nsh::state::Workbench};
use serde_json::json;

#[test]
fn program_scrubbing_previews_the_open_file_and_commits_one_undoable_change() {
    let mut b = Workbench::new();
    let id = b
        .call(
            "doc.create_body",
            json!({"above":10.,"below":5.,"width":8.,"height":8.}),
        )
        .unwrap()
        .result["id"]
        .clone();
    let tmp = super::tab_contract::TempDirGuard::new("src-draft");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let path = tmp.0.join("sample.cadio");
        b.call("doc.save", json!({"path":path})).unwrap();
        let text = save(b.session()).to_text();
        let line = text
            .lines()
            .position(|s| s.contains("doc.create_body"))
            .unwrap()
            + 1;
        let undo = b.session().undo_depth();
        let rev = b.session().revision();
        b.call("ui.source_mode", json!({"mode":"program"})).unwrap();
        assert_eq!(
            b.call("ui.source_hover", json!({"line":line}))
                .unwrap()
                .result["entities"],
            json!([id])
        );
        assert!(b.session().view().selection().picks().is_empty());
        let preview = json!({"line":line,"nth":0,"value":15.});
        b.call("ui.source_scrub", preview.clone()).unwrap();
        assert_eq!(b.session().revision(), rev);
        assert_eq!(b.session().undo_depth(), undo);
        assert_eq!(
            b.call("ui.escape", json!({})).unwrap().result["escaped"],
            "source_edit"
        );
        assert_eq!(save(b.session()).to_text(), text);
        b.call("ui.source_scrub", preview).unwrap();
        let changed = b.call("ui.source_scrub", json!({"commit":true})).unwrap();
        assert_eq!(changed.result["committed"], true);
        assert_eq!(b.session().undo_depth(), undo + 1);
        assert_eq!(b.session().path(), path.to_str());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        b.call("doc.undo", json!({})).unwrap();
        assert_eq!(save(b.session()).to_text(), text);
    });
}

#[test]
fn authored_rust_scrub_rewrites_only_the_owning_variable_and_undo_restores_source() {
    const RUST: &str = "use cadio_design::Part;\npub fn plate() -> Part {\n    let w = 10.0;\n    Part::new(\"plate\").box_(\"base\", w, 8.0, 2.0, 3.0)\n}\n";
    let mut b = Workbench::new();
    b.call("doc.apply_rust_dsl", json!({"source":RUST}))
        .unwrap();
    let undo = b.session().undo_depth();
    b.call("ui.jump_source_line", json!({"line":3})).unwrap();
    b.call("ui.source_scrub", json!({"line":3,"nth":0,"value":22.}))
        .unwrap();
    assert_eq!(b.session().authored_rust_source(), Some(RUST));
    assert_eq!(b.session().undo_depth(), undo);
    b.call("ui.source_scrub", json!({"commit":true})).unwrap();
    assert_eq!(
        b.session().authored_rust_source().unwrap(),
        RUST.replace("10.0", "22.0")
    );
    assert_eq!(b.session().undo_depth(), undo + 1);
    b.call("doc.undo", json!({})).unwrap();
    assert_eq!(b.session().authored_rust_source(), Some(RUST));
}

#[test]
fn the_native_editor_applies_the_visible_draft_and_closing_it_does_not_write_a_file() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    const DSL: &str = "use cadio_design::Part;\npub fn plate() -> Part {\n    Part::new(\"plate\").box_(\"base\", 11.0, 8.0, 2.0, 3.0)\n}";
    let (mut app, b) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let mut b = Workbench::new();
            b.set_focus_mode(false);
            b.call("ui.rust_edit", json!({"active":true,"text":DSL}))
                .unwrap();
            let b = std::rc::Rc::new(std::cell::RefCell::new(b));
            (
                cadio_app::shell_nsh::workbench(b.clone(), signal(0u64), view()),
                b,
            )
        });
    assert!(b.borrow().session().features().is_empty());
    let reply = app.act(&[AgentStep::new("cadio.source:rust:apply", "press")]);
    assert!(reply[0].ok, "{reply:?}");
    assert_eq!(b.borrow().session().authored_rust_source(), Some(DSL));
    assert_eq!(b.borrow().session().undo_depth(), 1);
    assert_eq!(b.borrow().session().path(), None);
    assert!(app.act(&[AgentStep::new("cadio.source:inspector", "press")])[0].ok);
    assert!(!app.act(&[AgentStep::new("cadio.source:rust:edit", "press")])[0].ok);
}

#[test]
fn a_native_pointer_drag_previews_on_move_and_commits_only_on_release() {
    use super::native_gestures::Mounted;
    use nsh_core::TouchPhase;
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({"above":10.,"below":1.,"height":8.,"width":8.}),
    )
    .unwrap();
    wb.call("ui.source_mode", json!({"mode":"program"}))
        .unwrap();
    let original = save(wb.session()).to_text();
    let line = original
        .lines()
        .position(|l| l.contains("doc.create_body"))
        .unwrap()
        + 1;
    let undo = wb.session().undo_depth();
    let rev = wb.session().revision();
    let mut app = Mounted::new(wb);
    let node = app.node(&format!("source:literal:{line}:0"));
    app.touch(node, TouchPhase::Start, 20., 80.);
    app.touch(node, TouchPhase::Move, 68., 80.);
    assert_eq!(app.state.borrow().session().revision(), rev);
    assert_eq!(app.state.borrow().session().undo_depth(), undo);
    app.touch(node, TouchPhase::End, 68., 80.);
    assert_eq!(app.state.borrow().session().undo_depth(), undo + 1);
    let changed = save(app.state.borrow().session()).to_text();
    assert!(changed.contains("\"above\":11.0"), "{changed}");
}

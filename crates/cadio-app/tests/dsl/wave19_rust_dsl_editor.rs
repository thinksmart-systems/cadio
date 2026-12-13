//! Native Rust editor and source rows, including failures that keep an existing model intact.
use nsh_core::TouchPhase;
use serde_json::json;

const SOURCE: &str = "// Parametric body · 尺寸\nuse cadio_design::Part;\n\npub fn plate() -> Part {\n    let wall = 10.0;\n    let width = wall * 2.0;\n    Part::new(\"plate\").box_(\"base\", width, wall, 2.0, 3.0)\n}\n";

#[test]
fn rust_source_applies_the_staged_multiline_unicode_draft_and_recovers_after_a_refusal() {
    let mut app = super::mounted();
    app.call("ui.rust_edit", json!({"active":true,"text":SOURCE}))
        .unwrap();
    assert!(app.has("source:rust:edit"));
    assert!(app.has("source:rust:cancel"));
    assert!(app.state.borrow().session().features().is_empty());
    assert!(app.keyboard_chord("ctrl+enter"));
    let first = app.call("observe.report", json!({})).unwrap()["volume"]
        .as_f64()
        .unwrap();
    assert!((first - 1000.).abs() < 1e-4);
    let revision = app.state.borrow().session().revision();
    app.call(
        "ui.rust_edit",
        json!({"active":true,"text":"pub fn 壊れた() { let width = ; }"}),
    )
    .unwrap();
    app.click("source:rust:apply");
    assert!(app.has("source:rust:error"));
    assert_eq!(app.state.borrow().session().revision(), revision);
    assert_eq!(
        app.call("observe.rust_dsl", json!({})).unwrap()["source"],
        SOURCE.trim_end()
    );
    let edited = SOURCE.replace("10.0", "20.0");
    app.call("ui.rust_edit", json!({"active":true,"text":edited}))
        .unwrap();
    app.click("source:rust:apply");
    assert!(
        !app.handles().iter().any(|h| h.name == "source:rust:error"),
        "a corrected source has no refusal in the measured window"
    );
    assert!(!app.has("source:rust:error"));
    assert!(
        (app.call("observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap()
            - 4000.)
            .abs()
            < 1e-4
    );
    app.call("doc.undo", json!({})).unwrap();
    assert_eq!(
        app.call("observe.rust_dsl", json!({})).unwrap()["source"],
        SOURCE.trim_end()
    );
}

#[test]
fn rust_rows_reveal_ast_ownership_and_only_edit_the_bound_number_on_release() {
    let mut app = super::mounted();
    app.call("doc.apply_rust_dsl", json!({"source":SOURCE}))
        .unwrap();
    app.call("ui.source_mode", json!({"mode":"rust"})).unwrap();
    for _ in 0..2 {
        assert!(app.has("source:rust:literal:5:0"));
        assert!(app.has("source:rust:lock:6:0"));
        assert!(app.has("source:rust:literal:7:0"));
        assert!(
            (app.handle("viewport").y - 72.).abs() <= 0.5,
            "viewport y = {}",
            app.handle("viewport").y
        );
        app.call("ui.toggle_theme", json!({})).unwrap();
    }
    let before = app.state.borrow().session().revision();
    let err = app
        .call(
            "ui.source_scrub",
            json!({"line":6,"nth":0,"value":35.,"commit":true}),
        )
        .unwrap_err();
    assert!(err["message"].as_str().unwrap().contains("formula"));
    assert_eq!(app.state.borrow().session().revision(), before);
    let id = app.node("source:rust:literal:5:0");
    app.touch(id, TouchPhase::Start, 50., 50.);
    app.touch(id, TouchPhase::Move, 98., 50.);
    assert_eq!(app.state.borrow().session().revision(), before);
    app.touch(id, TouchPhase::End, 98., 50.);
    let result = app.call("observe.rust_dsl", json!({})).unwrap();
    assert_eq!(result["source"], SOURCE.replace("10.0", "11.0"));
    app.call("doc.undo", json!({})).unwrap();
    assert_eq!(
        app.call("observe.rust_dsl", json!({})).unwrap()["source"],
        SOURCE
    );
}

#[test]
fn copying_the_rust_source_copies_the_visible_lift_or_authored_draft_to_the_native_clipboard() {
    use nsh_core::clipboard::ClipboardBackend;
    let mut app = super::mounted();
    app.call(
        "doc.create_body",
        json!({"width":12.,"height":10.,"above":5.,"below":1.}),
    )
    .unwrap();
    app.call("ui.source_mode", json!({"mode":"rust"})).unwrap();
    let lifted = app.call("observe.rust_dsl", json!({})).unwrap()["source"]
        .as_str()
        .unwrap()
        .to_owned();
    app.click("source:copy_rust");
    assert_eq!(app.clipboard.text(), Some(lifted));
    app.call("ui.rust_edit", json!({"active":true,"text":SOURCE}))
        .unwrap();
    app.click("source:copy_rust");
    assert_eq!(app.clipboard.text().as_deref(), Some(SOURCE.trim_end()));
}

#[test]
fn partial_rust_cannot_replace_a_document_with_a_drawing() {
    use nsh_core::clipboard::ClipboardBackend;
    let mut app = super::mounted();
    app.call("doc.create_body", json!({})).unwrap();
    app.call(
        "doc.create_drawing_sheet",
        json!({"name":"plate","size":"a4"}),
    )
    .unwrap();
    app.call("ui.source_mode", json!({"mode":"rust"})).unwrap();
    let lifted = app.call("observe.rust_dsl", json!({})).unwrap();
    assert_eq!(lifted["complete"], false);
    app.click("source:copy_rust");
    assert_eq!(app.clipboard.text().as_deref(), lifted["source"].as_str());
    let before = app.call("observe.document", json!({})).unwrap();
    if app.has("source:rust:apply") {
        app.click("source:rust:apply");
    }
    assert_eq!(
        app.call("observe.rust_dsl", json!({})).unwrap()["unlifted"],
        lifted["unlifted"]
    );
    let after = app.call("observe.document", json!({})).unwrap();
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert!(!app.has("source:rust:apply"));
    let err = app
        .call("ui.rust_edit", json!({"active":true}))
        .unwrap_err();
    assert!(
        err.to_string().contains("doc.create_drawing_sheet"),
        "{err}"
    );
    app.call("ui.source_mode", json!({"mode":"program"}))
        .unwrap();
    assert!(app.has("source:apply"));
}

#[test]
fn adding_a_sheet_while_editing_rust_blocks_both_apply_gestures() {
    let mut app = super::mounted();
    app.call("doc.create_body", json!({})).unwrap();
    app.call("ui.rust_edit", json!({"active":true})).unwrap();
    app.call(
        "doc.create_drawing_sheet",
        json!({"name":"drawing","size":"a4"}),
    )
    .unwrap();
    let before = app.call("observe.document", json!({})).unwrap();
    app.click("source:rust:apply");
    assert!(app.has("source:rust:error"));
    assert!(app.keyboard_chord("ctrl+enter"));
    let after = app.call("observe.document", json!({})).unwrap();
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(
        app.call("observe.rust_dsl", json!({})).unwrap()["complete"],
        false
    );
    app.click("source:rust:cancel");
    assert!(!app.has("source:rust:apply"));
}

#[test]
fn unavailable_projection_identifies_its_source_in_the_rust_editor() {
    let mut app = super::mounted();
    let text = r#"# cadio-document 2
! id mount
! name Mount
! units mm
+ plate/base doc.create_body {"width":20,"height":8,"above":1,"below":1} @ src/lib.rs:2
+ rib/section doc.create_profile {"points":[[-10,-4],[10,-4],[0,4]],"below":1,"above":1,"projections":[{"entity":"plate/base","edge":10,"vertices":[0,1]}]} @ src/lib.rs:6
"#;
    app.call("doc.load_text", json!({"text":text})).unwrap();
    let err = app
        .call("ui.rust_edit", json!({"active":true}))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("plate/base") && err.contains("rib/section"),
        "{err}"
    );
}

#[test]
fn a_staged_program_cannot_hide_new_drawing_records_from_the_rust_editor() {
    let mut app = super::mounted();
    app.call("doc.create_body", json!({})).unwrap();
    let state = app.state.clone();
    let snapshot = || cadio_app::session::program::save(state.borrow().session()).to_text();
    let body_only = snapshot();
    app.call("ui.set_text", json!({"text":body_only})).unwrap();
    app.call("ui.rust_edit", json!({"active":true})).unwrap();
    app.call(
        "doc.create_drawing_sheet",
        json!({"name":"layout","size":"a4"}),
    )
    .unwrap();

    let before = snapshot();
    app.click("source:rust:apply");
    assert_eq!(snapshot(), before);
    assert!(app.keyboard_chord("ctrl+enter"));
    assert_eq!(snapshot(), before);
    app.click("source:rust:cancel");
    let err = app
        .call("ui.rust_edit", json!({"active":true}))
        .unwrap_err();
    assert!(
        err.to_string().contains("doc.create_drawing_sheet"),
        "{err}"
    );
}

#[test]
fn applying_rust_changes_the_base_without_discarding_the_active_variant() {
    let mut app = super::mounted();
    for (id, args) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"wide","description":"Motor plate","parameters":{"span":70}}),
        ),
        ("doc.activate_configuration", json!({"name":"wide"})),
    ] {
        app.call(id, args).unwrap();
    }
    let table = app.call("observe.configurations", json!({})).unwrap();
    let source = app.call("observe.rust_dsl", json!({})).unwrap()["source"]
        .as_str()
        .unwrap()
        .to_owned();
    let edited = source.replace("60.0", "62.0");
    assert_ne!(edited, source);
    app.call("ui.rust_edit", json!({"active":true,"text":edited}))
        .unwrap();
    app.click("source:rust:apply");
    assert!(!app.has("source:rust:error"));
    assert_eq!(
        app.call("observe.configurations", json!({})).unwrap(),
        table
    );
    assert_eq!(
        app.call("observe.report", json!({})).unwrap()["volume"],
        20160.
    );
    let before = app.state.borrow().session().undo_depth();
    let error = app
        .call(
            "doc.apply_rust_dsl",
            json!({"source":edited.replace("span","length")}),
        )
        .unwrap_err();
    assert!(error.to_string().contains("wide"), "{error}");
    assert_eq!(app.state.borrow().session().undo_depth(), before);
    app.call("doc.remove_configuration", json!({"name":"wide"}))
        .unwrap();
    assert_eq!(
        app.call("observe.report", json!({})).unwrap()["volume"],
        17856.
    );
}

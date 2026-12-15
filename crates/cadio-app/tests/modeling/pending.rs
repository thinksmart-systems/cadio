//! Building a feature is a transaction: the preview touches nothing, the commit
//! is one undo step, and cancelling leaves the document exactly as it was.

use crate::workbench::*;
use serde_json::json;

use cadio_viewer::Viewport;

/// Press a named control the way a caller does: by name, through `system.press`.
fn press(cx: &mut Mounted, view: &State, name: &str) {
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("system.press", serde_json::json!({ "name": name }))
            .unwrap_or_else(|error| panic!("pressing `{name}` failed: {error}"));
    };
    cx.frame();
}

fn viewport() -> Viewport {
    Viewport::new(1000.0, 700.0)
}

fn snapshot(_cx: &mut Mounted, view: &State) -> serde_json::Value {
    {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("observe.document", json!({}))
                .expect("observation succeeds")
                .result
        }
    }
}

#[test]
fn a_preview_touches_nothing_but_the_preview() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.fixture_add_body", json!({}))
            .expect("a body exists");
        {
            let vp = viewport();
            shell
                .session_mut()
                .view_mut()
                .set_viewport(vp.width, vp.height);
        };
    };
    let before = snapshot(cx, &view);

    let previewed = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("doc.begin_body", json!({}))
                .expect("a body starts")
                .result
        }
    };
    assert_eq!(previewed["revision"], before["revision"]);
    assert_eq!(previewed["undo_depth"], before["undo_depth"]);
    assert_eq!(
        previewed["pending"]["size"],
        json!(5.0),
        "the default depth is what the panel starts at"
    );

    for size in [0.4, 2.5, 0.75] {
        let state = {
            {
                let shell = &mut *view.borrow_mut();
                shell
                    .call("doc.preview_body_size", json!({ "size": size }))
                    .expect("the size previews")
                    .result
            }
        };
        let previewed = state["pending"]["size"].as_f64().expect("a size");
        assert!(
            (previewed - size).abs() < 1e-5,
            "previewed {previewed}, asked for {size}"
        );
        assert_eq!(
            state["revision"], before["revision"],
            "a preview is not an edit"
        );
    }

    let after = snapshot(cx, &view);
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(after["features"].as_array().map(Vec::len), Some(1));

    // The preview is geometry the viewport shows, under its own identity.
    let frame = view.borrow().frame(viewport()).expect("paintable");
    assert_eq!(
        frame.items.len(),
        2,
        "the preview is painted beside the body"
    );
    assert!(
        frame
            .items
            .iter()
            .any(|item| item.entity.to_string() == "pending"),
        "the preview carries the pending identity"
    );
}

#[test]
fn committing_is_one_undo_step() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        {
            let vp = viewport();
            shell
                .session_mut()
                .view_mut()
                .set_viewport(vp.width, vp.height);
        };
        shell
            .call("doc.begin_body", json!({}))
            .expect("a body starts");
        shell
            .call("doc.preview_body_size", json!({ "size": 1.5 }))
            .expect("the size previews");
        let committed = shell
            .call("doc.commit_body", json!({}))
            .expect("the body commits")
            .result;
        assert_eq!(committed["created"], json!("f1"));
        assert!(committed["pending"].is_null());
        assert_eq!(committed["undo_depth"], json!(1));
    };

    let document = snapshot(cx, &view);
    assert_eq!(document["features"][0]["id"], json!("f1"));
    assert_eq!(document["features"][0]["size"], json!(1.5));
    assert!(document["pending"].is_null());

    // One undo takes the whole feature away again.
    {
        let shell = &mut *view.borrow_mut();
        shell.call("doc.undo", json!({})).expect("undo runs");
    };
    let document = snapshot(cx, &view);
    assert!(document["features"].as_array().is_some_and(Vec::is_empty));
    assert_eq!(document["revision"], json!(2));
}

#[test]
fn cancelling_restores_everything() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        {
            let vp = viewport();
            shell
                .session_mut()
                .view_mut()
                .set_viewport(vp.width, vp.height);
        };
        shell
            .call("doc.fixture_add_body", json!({}))
            .expect("a body exists");
        shell
            .call(
                "select.at",
                json!({ "x": 500.0, "y": 350.0, "additive": false }),
            )
            .expect("a pick exists");
    };
    let before = snapshot(cx, &view);
    let picked_before = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("observe.ui", json!({}))
                .expect("observation succeeds")
                .result["selection"]
                .clone()
        }
    };
    assert_eq!(picked_before.as_array().map(Vec::len), Some(1));

    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.begin_body", json!({}))
            .expect("a body starts");
        // Select the preview, then change our mind about it.
        shell
            .call(
                "select.at",
                json!({ "x": 900.0, "y": 350.0, "additive": true }),
            )
            .expect("a pick is attempted");
        let cancelled = shell
            .call("doc.cancel_body", json!({}))
            .expect("the body is dropped")
            .result;
        assert!(cancelled["pending"].is_null());
        assert_eq!(cancelled["revision"], before["revision"]);
        assert_eq!(cancelled["undo_depth"], before["undo_depth"]);
    };

    let after = snapshot(cx, &view);
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(after["features"], before["features"]);

    // No pick may address the preview once it is gone.
    let picked_after = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("observe.ui", json!({}))
                .expect("observation succeeds")
                .result["selection"]
                .clone()
        }
    };
    for pick in picked_after.as_array().expect("a list") {
        assert_ne!(pick["entity"], json!("pending"), "{picked_after}");
    }
}

#[test]
fn a_preview_outside_the_range_is_refused() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.begin_body", json!({}))
            .expect("a body starts");
        for size in [0.0, -1.0, 500.0] {
            let error = shell
                .call("doc.preview_body_size", json!({ "size": size }))
                .expect_err("the size is outside the range");
            assert_eq!(error.to_json()["kind"], json!("refused"), "{size}");
        }
        // A size that is not a number is refused by the transport, before
        // the command ever sees it.
        let error = shell
            .call("doc.preview_body_size", json!({ "size": null }))
            .expect_err("null is not a size");
        assert_eq!(error.to_json()["kind"], json!("invalid_params"));
        // A second transaction is refused while one is open.
        let error = shell
            .call("doc.begin_body", json!({}))
            .expect_err("one feature at a time");
        assert_eq!(error.to_json()["kind"], json!("refused"));
    };
}

#[test]
fn the_panel_is_the_transaction() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();

    // Starting from the panel is the same command `doc.begin_body` is.
    press(cx, &view, "panel:begin_body");
    let pending = view.borrow().session().pending().cloned();
    assert!(pending.is_some(), "the panel starts a transaction");

    // The row is derived from the command's schema, so it is published under
    // the parameter's name.
    let rows = {
        {
            let shell = &mut *view.borrow_mut();
            cadio_app::session::params::pending_rows(
                &cadio_app::session::Registry::new(cadio_app::session::builtin()),
                shell.session().pending(),
            )
        }
    };
    assert_eq!(rows.len(), 4, "one row per numbered parameter: {rows:?}");
    assert_eq!(rows[0].key, "width");
    assert_eq!(rows[3].key, "above");

    press(cx, &view, "panel:cancel");
    assert!(view.borrow().session().pending().is_none());
    assert_eq!(
        view.borrow().session().features().len(),
        0,
        "cancelling adds nothing"
    );
}

#[test]
fn dragging_a_parameter_row_previews_without_editing() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();
    press(cx, &view, "panel:begin_body");

    let size = |_cx: &mut Mounted| {
        {
            view.borrow()
                .session()
                .pending()
                .map(|pending| pending.size())
                .expect("still building")
        }
    };
    let revision = |_cx: &mut Mounted| view.borrow().session().revision();
    let before = size(cx);
    let revision_before = revision(cx);
    let h = cx.handle("param:above");
    let (x, y) = (h.x + 5., h.y + 5.);
    cx.touch(cx.node("param:above"), nsh_core::TouchPhase::Start, x, y);
    cx.mouse_move("param:above", 45., 5., Some(nsh_core::MouseButton::Left));
    cx.touch(
        cx.node("param:above"),
        nsh_core::TouchPhase::End,
        x + 40.,
        y,
    );
    cx.frame();

    assert!(
        size(cx) > before,
        "dragging right previews a larger body: {before} -> {}",
        size(cx)
    );
    assert_eq!(revision(cx), revision_before, "a drag is not an edit");
    assert!(
        size(cx) <= 200.0,
        "the row cannot preview past the range its schema declares"
    );
}

#[test]
fn fitting_frames_the_preview_too() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        {
            let vp = viewport();
            shell
                .session_mut()
                .view_mut()
                .set_viewport(vp.width, vp.height);
        };
        shell
            .call("doc.fixture_add_body", json!({}))
            .expect("a body exists");
        shell.call("view.fit", json!({})).expect("fit runs");
        let fitted = shell.frame(viewport()).expect("paintable").items.len();

        shell
            .call("doc.begin_body", json!({}))
            .expect("a body starts");
        shell
            .call("doc.preview_body_size", json!({ "size": 6.0 }))
            .expect("the size previews");
        shell.call("view.fit", json!({})).expect("fit runs again");
        let frame = shell.frame(viewport()).expect("paintable");
        assert_eq!(frame.items.len(), fitted + 1, "the preview is painted");

        for item in &frame.items {
            for edge in &item.edges {
                for point in &edge.points {
                    assert!(
                        (0.0..=viewport().width).contains(&point.x)
                            && (0.0..=viewport().height).contains(&point.y),
                        "{} left the viewport after fitting: {point:?}",
                        item.entity
                    );
                }
            }
        }
    };
}

#[test]
fn a_transaction_can_be_finished_from_the_keyboard() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    // The shell holds keyboard focus, as it does in the running window.

    {
        cx.frame();
    };
    let state = |_cx: &mut Mounted| {
        let shell = &mut *view.borrow_mut();
        shell
            .call("observe.document", json!({}))
            .expect("observation succeeds")
            .result
    };

    keys(cx, "n");
    cx.frame();
    assert!(state(cx)["pending"].is_object(), "n starts a body");

    keys(cx, "enter");
    cx.frame();
    let committed = state(cx);
    assert!(committed["pending"].is_null(), "enter commits");
    assert_eq!(committed["undo_depth"], json!(1), "one undo step");

    keys(cx, "n");
    cx.frame();
    assert!(state(cx)["pending"].is_object());

    keys(cx, "escape");
    cx.frame();
    let cancelled = state(cx);
    assert!(cancelled["pending"].is_null(), "escape backs out");
    assert_eq!(
        cancelled["features"], committed["features"],
        "and adds nothing"
    );
    assert_eq!(cancelled["undo_depth"], committed["undo_depth"]);
}

#[test]
fn the_parameter_row_answers_the_arrow_keys() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();
    press(cx, &view, "panel:begin_body");

    let size = |_cx: &mut Mounted| {
        {
            view.borrow()
                .session()
                .pending()
                .expect("still building")
                .size()
        }
    };
    let revision = |_cx: &mut Mounted| view.borrow().session().revision();

    // Clicking the row focuses it, the way a person would before reaching for a
    // key, then the arrow keys move the value.
    cx.click("param:above");
    let before = size(cx);
    let revision_before = revision(cx);
    for _ in 0..3 {
        cx.key_down("param:above", "ArrowRight");
    }
    cx.frame();
    let after = size(cx);
    assert!(
        after > before,
        "the right arrow previews larger: {before} -> {after}"
    );
    assert_eq!(revision(cx), revision_before, "a preview is not an edit");

    for _ in 0..6 {
        cx.key_down("param:above", "ArrowLeft");
    }
    assert!(size(cx) < before, "and the left arrow previews smaller");
}

#[test]
fn a_refusal_reaches_the_status_surface() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();

    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.begin_body", json!({}))
            .expect("a body starts");
        // The panel offers the range the command declares, so a caller
        // outside it is told, and the reason is what the status line shows.
        let error = shell
            .call(
                "doc.set_pending_param",
                json!({ "key": "width", "value": 5000.0 }),
            )
            .expect_err("outside the declared range");
        assert!(error.to_string().contains("between"), "{error}");
        let shown = shell.status_text().expect("the refusal is reported");
        assert!(shown.contains("between"), "{shown}");
    };
}

#[test]
fn a_dimension_can_be_typed_instead_of_dragged() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();
    press(cx, &view, "panel:begin_body");

    let width = |_cx: &mut Mounted| {
        {
            view.borrow()
                .session()
                .pending()
                .and_then(|pending| {
                    pending
                        .recipe
                        .params
                        .get("width")
                        .and_then(|value| value.as_f64())
                })
                .expect("still building")
        }
    };
    assert_eq!(width(cx), 20.0, "the panel starts at the declared default");

    cx.submit("param:width:input", "125");
    cx.frame();
    assert_eq!(width(cx), 125.0);
}

#[test]
fn a_typed_value_outside_the_range_is_refused_in_words() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();
    press(cx, &view, "panel:begin_body");

    // Clicking the row is what gives the panel the keyboard.
    cx.submit("param:width:input", "300");
    cx.frame();

    let shown = {
        view.borrow()
            .status_text()
            .expect("the refusal is reported")
            .to_owned()
    };
    assert!(shown.contains("between"), "{shown}");
    let width = {
        view.borrow()
            .session()
            .pending()
            .and_then(|pending| {
                pending
                    .recipe
                    .params
                    .get("width")
                    .and_then(|value| value.as_f64())
            })
            .expect("still building")
    };
    assert_eq!(width, 20.0, "a refused value leaves the row as it was");
}

#[test]
fn a_keypress_acts_on_the_selected_body_like_a_tile_does() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();

    {
        let shell = &mut *view.borrow_mut();
        // A box, selected, then the hole key with no parameters: the
        // selection supplies the target, exactly as it does for a tile.
        let created = shell
            .call("doc.create_body", json!({}))
            .expect("a body")
            .result;
        let id = created["id"].as_str().expect("an id").to_owned();
        shell
            .call("select.entity", json!({ "entity": id }))
            .expect("the body can be selected by name");
        assert_eq!(shell.session().selected_feature_id(), Some(id.as_str()));

        let holed = shell
            .call("doc.cut_hole", json!({}))
            .expect("the hole is cut");
        assert_eq!(holed.result["faces"], json!(7));
    };
}

#[test]
fn the_document_can_be_written_as_text_and_run() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();

    // The pane is a command like any other, so a person, a key and a caller all
    // reach it the same way.
    let opened = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("ui.toggle_text", json!({}))
                .expect("the pane toggles")
                .result
        }
    };
    assert_eq!(opened["open"], json!(true));

    // Reading records rebuilds the document: reading the same document twice cannot leave two of
    // everything, because the text is the source and the model is its result.
    let written = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                )
                .expect("a body");
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 4.0, "height": 10.0 }),
                )
                .expect("a cylinder");
            let path =
                std::env::temp_dir().join(format!("cadio-text-{}.cadio", std::process::id()));
            shell
                .call("doc.save", json!({ "path": path.to_string_lossy() }))
                .expect("the document saves");
            std::fs::read_to_string(&path).expect("the text")
        }
    };
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.load_text", json!({ "text": written }))
            .expect("the document reads");
        assert_eq!(shell.session().features().len(), 2);
        shell
            .call("doc.load_text", json!({ "text": written }))
            .expect("the document reads again");
        assert_eq!(
            shell.session().features().len(),
            2,
            "reading replaces the document instead of adding to it"
        );
    };
}

#[test]
fn a_document_that_is_wrong_says_where_and_leaves_nothing() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            )
            .expect("a body");
        let path = std::env::temp_dir().join(format!("cadio-bad-{}.cadio", std::process::id()));
        shell
            .call("doc.save", json!({ "path": path.to_string_lossy() }))
            .expect("the document saves");
        let text = std::fs::read_to_string(&path).expect("the text");
        shell
            .call("doc.new", json!({ "discard": true }))
            .expect("a fresh document");

        // A document from another build names a command this one does not have.
        let tampered = text.replace("doc.create_body", "doc.create_cube");
        let error = shell
            .call("doc.load_text", json!({ "text": tampered }))
            .expect_err("the record is wrong");
        assert!(error.to_string().contains("doc.create_cube"), "{error}");
        assert_eq!(
            shell.session().features().len(),
            0,
            "a bad document leaves nothing behind"
        );
    };
}

#[test]
fn the_pane_opens_from_its_key_and_publishes_itself() {
    let cx = &mut Mounted::new(Workbench::new());
    let _view = cx.state.clone();
    {
        cx.frame();
    };
    let has_pane = |cx: &mut Mounted| {
        {
            cx.handles()
                .into_iter()
                .any(|handle| handle.name == "text:pane")
        }
    };
    assert!(!has_pane(cx), "the pane starts closed");

    keys(cx, "ctrl-e");
    cx.frame();
    assert!(has_pane(cx), "the key opens the pane");
}

#[test]
fn typing_in_the_pane_and_running_it_builds_the_part() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        cx.frame();
    };

    press(cx, &view, "panel:add_body"); // a body exists, so the pane's Run has something to replace
    {
        let shell = &mut *view.borrow_mut();
        shell.call("ui.toggle_text", json!({})).expect("open");
        shell
            .call("doc.new", json!({ "discard": true }))
            .expect("empty");
    };
    cx.frame();

    // Load a document into the pane the way a caller would, then read it with the key a person
    // would use. The pane's text is the record form, which is the only written surface left.
    let written = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                )
                .expect("a body");
            let path =
                std::env::temp_dir().join(format!("cadio-pane-{}.cadio", std::process::id()));
            shell
                .call("doc.save", json!({ "path": path.to_string_lossy() }))
                .expect("the document saves");
            std::fs::read_to_string(&path).expect("the text")
        }
    };
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("ui.set_text", json!({ "text": written }))
            .expect("the pane takes text");
    };
    cx.frame();
    keys(cx, "ctrl-enter");
    cx.frame();

    // Ctrl-enter runs what is in the pane.
    let features = view.borrow().session().features().len();
    assert!(features > 0, "the pane's text became a body");
    let outcome = view.borrow().status_text().unwrap_or_default().to_owned();
    assert!(!outcome.is_empty(), "the run is reported: {outcome}");
}

/// The keys published for the two creation commands are the keys the mounted workbench accepts.
#[test]
fn the_empty_panel_hint_names_the_keys_that_are_bound() {
    let mut ui = Mounted::new(Workbench::new());
    let registry = cadio_app::session::Registry::new(cadio_app::session::builtin());
    let key = |id: &str| {
        registry
            .get(id)
            .unwrap()
            .shortcut
            .expect("published shortcut")
    };
    let apple = cfg!(target_os = "macos");
    let os = if apple {
        nsh_core::platform::Os::MacOs
    } else {
        nsh_core::platform::Os::Linux
    };
    let hint = |id| {
        let chord = key(id).replace("ctrl-", "mod-").replace('-', "+");
        nsh_core::keymap::Keystroke::parse_with(&chord, apple)
            .unwrap()
            .pressed(!apple)
            .label(os, apple)
    };
    assert!(
        ui.text_count(&format!(
            "{} · add body",
            hint(cadio_model::commands::CREATE_BODY)
        )) > 0
    );
    assert!(ui.text_count(&format!("{} · preview", hint("doc.begin_body"))) > 0);
    assert!(ui.keyboard_chord(key(cadio_model::commands::CREATE_BODY)));
    assert_eq!(ui.state.borrow().session().features().len(), 1);
    assert!(ui.keyboard_chord(key("doc.begin_body")));
    assert!(ui.state.borrow().session().pending().is_some());
}

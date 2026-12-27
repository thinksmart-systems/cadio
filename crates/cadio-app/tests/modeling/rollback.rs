//! The rollback bar changes what the model is built from, not the document:
//! the rolled-back features stay, stay undoable, and reappear at no cost.

use crate::workbench::*;
use serde_json::json;

use cadio_viewer::Viewport;

fn viewport() -> Viewport {
    Viewport::new(1000.0, 700.0)
}

/// A shell holding `bodies` bodies, in a window that has measured a viewport.
fn bodies(count: usize) -> Mounted {
    let mut ui = Mounted::new(Workbench::new());
    for _ in 0..count {
        ui.call("doc.fixture_add_body", json!({})).unwrap();
    }
    ui.state
        .borrow_mut()
        .session_mut()
        .view_mut()
        .set_viewport(1000., 700.);
    ui
}
fn document(_cx: &mut Mounted, view: &State) -> serde_json::Value {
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

fn painted(_cx: &mut Mounted, view: &State) -> usize {
    {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .frame(viewport())
                .expect("a viewport holding bodies is paintable")
                .items
                .len()
        }
    }
}

#[test]
fn rolling_back_leaves_the_document_alone() {
    let cx = &mut bodies(3);
    let view = cx.state.clone();
    let before = document(cx, &view);
    let items = painted(cx, &view);
    assert_eq!(items, 3);

    let rolled = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("doc.rollback", json!({ "index": 1 }))
                .expect("the bar moves")
                .result
        }
    };
    assert_eq!(rolled["changed"], json!(true));
    assert_eq!(rolled["rollback"], json!(1));
    assert_eq!(rolled["features"], json!(3));

    assert_eq!(painted(cx, &view), 1, "one body is built from one feature");
    let after = document(cx, &view);
    assert_eq!(after["features"], before["features"], "nothing was deleted");
    assert_eq!(after["revision"], before["revision"], "not an edit");
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(
        after["dirty"], before["dirty"],
        "rolling back is not an edit"
    );
    assert_eq!(after["rollback"], json!(1));

    // Undo steps still walk the whole document, bar or no bar.
    {
        let shell = &mut *view.borrow_mut();
        shell.call("doc.undo", json!({})).expect("undo runs");
        shell.call("doc.redo", json!({})).expect("redo runs");
    };
    assert_eq!(document(cx, &view)["rollback"], json!(1));
    assert_eq!(painted(cx, &view), 1);
}

#[test]
fn the_bar_cannot_go_past_the_end_or_nowhere() {
    let cx = &mut bodies(2);
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        let past = shell.call("doc.rollback", json!({ "index": 3 }));
        let error = past.expect_err("three is past two");
        assert_eq!(error.to_json()["kind"], json!("invalid_params"));

        let same = shell
            .call("doc.rollback", json!({ "index": 2 }))
            .expect("the whole model is a legal position")
            .result;
        assert_eq!(same["changed"], json!(false), "already there");

        let empty = shell
            .call("doc.rollback", json!({ "index": 0 }))
            .expect("an empty model is a legal position")
            .result;
        assert_eq!(empty["rollback"], json!(0));
    };
    let items = {
        {
            let shell = &mut *view.borrow_mut();
            shell.frame(viewport()).map(|frame| frame.items.len())
        }
    };
    assert_eq!(
        items,
        Some(0),
        "nothing is painted when nothing is computed"
    );
}

#[test]
fn a_new_body_lands_past_the_bar() {
    let cx = &mut bodies(1);
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.rollback", json!({ "index": 0 }))
            .expect("roll all the way back");
        shell
            .call("doc.fixture_add_body", json!({}))
            .expect("a body still appends");
    };
    let state = document(cx, &view);
    assert_eq!(state["features"].as_array().map(Vec::len), Some(2));
    assert_eq!(state["rollback"], json!(2), "the new feature is visible");
    assert_eq!(painted(cx, &view), 2);
}

#[test]
fn a_rolled_back_body_cannot_stay_selected() {
    let cx = &mut bodies(2);
    let view = cx.state.clone();
    // Pick a face of the second body, using the geometry the viewport painted.
    let target = {
        {
            let shell = &mut *view.borrow_mut();
            let frame = shell.frame(viewport()).expect("paintable");
            let item = frame
                .items
                .iter()
                .find(|item| item.entity.to_string() == "f2")
                .expect("f2 is painted");
            let points: Vec<_> = item
                .faces
                .iter()
                .flat_map(|face| face.points.iter().copied())
                .collect();
            let x = points.iter().map(|point| point.x).sum::<f32>() / points.len() as f32;
            let y = points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32;
            let picked = shell
                .call("select.at", json!({ "x": x, "y": y, "additive": false }))
                .expect("a click lands on the body")
                .result;
            assert_eq!(picked["picks"][0]["entity"], json!("f2"));
            (x, y)
        }
    };
    let _ = target;

    {
        let shell = &mut *view.borrow_mut();
        shell
            .call("doc.rollback", json!({ "index": 1 }))
            .expect("the bar moves");
    };
    let selection = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("observe.ui", json!({}))
                .expect("observation succeeds")
                .result
        }
    };
    assert_eq!(
        selection["selection"],
        json!([]),
        "a hidden body cannot be the selection"
    );
    assert!(selection["preselect"].is_null());
}

#[test]
fn clicking_a_feature_in_the_timeline_moves_the_bar() {
    let cx = &mut bodies(3);
    let view = cx.state.clone();
    cx.frame();
    assert_eq!(painted(cx, &view), 3);

    // A person opens the Focus History card and clicks the second feature step.
    cx.click("workspace:history_panel");
    cx.frame();
    cx.click("focus:history:step:1");
    cx.frame();

    let state = document(cx, &view);
    assert_eq!(
        state["rollback"],
        json!(2),
        "the bar sits after the second body"
    );
    assert_eq!(state["features"].as_array().map(Vec::len), Some(3));
    assert_eq!(painted(cx, &view), 2);
}

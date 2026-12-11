use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn gizmos_act_on_the_selected_body_and_group_each_absolute_or_snapped_edit() {
    let mut w = Workbench::new();
    let id = w
        .call(
            "doc.create_body",
            json!({"above":8.,"below":2.,"width":12.,"height":10.}),
        )
        .unwrap()
        .result["id"]
        .clone();
    w.call("select.entity", json!({"entity":id})).unwrap();
    let base = w.session().undo_depth();
    assert_eq!(
        w.call("ui.gizmo_set", json!({"handle":"gizmo:above","value":12.5}))
            .unwrap()
            .result["value"],
        12.5
    );
    assert_eq!(w.session().undo_depth(), base + 1);
    assert_eq!(
        w.call("ui.gizmo_mode", json!({})).unwrap().result["mode"],
        "move"
    );
    assert_eq!(
        w.call("ui.gizmo_mode", json!({})).unwrap().result["mode"],
        "rotate"
    );
    assert_eq!(
        w.call(
            "ui.gizmo_drag",
            json!({"handle":"gizmo:rotate:spin","delta":14.,"snap":true})
        )
        .unwrap()
        .result["value"],
        15.
    );
    assert_eq!(w.session().features()[0].placement.spin, 15.);
    assert_eq!(w.session().undo_depth(), base + 2);
    w.call("doc.undo", json!({})).unwrap();
    assert_eq!(w.session().features()[0].placement.spin, 0.);
    w.call("ui.gizmo_mode", json!({})).unwrap();
    assert!(
        w.call("ui.gizmo_set", json!({"handle":"gizmo:above","value":3.}))
            .is_err()
    );
}

#[test]
fn a_mounted_handle_accepts_mouse_drag_or_inline_numeric_input_as_one_edit() {
    use super::native_gestures::Mounted;
    use nsh_core::TouchPhase;
    let mut w = Workbench::new();
    let id = w
        .call(
            "doc.create_body",
            json!({"above":8.,"below":1.,"height":12.,"width":12.}),
        )
        .unwrap()
        .result["id"]
        .clone();
    w.call("select.entity", json!({"entity":id})).unwrap();
    w.session_mut().view_mut().set_viewport(800., 600.);
    w.call("ui.gizmo_mode", json!({"mode":"move"})).unwrap();
    let undo = w.session().undo_depth();
    let rev = w.session().revision();
    let mut app = Mounted::new(w);
    let node = app.node("gizmo:move:x");
    app.touch(node, TouchPhase::Start, 100., 120.);
    app.touch(node, TouchPhase::Move, 147., 120.);
    assert_eq!(app.state.borrow().session().revision(), rev);
    assert_eq!(app.state.borrow().session().features()[0].placement.x, 0.);
    app.touch(node, TouchPhase::End, 147., 120.);
    let moved = app.state.borrow().session().features()[0].placement.x;
    assert!(moved.abs() > 0.1);
    assert_eq!(app.state.borrow().session().undo_depth(), undo + 1);
    let node = app.node("gizmo:move:x");
    app.touch(node, TouchPhase::Start, 100., 120.);
    app.touch(node, TouchPhase::End, 100., 120.);
    app.submit("gizmo:numeric_value", "broken");
    assert_eq!(
        app.state.borrow().session().features()[0].placement.x,
        moved
    );
    assert_eq!(app.state.borrow().session().undo_depth(), undo + 1);
    app.submit("gizmo:numeric_value", "-11.25");
    assert_eq!(
        app.state.borrow().session().features()[0].placement.x,
        -11.25
    );
    assert_eq!(app.state.borrow().session().undo_depth(), undo + 2);
    app.state.borrow_mut().call("doc.undo", json!({})).unwrap();
    assert_eq!(
        app.state.borrow().session().features()[0].placement.x,
        moved
    );
}

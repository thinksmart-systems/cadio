//! Shared native test support uses the same root as the installed desktop.
#[path = "../support/native.rs"]
mod native;
pub(super) use native::Mounted;

#[test]
fn shift_locks_a_sketch_segment_during_hover_and_click() {
    use cadio_app::shell_nsh::state::Workbench;
    use nsh_core::{
        EventKind, EventPayload, MouseEvent, PressEvent, keymap::Modifiers, prelude::*,
    };
    use serde_json::json;

    let mut app = Mounted::new(Workbench::new());
    app.call("sketch.begin", json!({"plane":"xy","tool":"line"}))
        .unwrap();
    app.call("sketch.input", json!({"value":"0,0"})).unwrap();
    let viewport = app.handle("viewport");
    let (x, y) = (viewport.width / 2. + 60., viewport.height / 2. + 25.);
    let local = point(px(x), px(y));
    let page = point(px(viewport.x + x), px(viewport.y + y));
    let modifiers = Modifiers {
        shift: true,
        ..Default::default()
    };
    let node = app.node("viewport");
    app.core_mut().component_event(
        node,
        EventKind::MouseMove,
        &EventPayload::Mouse(MouseEvent::new(local, page, modifiers, None)),
    );
    app.commit();
    let hover = app.call("observe.sketch", json!({})).unwrap();
    for kind in [EventKind::PressDown, EventKind::PressUp] {
        let node = app.node("viewport");
        app.core_mut().component_event(
            node,
            kind,
            &EventPayload::Press(PressEvent {
                position: local,
                page_position: page,
                modifiers,
                clicks: 1,
                ..Default::default()
            }),
        );
        app.commit();
    }
    let sketch = app.call("observe.sketch", json!({})).unwrap();
    assert_eq!(hover["snap"], "horizontal");
    assert_eq!(sketch["point_count"], 2);
    assert_ne!(sketch["vertices"][1][0], sketch["vertices"][0][0]);
    assert_eq!(sketch["vertices"][1][1], sketch["vertices"][0][1]);
}

#[test]
fn middle_motion_pans_from_the_previous_hover_and_releasing_outside_leaves_clicks_usable() {
    use cadio_app::shell_nsh::state::Workbench;
    use nsh_core::{EventKind, EventPayload, MouseButton, MouseEvent, prelude::*};
    use serde_json::json;

    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_body",
        json!({"width":20.,"height":18.,"above":3.,"below":2.}),
    )
    .unwrap();
    app.call("view.named", json!({"name":"front"})).unwrap();
    let before = app.call("observe.ui", json!({})).unwrap()["camera"].clone();
    let viewport = app.handle("viewport");
    let send = |app: &mut Mounted, kind, x, y, button| {
        let local = point(px(x), px(y));
        let page = point(px(viewport.x + x), px(viewport.y + y));
        let node = app.node("viewport");
        app.core_mut().component_event(
            node,
            kind,
            &EventPayload::Mouse(MouseEvent::new(local, page, Default::default(), button)),
        );
        app.commit();
    };
    let (x, y) = (viewport.width / 2., viewport.height / 2.);
    // The AppKit bridge need not send a middle-down. Only the first drag move carries the button.
    send(&mut app, EventKind::MouseMove, x, y, None);
    send(
        &mut app,
        EventKind::MouseMove,
        x + 24.,
        y + 13.,
        Some(MouseButton::Middle),
    );
    let moved = app.call("observe.ui", json!({})).unwrap()["camera"].clone();
    assert_ne!(before["target"], moved["target"]);
    assert_eq!(before["distance"], moved["distance"]);
    assert_eq!(before["yaw"], moved["yaw"]);
    send(&mut app, EventKind::MouseLeave, -4., y, None);
    app.call("view.named", json!({"name":"front"})).unwrap();
    app.click("viewport");
    let picks = app.call("observe.ui", json!({})).unwrap()["selection"].clone();
    assert_eq!(picks[0]["entity"], "f1");
    assert_eq!(picks[0]["kind"], "face");
}

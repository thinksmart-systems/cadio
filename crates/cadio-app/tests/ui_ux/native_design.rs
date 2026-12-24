use cadio_app::shell_nsh::state::Workbench;
use nsh_core::prelude::*;
use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
use serde_json::json;
#[path = "../support/design_fixture.rs"]
mod fixture;

#[test]
fn a_real_project_finding_reveals_the_statement_and_its_edit_rechecks_the_file() {
    let dir = fixture::fixture_copy("nsh-finding");
    let path = dir.join("src/lib.rs");
    let before = std::fs::read_to_string(&path).unwrap();
    let mut w = Workbench::new();
    assert!(w.call("design.open", json!({"path":dir})).is_err());
    w.call(
        "design.open",
        json!({"path":dir,"trust_builder":true,"cache":dir.join("test-body-cache")}),
    )
    .unwrap();
    assert_eq!(
        w.call("observe.design", json!({})).unwrap().result["status"],
        "findings"
    );
    let (mut app, wb) = AgentCoreHarness::mount_with_tokens(
        Some(cadio_app::theme::nsh::default_tokens()),
        move || {
            let mut w = w;
            w.set_focus_mode(false);
            let wb = std::rc::Rc::new(std::cell::RefCell::new(w));
            (
                cadio_app::shell_nsh::workbench(wb.clone(), signal(0), view()),
                wb,
            )
        },
    );
    let mut press = |name: &str| {
        let reply = app.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
        assert!(reply[0].ok, "{name}: {reply:?}");
    };
    press("design:finding:frame:min_wall(1.3)");
    assert_eq!(
        wb.borrow().session().design_reveal().map(|v| (&*v.0, v.1)),
        Some(("src/lib.rs", 8))
    );
    wb.borrow_mut()
        .session_mut()
        .view_mut()
        .camera_mut()
        .orbit(0.19, -0.1);
    let pose = *wb.borrow().session().view().camera();
    press("design:literal:3:more");
    assert_eq!(*wb.borrow().session().view().camera(), pose);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("body_command(120.0, 160.0, 0.6, 0.85)")
    );
    assert_eq!(
        wb.borrow_mut()
            .call("observe.design", json!({}))
            .unwrap()
            .result["status"],
        "passed"
    );
    let first = std::fs::read_to_string(&path).unwrap();
    press("design:literal:3:more");
    assert_ne!(std::fs::read_to_string(&path).unwrap(), first);
    press("appbar:undo");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
    press("design:undo");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn native_project_controls_add_one_typed_statement_and_undo_restores_the_actual_file() {
    let path = fixture::fixture_copy_of("nsh-add", "two");
    let file = path.join("src/lib.rs");
    let before = std::fs::read_to_string(&file).unwrap();
    let mut w = Workbench::new();
    w.call(
        "design.open",
        json!({"path":path,"trust_builder":true,"cache":path.join("test-body-cache")}),
    )
    .unwrap();
    let (mut app, wb) = AgentCoreHarness::mount_with_tokens(
        Some(cadio_app::theme::nsh::default_tokens()),
        move || {
            let mut w = w;
            w.set_focus_mode(false);
            let wb = std::rc::Rc::new(std::cell::RefCell::new(w));
            (
                cadio_app::shell_nsh::workbench(wb.clone(), signal(0), view()),
                wb,
            )
        },
    );
    let mut press = |name: &str| {
        let result = app.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
        assert!(result[0].ok, "{name}: {result:?}");
    };
    press("design:part:two");
    press("design:add:amount:more");
    press("design:add:shell");
    let after = std::fs::read_to_string(&file).unwrap();
    let changed = after
        .lines()
        .filter(|l| !before.lines().any(|old| old == *l))
        .collect::<Vec<_>>();
    assert_eq!(changed.len(), 1, "{after}");
    assert!(changed[0].contains("wall: 1.75"), "{after}");
    assert_eq!(
        wb.borrow_mut()
            .call("observe.design", json!({}))
            .unwrap()
            .result["status"],
        "passed"
    );
    press("design:undo");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_native_project_literal_drag_writes_the_last_position_once_on_release() {
    use super::native_gestures::Mounted;
    use nsh_core::TouchPhase;
    let dir = fixture::fixture_copy("nsh-drag");
    let file = dir.join("src/lib.rs");
    let before = std::fs::read_to_string(&file).unwrap();
    let mut w = Workbench::new();
    w.call(
        "design.open",
        json!({"path":dir,"trust_builder":true,"cache":dir.join("test-body-cache")}),
    )
    .unwrap();
    w.call("design.open_source", json!({"part":"frame"}))
        .unwrap();
    let mut app = Mounted::new(w);
    let node = app.node("design-literal:3:value");
    app.touch(node, TouchPhase::Start, 50., 70.);
    app.touch(node, TouchPhase::Move, 62., 70.);
    app.touch(node, TouchPhase::Move, 74., 70.);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    app.touch(node, TouchPhase::End, 74., 70.);
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("0.6, 1.10)")
    );
    app.state.borrow_mut().call("edit.undo", json!({})).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    assert!(!app.state.borrow().session().has_design_undo());
    std::fs::remove_dir_all(dir).unwrap();
}

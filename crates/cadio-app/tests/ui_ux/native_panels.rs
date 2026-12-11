use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn isolate_dock_and_context_controls_share_the_active_document() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("doc.create_cylinder", json!({})).unwrap();
    let before = w.session().revision();
    assert_eq!(
        w.call("ui.isolate", json!({"id":"f1"})).unwrap().result["isolated"],
        "f1"
    );
    assert_eq!(w.session().scene().iter().filter(|e| e.visible).count(), 1);
    w.call("ui.unisolate", json!({})).unwrap();
    assert_eq!(w.session().scene().iter().filter(|e| e.visible).count(), 2);
    assert_eq!(w.session().revision(), before);
    assert_eq!(
        w.call("ui.tab", json!({"tab":"view"})).unwrap().result["tab"],
        "View"
    );
    assert_eq!(
        w.call("ui.right_dock_split", json!({})).unwrap().result["split"],
        true
    );
    assert_eq!(
        w.call("ui.right_dock_split", json!({})).unwrap().result["split"],
        false
    );
    assert_eq!(
        w.call("ui.provenance_toggle", json!({})).unwrap().result["collapsed"],
        false
    );
    assert_eq!(
        w.call("ui.metrics_toggle", json!({})).unwrap().result["collapsed"],
        true
    );
    assert_eq!(
        w.call("ui.tree_menu", json!({"id":"f2"})).unwrap().result["id"],
        "f2"
    );
    assert!(w.call("ui.tree_menu", json!({"id":"missing"})).is_err());
}

#[test]
fn refusal_locates_the_actual_body_and_retries_the_same_command() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"id":"f1","width":20.,"height":20.,"above":5.,"below":5.}),
    )
    .unwrap();
    let rev = w.session().revision();
    w.call("doc.fillet", json!({"id":"f1","radius":12.}))
        .unwrap_err();
    w.call("observe.state", json!({})).ok();
    assert_eq!(
        w.call("ui.refusal_recover", json!({"action":"locate"}))
            .unwrap()
            .result["applied"],
        true
    );
    assert_eq!(w.session().selected_feature_id(), Some("f1"));
    assert_eq!(w.session().revision(), rev);
    assert_eq!(
        w.call("ui.refusal_recover", json!({"action":"reduce_50"}))
            .unwrap()
            .result["applied"],
        true
    );
    assert!(w.session().revision() > rev);
    assert_eq!(
        w.call("ui.dismiss_refusal", json!({})).unwrap().result["dismissed"],
        false
    );
}

#[test]
fn inspector_edits_the_feature_and_history_returns_to_its_tip() {
    use nsh_core::prelude::*;
    use nsh_ui_nsh::{AgentCoreHarness, AgentStep};
    let (mut h, state) = AgentCoreHarness::mount_with(|| {
        let mut w = Workbench::new();
        w.call(
            "doc.create_body",
            json!({"width":6.0,"height":4.0,"above":1.0,"below":1.0}),
        )
        .unwrap();
        w.call("select.entity", json!({"entity":"f1"})).unwrap();
        let state = std::rc::Rc::new(std::cell::RefCell::new(w));
        (
            cadio_app::shell_nsh::workbench(state.clone(), signal(0), view()),
            state,
        )
    });
    let prior = state.borrow().session().revision();
    for name in ["param:width:increase", "history:start", "history:finish"] {
        let r = h.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
        assert!(r[0].ok, "{name}: {r:?}");
        if name == "history:start" {
            assert_eq!(state.borrow().session().rollback(), 0);
        }
    }
    assert!(state.borrow().session().revision() > prior);
    let w = state.borrow();
    let f = w.session().document_feature("f1").unwrap();
    assert!(f.recipe.as_ref().unwrap().params["width"].as_f64().unwrap() > 6.0);
    assert_eq!(w.session().rollback(), 1);
}

#[test]
fn native_feature_double_click_restores_the_timeline_and_focuses_the_real_edit_control() {
    use crate::native_gestures::Mounted;
    use nsh_core::{EventKind, EventPayload, PressEvent};
    let mut ui = Mounted::new(Workbench::new());
    ui.call(
        "doc.create_profile",
        json!({"points":[[0,0],[10,0],[10,6],[0,6]],"above":4.}),
    )
    .unwrap();
    ui.call("doc.create_body", json!({"width":12.})).unwrap();
    let (revision, undo) = {
        let w = ui.state.borrow();
        (w.session().revision(), w.session().undo_depth())
    };
    let press = |ui: &mut Mounted, name: &str, clicks| {
        let node = ui.node(name);
        ui.core_mut().component_event(
            node,
            EventKind::Press,
            &EventPayload::Press(PressEvent {
                clicks,
                ..Default::default()
            }),
        );
        ui.commit();
    };
    press(&mut ui, "history:f1", 1);
    assert_eq!(ui.state.borrow().session().rollback(), 1);
    press(&mut ui, "history:f1", 2);
    assert_eq!(ui.state.borrow().session().rollback(), 2);
    assert_eq!(
        ui.call("observe.sketch", json!({})).unwrap()["edit_target"],
        "f1"
    );
    ui.call("sketch.cancel", json!({})).unwrap();
    assert_eq!(ui.state.borrow().session().revision(), revision, "ui.call");
    ui.call("ui.source_mode", json!({"mode":"rust"})).unwrap();
    assert_eq!(ui.state.borrow().session().revision(), revision, "ui.call");
    press(&mut ui, "history:f2", 1);
    press(&mut ui, "history:f2", 2);
    assert_eq!(ui.state.borrow().session().revision(), revision, "press");
    assert_eq!(
        ui.state.borrow().session().selected_feature_id(),
        Some("f2")
    );
    assert_eq!(ui.last_focus, Some(ui.node("param:width:input")));
    ui.last_focus = None;
    press(&mut ui, "tree:feature:f2", 2);
    assert_eq!(ui.state.borrow().session().revision(), revision, "press");
    assert_eq!(ui.last_focus, Some(ui.node("param:width:input")));
    ui.submit("param:width:input", "16");
    let width = |ui: &Mounted| {
        ui.state
            .borrow()
            .session()
            .document_feature("f2")
            .unwrap()
            .recipe
            .as_ref()
            .unwrap()
            .params["width"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(width(&ui), 16.);
    assert_eq!(ui.state.borrow().session().undo_depth(), undo + 1);
    ui.call("doc.undo", json!({})).unwrap();
    assert_eq!(width(&ui), 12.);
}

use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn the_drawing_projects_the_active_body_without_moving_its_model_camera() {
    let mut workbench = Workbench::new();
    workbench.call("doc.create_cylinder", json!({})).unwrap();
    let revision = workbench.session().revision();
    let camera = *workbench.session().view().camera();
    let opened = workbench
        .call("ui.drawing_view", json!({"open":true}))
        .expect("open the live drawing")
        .result;
    assert_eq!(opened["view_count"], 4);
    assert!(opened["diameter_annotations"].as_u64().unwrap() > 0);
    let shifted = workbench
        .call(
            "ui.drawing_view",
            json!({"pan":[20.,-3.],"zoom":2.,"include_section":true}),
        )
        .unwrap()
        .result;
    assert_eq!(shifted["view_count"], 5);
    assert_eq!(shifted["pan"], json!([20., -3.]));
    assert_eq!(shifted["zoom"], 2.);
    assert_eq!(
        workbench
            .call("ui.drawing_view", json!({"open":false}))
            .unwrap()
            .result["open"],
        false
    );
    assert_eq!(workbench.session().revision(), revision);
    assert_eq!(workbench.session().view().camera(), &camera);
}

#[test]
fn entering_a_sketch_reveals_its_viewport_from_the_drawing_workspace() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call("doc.create_profile", json!({"points":[[0,0],[8,0],[8,6]]}))
        .unwrap();
    for (command, params) in [
        ("sketch.begin", json!({"on_face":false})),
        ("sketch.rounded", json!({})),
        ("sketch.edit", json!({"id":"f1"})),
    ] {
        app.call("ui.drawing_view", json!({"open":true})).unwrap();
        assert!(app.has("drawing:close"));
        assert!(app.call("sketch.edit", json!({"id":"missing"})).is_err());
        assert!(app.has("drawing:close"));

        app.call(command, params).unwrap();
        assert!(!app.has("drawing:close"));
        assert!(app.has("viewport"));
        app.call("sketch.cancel", json!({})).unwrap();
    }
}

#[test]
fn the_mounted_drawing_toolbar_exports_the_document_sheet_and_returns_to_model() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    let tmp = super::tab_contract::TempDirGuard::new("native-drawing");
    let temp = &tmp.0;
    cadio_app::session::program::with_data_dir(temp, || {
        let path = temp.join("bracket.cadio");
        let (mut harness, state) = AgentCoreHarness::mount_with_tokens(
            Some(cadio_app::theme::nsh::default_tokens()),
            move || {
                let mut state = Workbench::new();
                state.set_focus_mode(false);
                state.call("doc.create_body", json!({})).unwrap();
                state
                    .call(
                        "doc.create_drawing_sheet",
                        json!({"name":"bracket","size":"a3","scale":1.}),
                    )
                    .unwrap();
                state.call("doc.add_drawing_view",json!({"sheet":"bracket","view":"front","kind":"orthographic","direction":"front","origin_mm":[20.,40.]})).unwrap();
                state.call("doc.save", json!({"path":path})).unwrap();
                let state = std::rc::Rc::new(std::cell::RefCell::new(state));
                (
                    cadio_app::shell_nsh::workbench(state.clone(), signal(0_u64), view()),
                    state,
                )
            },
        );
        let press = |harness: &mut AgentCoreHarness, id: &str| {
            let reply = harness.act(&[AgentStep::new(id, "press")]);
            assert!(reply[0].ok, "{reply:?}");
        };
        let camera = *state.borrow().session().view().camera();
        let rev = state.borrow().session().revision();
        // The compact Model row also exposes Drawing. Exercise the expanded View entry here.
        press(&mut harness, "cadio.workspace:ribbon");
        press(&mut harness, "cadio.ribbon:tab:View");
        press(&mut harness, "cadio.toolbar:ui.drawing_view");
        let info = state
            .borrow_mut()
            .call("ui.drawing_view", json!({"open":true}))
            .unwrap()
            .result;
        assert_eq!(info["views"], json!(["front"]));
        assert!(info["curves"].as_u64().unwrap() > 0);
        press(&mut harness, "cadio.ribbon:tab:Drawing");
        press(&mut harness, "cadio.drawing:zoom_in");
        assert_eq!(
            state
                .borrow_mut()
                .call("ui.drawing_view", json!({"open":true}))
                .unwrap()
                .result["zoom"],
            1.25
        );
        press(&mut harness, "cadio.drawing:export_sheet");
        assert!(
            std::fs::read(temp.join("bracket_sheet.pdf"))
                .unwrap()
                .starts_with(b"%PDF-")
        );
        press(&mut harness, "cadio.drawing:close");
        assert!(!harness.act(&[AgentStep::new("cadio.drawing:close", "press")])[0].ok);
        assert_eq!(state.borrow().session().view().camera(), &camera);
        assert_eq!(state.borrow().session().revision(), rev);
    });
}

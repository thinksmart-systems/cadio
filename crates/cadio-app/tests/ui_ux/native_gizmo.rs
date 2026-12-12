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

#[test]
fn dragging_a_driven_radius_edits_the_named_diameter_and_preserves_rust_projection() {
    use super::native_gestures::Mounted;
    let temp = super::tab_contract::TempDirGuard::new("driven-radius");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut app = Mounted::new(Workbench::new());
        app.call(
            "ui.open_tab",
            json!({"path":super::gallery::gallery_path("motor_plate.cadio")}),
        )
        .unwrap();
        app.call("select.entity", json!({"entity":"f1"})).unwrap();
        let before = app.call("observe.rust_dsl", json!({})).unwrap();
        assert_eq!(
            app.state.borrow().session().evaluated_parameters()["clearance"],
            -0.5
        );
        let undo = app.state.borrow().session().undo_depth();
        app.call(
            "ui.gizmo_set",
            json!({"handle":"gizmo:radius","value":11.2}),
        )
        .unwrap();
        let rust = app.call("observe.rust_dsl", json!({})).unwrap();
        assert_eq!(rust["complete"], true, "{rust}");
        assert!(rust["source"].as_str().unwrap().contains("22.4"));
        assert!(
            (app.state.borrow().session().evaluated_parameters()["clearance"] - 0.2).abs() < 1e-8
        );
        assert_eq!(app.input_value("inspector:param:bore:input"), "22.4");
        assert_eq!(app.input_value("param:radius:input"), "11.20");
        assert_eq!(app.state.borrow().session().undo_depth(), undo + 1);
        let report = app.call("observe.report", json!({})).unwrap();
        assert!((report["volume"].as_f64().unwrap() - 10331.511705).abs() < 1e-5);
        app.click("appbar:undo");
        let restored = app.call("observe.rust_dsl", json!({})).unwrap();
        assert_eq!(before["source"], restored["source"]);
        assert_eq!(app.input_value("inspector:param:bore:input"), "21");
        assert_eq!(app.input_value("param:radius:input"), "10.50");
    })
}

#[test]
fn inline_bore_diameter_round_trips_and_scales_only_once() {
    use super::native_gestures::Mounted;
    use nsh_core::TouchPhase;
    let temp = super::tab_contract::TempDirGuard::new("bore-input");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut app = Mounted::new(Workbench::new());
        app.call(
            "ui.open_tab",
            json!({"path":super::gallery::gallery_path("motor_plate.cadio")}),
        )
        .unwrap();
        for (entered, expected) in [("21", 21.), ("22.4", 22.4)] {
            app.call("select.entity", json!({"entity":"f1"})).unwrap();
            let node = app.node("gizmo:radius");
            app.touch(node, TouchPhase::Start, 100., 120.);
            app.touch(node, TouchPhase::End, 100., 120.);
            assert_eq!(app.input_value("gizmo:numeric_value"), "21");
            app.submit("gizmo:numeric_value", entered);
            let bore = app.state.borrow().session().evaluated_parameters()["bore"];
            assert!((bore - expected).abs() < 1e-5, "{bore}");
        }
    });
}

#[test]
fn display_and_mate_filter_changes_keep_the_selected_body_as_the_gizmo_target() {
    let mut bench = Workbench::new();
    bench.call("doc.create_body", json!({})).unwrap();
    bench.call("select.entity", json!({"entity":"f1"})).unwrap();
    let body = bench.session().view().selection().picks().to_vec();
    let undo = bench.session().undo_depth();
    for style in ["shaded", "wireframe"] {
        bench.call("view.style", json!({"style":style})).unwrap();
        assert_eq!(bench.session().view().selection().picks(), body);
        bench.call("ui.mate_wizard", json!({})).unwrap();
        assert!(bench.session().view().selection().picks().is_empty());
        bench
            .call("ui.mate_wizard", json!({"cancel":true}))
            .unwrap();
        assert_eq!(bench.session().view().selection().picks(), body);
        assert!(bench.session().selected_planar_face(None).is_none());
    }
    assert_eq!(bench.session().undo_depth(), undo);
    bench
        .call("ui.gizmo_set", json!({"handle":"gizmo:above","value":12.5}))
        .unwrap();
    assert_eq!(bench.session().undo_depth(), undo + 1);
}

#[test]
fn picking_a_body_never_implies_pushing_face_zero() {
    let mut bench = Workbench::new();
    bench
        .call(
            "doc.create_body",
            json!({"width":20,"height":14,"below":4,"above":4}),
        )
        .unwrap();
    let before = bench.session().undo_depth();
    let body = bench
        .call("select.entity", json!({"entity":"f1"}))
        .unwrap()
        .result;
    assert_eq!(body["picks"][0]["kind"], "entity");
    assert!(body["picks"][0]["index"].is_null());
    assert_eq!(
        bench.call("observe.measure", json!({})).unwrap().result["kind"],
        "none"
    );
    assert!(bench.session().selected_planar_face(None).is_none());
    assert!(
        bench
            .call(
                "ui.gizmo_set",
                json!({"handle":"gizmo:face_offset","value":2})
            )
            .is_err()
    );
    bench
        .call("ui.begin_push_pull", json!({"distance":2}))
        .unwrap();
    assert!(
        bench
            .call("ui.begin_push_pull", json!({"commit":true}))
            .is_err()
    );
    assert_eq!(bench.session().undo_depth(), before);
    assert!(bench.task_preview_scene().is_none());
    let face = bench
        .call("select.face", json!({"entity":"f1","index":0}))
        .unwrap()
        .result;
    assert_eq!(face["picks"][0]["kind"], "face");
    assert_eq!(face["picks"][0]["index"], 0);
    assert!(bench.task_preview_scene().is_some());
    bench
        .call("ui.begin_push_pull", json!({"commit":true}))
        .unwrap();
    assert_eq!(bench.session().undo_depth(), before + 1);
    bench.call("doc.undo", json!({})).unwrap();
    assert_eq!(bench.session().undo_depth(), before);
}

#[test]
fn body_actions_stay_distinct_from_face_actions() {
    let mut app = super::native_gestures::Mounted::new(Workbench::new());
    for _ in 0..2 {
        app.call("doc.create_body", json!({})).unwrap();
    }
    app.call("select.entity", json!({"entity":"f2"})).unwrap();
    assert!(app.has("context:action:isolate"));
    assert!(!app.has("context:action:push"));
    app.call("select.entity", json!({"entity":"f1","additive":true}))
        .unwrap();
    assert!(app.has("context:action:difference"));
    app.call("select.face", json!({"entity":"f1","index":0}))
        .unwrap();
    assert!(app.has("context:action:push"));
    assert!(!app.has("context:action:difference"));
}

#[test]
fn preview_tracks_isolation_and_explode_before_during_and_after_an_edit() {
    let mut bench = Workbench::new();
    for _ in 0..2 {
        bench.call("doc.create_body", json!({})).unwrap();
    }
    bench.call("doc.place", json!({"id":"f2","x":80})).unwrap();
    let undo = bench.session().undo_depth();
    bench.call("ui.isolate", json!({"id":"f1"})).unwrap();
    bench
        .call(
            "ui.begin_push_pull",
            json!({"id":"f1","faces":[1],"distance":2}),
        )
        .unwrap();
    let preview = bench.task_preview_scene().unwrap();
    assert!(preview[0].visible);
    assert!(!preview[1].visible);
    bench.call("ui.unisolate", json!({})).unwrap();
    let preview = bench.task_preview_scene().unwrap();
    assert!(preview[1].visible);
    let original = preview[1].bounds().unwrap().center();
    bench.call("view.explode", json!({"factor":75})).unwrap();
    let preview = bench.task_preview_scene().unwrap().to_vec();
    assert!(preview[1].bounds().unwrap().center().x > original.x);
    assert_eq!(bench.session().undo_depth(), undo);
    bench
        .call("ui.begin_push_pull", json!({"commit":true}))
        .unwrap();
    let scene = bench.session().scene();
    assert_eq!(scene.len(), preview.len());
    for (after, before) in scene.iter().zip(preview) {
        assert_eq!(after.visible, before.visible);
        assert_eq!(after.faces, before.faces);
    }
    assert_eq!(bench.session().undo_depth(), undo + 1);
}

#[test]
fn preview_of_one_plate_preserves_its_fasteners_and_updates_its_occurrences() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"width":60,"height":36,"above":4,"below":4}),
    )
    .unwrap();
    w.call("doc.occurrence", json!({"definition":"f1","x":80}))
        .unwrap();
    w.call("doc.create_cylinder", json!({"radius":2,"height":12}))
        .unwrap();
    for i in 0..16 {
        w.call("doc.occurrence", json!({"definition":"f3","x":10*i,"y":24}))
            .unwrap();
    }
    let initial = w.session().scene();
    let undo = w.session().undo_depth();
    for i in 1..=12 {
        w.call(
            "ui.begin_push_pull",
            json!({"id":"f1","faces":[1],"distance":i as f64/4.}),
        )
        .unwrap();
        let preview = w.task_preview_scene().unwrap();
        assert_eq!(&preview[2..], &initial[2..]);
        assert_ne!(preview[0].faces, initial[0].faces);
        assert_ne!(preview[1].faces, initial[1].faces);
        assert_eq!(w.session().undo_depth(), undo);
    }
    let preview = w.task_preview_scene().unwrap().to_vec();
    w.call("ui.begin_push_pull", json!({"commit":true}))
        .unwrap();
    assert_eq!(w.session().scene(), preview);
    assert_eq!(w.session().undo_depth(), undo + 1);
    w.call("doc.undo", json!({})).unwrap();
    assert_eq!(w.session().scene(), initial);
}

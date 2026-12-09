//! Wave 6 desktop shell integration tests: Perspective/Orthographic projection,
//! Zoom-to-Cursor, planar Normal-To, GPU section plane HUD (`section:bar`), exact
//! B-Rep measure HUD (`measure:bar`), right-click `viewport:menu`, and zero
//! chrome-height regression.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_viewer::{Point2, Projection};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    out
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call(cx, view, "system.press", json!({ "name": name }))
}

fn snapshot(cx: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    cx.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> HandleInfo {
    snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> bool {
    snapshot(cx).iter().any(|handle| handle.name == name)
}

#[gpui_kit::test]
fn projection_toggle_cursor_zoom_and_normal_to_work_through_shell_controls(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    let model_tab = find_handle(cx, "ribbon:tab:Model");
    let status_unit = find_handle(cx, "status:unit");

    press(cx, &view, "ribbon:tab:View").expect("switch to View tab");
    assert!(has_handle(cx, "toolbar:view.projection"));
    assert!(has_handle(cx, "toolbar:view.normal_to"));
    assert!(has_handle(cx, "toolbar:view.section"));
    assert!(has_handle(cx, "nav:projection"));

    press(cx, &view, "nav:projection").expect("toggle ortho via nav_bar");
    let ui = call(cx, &view, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui["projection"], json!("orthographic"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Orthographic
    );

    press(cx, &view, "toolbar:view.projection").expect("toggle back via ribbon");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Perspective
    );

    // Refusal before selecting a planar face.
    let err = press(cx, &view, "nav:normal_to").expect_err("normal_to requires face");
    assert!(
        err["message"]
            .as_str()
            .unwrap_or("")
            .contains("planar face")
    );

    let box1 = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create box")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Cursor-pinned zoom keeps world target-plane point fixed under off-centre cursor.
    let vp_handle = find_handle(cx, "viewport");
    let cursor_x = vp_handle.width * 0.78;
    let cursor_y = vp_handle.height * 0.24;
    let (before_world, viewport) = cx.update(|_, cx| {
        let cam = *view.read(cx).session().view().camera();
        let vp = view.read(cx).session().view().viewport();
        let normal = (cam.eye() - cam.target()).normalize().unwrap();
        let pt = cam
            .on_plane(Point2::new(cursor_x, cursor_y), vp, cam.target(), normal)
            .expect("target plane hit");
        (pt, vp)
    });
    call(
        cx,
        &view,
        "view.zoom",
        json!({ "factor": 0.6, "x": cursor_x, "y": cursor_y }),
    )
    .expect("cursor zoom");
    let after_screen = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .view()
            .camera()
            .project(before_world, viewport)
            .expect("still projects")
    });
    assert!((after_screen.screen.x - cursor_x).abs() < 0.75);
    assert!((after_screen.screen.y - cursor_y).abs() < 0.75);

    // Selecting face 0 and pressing nav:normal_to aligns eye normal to face.
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": box1, "index": 0, "additive": false }),
    )
    .expect("select planar face");
    let expected_n = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .selected_planar_face(None)
            .expect("planar frame")
            .normal
    });
    press(cx, &view, "nav:normal_to").expect("normal to selected face");
    let eye_dir = cx.update(|_, cx| {
        let cam = view.read(cx).session().view().camera();
        (cam.eye() - cam.target()).normalize().unwrap()
    });
    let en = cadio_viewer::Vec3::new(
        expected_n.x as f32,
        expected_n.y as f32,
        expected_n.z as f32,
    );
    assert!(eye_dir.dot(en) > 0.999);

    // Chrome heights preserved.
    assert_eq!(find_handle(cx, "ribbon:tab:Model").y, model_tab.y);
    assert_eq!(find_handle(cx, "status:unit").y, status_unit.y);
}

#[gpui_kit::test]
fn section_hud_and_measure_hud_drive_state_and_clean_up_on_close(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let box1 = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("box")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 1. Toggle section via nav:section.
    assert!(!has_handle(cx, "section:bar"));
    press(cx, &view, "nav:section").expect("open section HUD");
    for name in [
        "section:bar",
        "section:axis:x",
        "section:axis:y",
        "section:axis:z",
        "section:minus",
        "section:offset",
        "section:plus",
        "section:flip",
        "section:close",
    ] {
        assert!(has_handle(cx, name), "missing `{name}`");
    }

    press(cx, &view, "section:axis:x").expect("switch section axis X");
    let ui = call(cx, &view, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui["section"]["axis"], json!("x"));

    press(cx, &view, "section:plus").expect("step section offset");
    press(cx, &view, "section:flip").expect("flip section plane");
    let ui2 = call(cx, &view, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui2["section"]["flip"], json!(true));
    assert!(ui2["section"]["offset"].as_f64().unwrap() > ui["section"]["offset"].as_f64().unwrap());

    // 2. Toggle Measure simultaneously (verify non-overlapping stack below section:bar).
    press(cx, &view, "nav:measure").expect("open measure HUD");
    assert!(has_handle(cx, "measure:bar"));
    let sec_bar = find_handle(cx, "section:bar");
    let meas_bar = find_handle(cx, "measure:bar");
    assert!(
        meas_bar.y >= sec_bar.y + sec_bar.height,
        "measure:bar must flow cleanly below section:bar: {sec_bar:?} vs {meas_bar:?}"
    );

    // Find two opposite planar Z faces (+5 and -5 -> 10.0 mm apart).
    let z_faces: Vec<usize> = cx.update(|_, cx| {
        let feat = view
            .read(cx)
            .session()
            .features()
            .iter()
            .find(|f| f.id == box1)
            .unwrap();
        let body = feat.body.as_ref().unwrap();
        body.shells[0]
            .faces
            .iter()
            .enumerate()
            .filter_map(|(i, face)| match body.surface(face.surface) {
                Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z.abs() > 0.9 => {
                    Some(i)
                }
                _ => None,
            })
            .collect()
    });
    assert_eq!(z_faces.len(), 2);
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": box1, "index": z_faces[0], "additive": false }),
    )
    .expect("first face");
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": box1, "index": z_faces[1], "additive": true }),
    )
    .expect("second face");

    let measured = call(cx, &view, "observe.measure", json!({})).expect("observe.measure");
    assert_eq!(measured["primary_label"], json!("Parallel distance"));
    assert!((measured["primary_value"].as_f64().unwrap() - 10.0).abs() < 1e-6);

    let meas_bar_after = find_handle(cx, "measure:bar");
    let meas_close = find_handle(cx, "measure:close");
    assert!(
        meas_close.x + meas_close.width <= meas_bar_after.x + meas_bar_after.width + 0.5,
        "measure:close must stay inside measure:bar horizontally: {meas_close:?} vs {meas_bar_after:?}"
    );

    press(cx, &view, "measure:clear").expect("clear selection from measure card");
    assert!(
        cx.update(|_, cx| view
            .read(cx)
            .session()
            .view()
            .selection()
            .picks()
            .is_empty()),
        "measure:clear clears picks"
    );

    press(cx, &view, "section:close").expect("close section");
    press(cx, &view, "measure:close").expect("close measure");
    assert!(!has_handle(cx, "section:bar"));
    assert!(!has_handle(cx, "measure:bar"));
}

#[gpui_kit::test]
fn viewport_menu_exposes_contextual_actions_and_dismisses_on_escape(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let box1 = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 12.0, "height": 8.0, "below": 3.0, "above": 3.0 }),
    )
    .expect("box")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Planar face selected -> contextual geometry actions.
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": box1, "index": 0, "additive": false }),
    )
    .expect("select face");
    call(
        cx,
        &view,
        "ui.viewport_menu",
        json!({ "x": 360.0, "y": 260.0 }),
    )
    .expect("open face context menu");
    for row in [
        "viewport:menu",
        "viewport:menu:normal_to",
        "viewport:menu:measure",
        "viewport:menu:section",
        "viewport:menu:fillet",
        "viewport:menu:hide",
    ] {
        assert!(has_handle(cx, row), "missing `{row}`");
    }
    assert!(!has_handle(cx, "viewport:menu:fit"));

    // Escape closes viewport:menu first without clearing the selected face.
    call(cx, &view, "ui.escape", json!({})).expect("escape viewport menu");
    assert!(!has_handle(cx, "viewport:menu"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().picks().len()),
        1,
        "first Escape must preserve selection"
    );

    // Background context menu when selection is cleared.
    call(cx, &view, "select.clear", json!({})).expect("clear");
    call(cx, &view, "ui.viewport_menu", json!({})).expect("open empty context menu");
    for row in [
        "viewport:menu:fit",
        "viewport:menu:projection",
        "viewport:menu:section",
        "viewport:menu:measure",
        "viewport:menu:grid",
    ] {
        assert!(has_handle(cx, row), "missing background `{row}`");
    }
    assert!(!has_handle(cx, "viewport:menu:normal_to"));

    press(cx, &view, "viewport:menu:projection").expect("click menu action");
    assert!(!has_handle(cx, "viewport:menu"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Orthographic
    );
}

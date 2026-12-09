//! Wave 3 desktop shell integration tests: interactive 3D ViewCube + axis triad,
//! interactive Sketch HUD with deterministic snap resolution, browser inline
//! visibility toggle, right-click feature context menu, and `ui.task` params pre-fill.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::shell::SketchSnapKind;
use cadio_viewer::{CameraState, NamedView, Viewport};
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
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    })
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<Value, Value> {
    let result = call(cx, view, "system.press", json!({ "name": name }));
    cx.update(|window, cx| window.render_frame(cx));
    result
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

fn centre(handle: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(handle.x + handle.width / 2.0),
        gpui_kit::px(handle.y + handle.height / 2.0),
    )
}

fn click_at(
    cx: &mut gpui_kit::VisualTestContext,
    at: gpui_kit::Point<gpui_kit::Pixels>,
    modifiers: gpui_kit::Modifiers,
) {
    cx.simulate_mouse_down(at, gpui_kit::MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, gpui_kit::MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

fn right_click_at(cx: &mut gpui_kit::VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) {
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, modifiers);
    cx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

fn screen_of(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    world: (f32, f32, f32),
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let handle = snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == "sketch:add" || handle.name == "viewport")
        .expect("no viewport handle");
    let viewport = Viewport::new(handle.width, handle.height);
    let screen = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = *shell.session().view().camera();
        camera
            .project(cadio_viewer::Vec3::new(world.0, world.1, world.2), viewport)
            .unwrap_or_else(|| panic!("{world:?} is not on screen"))
            .screen
    });
    gpui_kit::point(
        gpui_kit::px(handle.x + screen.x),
        gpui_kit::px(handle.y + screen.y),
    )
}

fn yaw_delta(a: f32, b: f32) -> f32 {
    let diff = (a - b).rem_euclid(std::f32::consts::TAU);
    diff.min(std::f32::consts::TAU - diff)
}

fn expected_angles(view: NamedView) -> (f32, f32) {
    let mut cam = CameraState::default();
    cam.set_named_view(view);
    (cam.yaw(), cam.pitch())
}

#[gpui_kit::test]
fn viewcube_and_canonical_strip_controls_switch_views_without_clearing_selection(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("f1");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    cx.update(|window, cx| window.render_frame(cx));

    for name in [
        "viewport:compass",
        "compass:x",
        "compass:y",
        "compass:z",
        "compass:front",
        "compass:top",
        "compass:right",
        "compass:iso",
    ] {
        let h = find_handle(cx, name);
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "`{name}` must have non-zero size: {h:?}"
        );
    }

    // Orbiting changes projected axis chip positions.
    let before_x = find_handle(cx, "compass:x");
    call(
        cx,
        &view,
        "view.orbit",
        json!({ "yaw": 0.6, "pitch": -0.3 }),
    )
    .expect("orbit");
    cx.update(|window, cx| window.render_frame(cx));
    let after_x = find_handle(cx, "compass:x");
    assert!(
        (before_x.x - after_x.x).hypot(before_x.y - after_x.y) > 1.0,
        "compass:x must move when camera orbits: {before_x:?} -> {after_x:?}"
    );

    // Click each canonical strip pill and check camera angles + preserved selection.
    for (handle_name, expected_view) in [
        ("compass:front", NamedView::Front),
        ("compass:top", NamedView::Top),
        ("compass:right", NamedView::Right),
        ("compass:iso", NamedView::Iso),
    ] {
        let h = find_handle(cx, handle_name);
        assert_eq!(h.command.as_deref(), Some("view.named"));
        click_at(cx, centre(&h), gpui_kit::Modifiers::default());

        let (cam, selected) = cx.update(|_, cx| {
            let s = view.read(cx);
            (
                *s.session().view().camera(),
                s.session().selected_feature_ids(),
            )
        });
        let (eyaw, epitch) = expected_angles(expected_view);
        assert!(
            yaw_delta(cam.yaw(), eyaw) < 1e-3 && (cam.pitch() - epitch).abs() < 1e-3,
            "`{handle_name}` camera ({}, {}) != expected ({eyaw}, {epitch})",
            cam.yaw(),
            cam.pitch()
        );
        assert_eq!(
            selected,
            vec!["f1".to_owned()],
            "clicking `{handle_name}` must not clear viewport selection"
        );

        // Even at polar Top pitch, all 3 axis chips remain finite inside the 76x76 cube box.
        let compass_box = find_handle(cx, "viewport:compass");
        for axis in ["compass:x", "compass:y", "compass:z"] {
            let ah = find_handle(cx, axis);
            assert!(
                ah.x.is_finite()
                    && ah.y.is_finite()
                    && ah.x >= compass_box.x
                    && ah.x + ah.width <= compass_box.x + compass_box.width + 1.0
                    && ah.y >= compass_box.y
                    && ah.y + ah.height <= compass_box.y + 76.0,
                "`{axis}` collapsed or escaped ViewCube in {expected_view:?}: {ah:?} in {compass_box:?}"
            );
        }
    }

    // Clicking empty cube area inside `viewport:compass` must NOT clear selection or orbit.
    let before_cam = cx.update(|_, cx| *view.read(cx).session().view().camera());
    let compass_box = find_handle(cx, "viewport:compass");
    let cube_corner = gpui_kit::point(
        gpui_kit::px(compass_box.x + compass_box.width / 2.0 - 30.0),
        gpui_kit::px(compass_box.y + 8.0),
    );
    click_at(cx, cube_corner, gpui_kit::Modifiers::default());
    let (after_cam, selected) = cx.update(|_, cx| {
        let s = view.read(cx);
        (
            *s.session().view().camera(),
            s.session().selected_feature_ids(),
        )
    });
    assert_eq!(before_cam, after_cam);
    assert_eq!(selected, vec!["f1".to_owned()]);

    // `viewport:compass` keeps an exact 88 px shared card width for both the ViewCube and
    // the F/T/R/Iso named-view strip, with symmetric left/right inset padding.
    let compass_box = find_handle(cx, "viewport:compass");
    assert!(
        (compass_box.width - 88.0).abs() <= 0.5,
        "compass card width must be 88 px, got {}",
        compass_box.width
    );
    let front_btn = find_handle(cx, "compass:front");
    let iso_btn = find_handle(cx, "compass:iso");
    let left_pad = front_btn.x - compass_box.x;
    let right_pad = (compass_box.x + compass_box.width) - (iso_btn.x + iso_btn.width);
    assert!(
        front_btn.x >= compass_box.x
            && iso_btn.x + iso_btn.width <= compass_box.x + compass_box.width
            && (left_pad - right_pad).abs() <= 1.5,
        "strip buttons must fit symmetrically inside 88 px compass card: left_pad={left_pad}, right_pad={right_pad}, compass={compass_box:?}, front={front_btn:?}, iso={iso_btn:?}"
    );

    // `system.press` on all 7 controls routes through `view.named`.
    for (handle_name, view_name, expected_view) in [
        ("compass:x", "right", NamedView::Right),
        ("compass:y", "top", NamedView::Top),
        ("compass:z", "front", NamedView::Front),
        ("compass:front", "front", NamedView::Front),
        ("compass:top", "top", NamedView::Top),
        ("compass:right", "right", NamedView::Right),
        ("compass:iso", "iso", NamedView::Iso),
    ] {
        let h = find_handle(cx, handle_name);
        assert_eq!(h.params, Some(json!({ "name": view_name })));
        let out = press(cx, &view, handle_name).expect("press compass control");
        assert_eq!(out["command"], json!("view.named"));
        let cam = cx.update(|_, cx| *view.read(cx).session().view().camera());
        let (eyaw, epitch) = expected_angles(expected_view);
        assert!(yaw_delta(cam.yaw(), eyaw) < 1e-3 && (cam.pitch() - epitch).abs() < 1e-3);
    }
}

#[gpui_kit::test]
fn sketch_hud_tracks_plane_cursor_readout_toggle_snap_and_closes_loop(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("sketch.begin");
    cx.update(|window, cx| window.render_frame(cx));

    for name in [
        "sketch:bar",
        "sketch:readout",
        "sketch:snap",
        "sketch:arc",
        "sketch:depth",
        "sketch:close",
        "sketch:cancel",
        "sketch:add",
    ] {
        let h = find_handle(cx, name);
        assert!(h.width > 0.0 && h.height > 0.0, "`{name}` missing");
    }

    assert!(!cx.update(|_, cx| view.read(cx).sketch_grid_snap()));
    let initial_summary = cx
        .update(|_, cx| view.read(cx).sketch_hud_summary())
        .expect("summary in sketch mode");
    assert!(
        initial_summary.contains("XY") && initial_summary.contains("--"),
        "initial readout before pointer move: {initial_summary}"
    );

    // 1. Move near origin -> Origin snap.
    let near_origin = screen_of(&view, cx, (0.06, -0.05, 0.0));
    let no_mod = gpui_kit::Modifiers::default();
    cx.simulate_mouse_move(near_origin, None, no_mod);
    cx.update(|window, cx| window.render_frame(cx));
    let (cursor, snap, summary) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.sketch_cursor(), s.sketch_snap(), s.sketch_hud_summary())
    });
    assert_eq!(cursor, Some(cadio_model::Point2::new(0.0, 0.0)));
    assert_eq!(snap, Some(SketchSnapKind::Origin));
    let summary = summary.unwrap();
    assert!(summary.contains("ORIGIN"), "expected ORIGIN in {summary}");

    let bar_h = find_handle(cx, "sketch:bar");
    let add_h = find_handle(cx, "sketch:add");
    assert!(
        bar_h.x < add_h.x + 30.0 && bar_h.y < add_h.y + 30.0,
        "sketch:bar must sit at top-left of viewport: bar={bar_h:?} add={add_h:?}"
    );

    // Commit point 0 at (0, 0).
    click_at(cx, near_origin, no_mod);
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 1);

    // 2. Move near (1.6, 0.04) -> soft Horizontal snap to (1.6, 0.0).
    let near_horiz = screen_of(&view, cx, (1.6, 0.04, 0.0));
    cx.simulate_mouse_move(near_horiz, None, no_mod);
    cx.update(|window, cx| window.render_frame(cx));
    let (cursor, snap, summary) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.sketch_cursor(), s.sketch_snap(), s.sketch_hud_summary())
    });
    assert_eq!(cursor, Some(cadio_model::Point2::new(1.6, 0.0)));
    assert_eq!(snap, Some(SketchSnapKind::Horizontal));
    let summary = summary.unwrap();
    assert!(
        summary.contains("H") && summary.contains("1.60") && summary.contains("0°"),
        "expected H + L=1.60 + 0 deg in {summary}"
    );

    // Commit point 1 at (1.6, 0.0).
    click_at(cx, near_horiz, no_mod);

    // 3. Move to (1.8, 0.9) with Shift held -> forced Vertical lock (1.6, 0.9).
    let shift = gpui_kit::Modifiers {
        shift: true,
        ..gpui_kit::Modifiers::default()
    };
    let shift_target = screen_of(&view, cx, (1.8, 0.9, 0.0));
    cx.simulate_mouse_move(shift_target, None, shift);
    cx.update(|window, cx| window.render_frame(cx));
    let (cursor, snap) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.sketch_cursor(), s.sketch_snap())
    });
    assert_eq!(cursor, Some(cadio_model::Point2::new(1.6, 0.9)));
    assert_eq!(snap, Some(SketchSnapKind::Vertical));

    // Commit point 2 with Shift held at (1.6, 0.9).
    click_at(cx, shift_target, shift);
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 3);

    // `sketch.close` with 2 points or invalid loop check: verify pressing sketch:snap toggles Grid snap.
    press(cx, &view, "sketch:snap").expect("toggle grid snap");
    assert!(cx.update(|_, cx| view.read(cx).sketch_grid_snap()));

    // Move to (0.32, 1.35) -> snaps to 1 mm Grid (0.0, 1.0).
    let grid_target = screen_of(&view, cx, (0.32, 1.35, 0.0));
    cx.simulate_mouse_move(grid_target, None, no_mod);
    cx.update(|window, cx| window.render_frame(cx));
    let (cursor, snap, summary) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.sketch_cursor(), s.sketch_snap(), s.sketch_hud_summary())
    });
    assert_eq!(cursor, Some(cadio_model::Point2::new(0.0, 1.0)));
    assert_eq!(snap, Some(SketchSnapKind::Grid));
    assert!(summary.unwrap().contains("GRID"));

    click_at(cx, grid_target, no_mod);
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 4);

    // Turn off grid snap via clicking `sketch:snap` control directly.
    let snap_btn = find_handle(cx, "sketch:snap");
    click_at(cx, centre(&snap_btn), no_mod);
    assert!(!cx.update(|_, cx| view.read(cx).sketch_grid_snap()));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_points()),
        4,
        "clicking sketch:snap must not add a sketch point"
    );

    // 4. Move within 12 px of first point (0, 0) -> CloseLoop snap, then click closes into body!
    let first_pt = screen_of(&view, cx, (0.0, 0.0, 0.0));
    let close_pt = gpui_kit::point(
        first_pt.x + gpui_kit::px(5.0),
        first_pt.y - gpui_kit::px(4.0),
    );
    cx.simulate_mouse_move(close_pt, None, no_mod);
    cx.update(|window, cx| window.render_frame(cx));
    let (cursor, snap, summary) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.sketch_cursor(), s.sketch_snap(), s.sketch_hud_summary())
    });
    assert_eq!(cursor, Some(cadio_model::Point2::new(0.0, 0.0)));
    assert_eq!(snap, Some(SketchSnapKind::CloseLoop));
    assert!(summary.unwrap().contains("CLOSE"));

    click_at(cx, close_pt, no_mod);
    let (features_len, points_left) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.session().features().len(), s.sketch_points())
    });
    assert_eq!(features_len, 1, "CloseLoop click must commit solid body");
    assert_eq!(points_left, 0, "sketch closes after commit");

    // 5. Edge-on plane miss clears cursor cleanly without NaNs or errors, and <3 points close refuses.
    call(cx, &view, "view.named", json!({ "name": "iso" })).expect("iso view");
    call(cx, &view, "sketch.begin", json!({ "plane": "xz" })).expect("sketch on xz");
    cx.update(|window, cx| window.render_frame(cx));
    let on_xz = screen_of(&view, cx, (1.0, 0.0, 0.5));
    cx.simulate_mouse_move(on_xz, None, no_mod);
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|_, cx| view.read(cx).sketch_cursor().is_some()));

    call(cx, &view, "view.named", json!({ "name": "front" })).expect("front view (xz edge-on)");
    cx.update(|window, cx| window.render_frame(cx));
    let vp = find_handle(cx, "sketch:add");
    cx.simulate_mouse_move(centre(&vp), None, no_mod);
    cx.update(|window, cx| window.render_frame(cx));
    let (cursor, snap) = cx.update(|_, cx| {
        let s = view.read(cx);
        (s.sketch_cursor(), s.sketch_snap())
    });
    assert_eq!(cursor, None);
    assert_eq!(snap, None);

    let refused = call(cx, &view, "sketch.close", json!({}))
        .expect_err("sketch.close with <3 points must refuse");
    assert_eq!(refused["kind"], json!("refused"));
    assert!(cx.update(|_, cx| view.read(cx).sketch_hud_summary().is_some()));
}

#[gpui_kit::test]
fn browser_inline_visibility_toggles_without_blocking_center_selection(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({ "width": 24.0 })).expect("f1");
    call(cx, &view, "doc.create_body", json!({ "width": 10.0 })).expect("f2");
    call(cx, &view, "view.fit", json!({})).expect("fit");
    cx.update(|window, cx| window.render_frame(cx));

    // Trailing `tree:vis:{id}` sits right of row centre so center clicks/shift-clicks stay clear.
    for id in ["f1", "f2"] {
        let row = find_handle(cx, &format!("tree:feature:{id}"));
        let vis = find_handle(cx, &format!("tree:vis:{id}"));
        assert_eq!(vis.command.as_deref(), Some("doc.set_hidden"));
        assert!(
            vis.x > row.x + row.width * 0.5,
            "eye button {vis:?} must leave row center clear: {row:?}"
        );
    }

    let f1_row = find_handle(cx, "tree:feature:f1");
    let f2_row = find_handle(cx, "tree:feature:f2");
    click_at(cx, centre(&f1_row), gpui_kit::Modifiers::default());
    click_at(
        cx,
        centre(&f2_row),
        gpui_kit::Modifiers {
            shift: true,
            ..gpui_kit::Modifiers::default()
        },
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec!["f1".to_owned(), "f2".to_owned()],
        "center click + shift-click must multi-select f1 and f2"
    );

    // Click inline visibility eye on `f1`: hides `f1`, forgets `f1` selection, leaves `f2` selected.
    let vis_f1 = find_handle(cx, "tree:vis:f1");
    click_at(cx, centre(&vis_f1), gpui_kit::Modifiers::default());
    let (f1_hidden, selected, f1_scene_visible) = cx.update(|_, cx| {
        let s = view.read(cx);
        let vis = s
            .session()
            .scene()
            .into_iter()
            .find(|e| e.id.to_string() == "f1")
            .expect("f1 in scene")
            .visible;
        (
            s.session().features()[0].hidden,
            s.session().selected_feature_ids(),
            vis,
        )
    });
    assert!(f1_hidden, "f1 must be hidden");
    assert!(!f1_scene_visible, "f1 scene entity must not be visible");
    assert_eq!(
        selected,
        vec!["f2".to_owned()],
        "hiding f1 must forget f1 selection without selecting f1 via parent row"
    );
    assert_eq!(
        find_handle(cx, "tree:vis:f1").params,
        Some(json!({ "id": "f1", "hidden": false }))
    );

    let hidden_gpu = cx.update(|_, cx| view.update(cx, |s, _| s.gpu_frame()));

    // Undo restores `f1` visibility (and GPU pixels when GPU is present).
    call(cx, &view, "doc.undo", json!({})).expect("undo hide");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!cx.update(|_, cx| view.read(cx).session().features()[0].hidden));
    assert_eq!(
        find_handle(cx, "tree:vis:f1").params,
        Some(json!({ "id": "f1", "hidden": true }))
    );
    if let Some((hidden_pixels, _)) = hidden_gpu {
        let (restored_pixels, _) = cx
            .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
            .expect("gpu frame after undo");
        assert_ne!(
            hidden_pixels, restored_pixels,
            "restoring hidden feature f1 must update GPU viewport pixels"
        );
    }
}

#[gpui_kit::test]
fn browser_context_menu_actions_rename_prefill_and_dismissal_triggers(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("f1");
    call(cx, &view, "doc.create_body", json!({})).expect("f2");
    call(cx, &view, "select.entity", json!({ "entity": "f2" })).expect("select f2");
    cx.update(|window, cx| window.render_frame(cx));

    // Unknown id refuses `ui.tree_menu`.
    let missing = call(cx, &view, "ui.tree_menu", json!({ "id": "missing" }))
        .expect_err("unknown id must refuse");
    assert_eq!(missing["kind"], json!("refused"));
    assert!(!has_handle(cx, "tree:menu"));

    // Invalid non-object `params` refuses `ui.task`.
    let bad_task = call(
        cx,
        &view,
        "ui.task",
        json!({ "command": "doc.shell", "params": "invalid" }),
    )
    .expect_err("non-object params must refuse");
    assert_eq!(bad_task["kind"], json!("invalid_params"));

    // 1. Right-click `tree:feature:f1` opens `tree:menu` with all 5 action rows.
    let f1_row = find_handle(cx, "tree:feature:f1");
    right_click_at(cx, centre(&f1_row));
    for name in [
        "tree:menu",
        "tree:menu:visibility",
        "tree:menu:suppress",
        "tree:menu:rollback",
        "tree:menu:rename",
        "tree:menu:delete",
    ] {
        assert!(has_handle(cx, name), "missing context menu handle `{name}`");
    }

    // Trigger 1: `ui.escape` closes `tree:menu` without clearing `f2` selection.
    let esc = call(cx, &view, "ui.escape", json!({})).expect("escape menu");
    assert_eq!(esc["escaped"], json!("tree_menu"));
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "tree:menu"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec!["f2".to_owned()],
        "ui.escape dismissing tree:menu must preserve selection"
    );

    // Trigger 2: Programmatic `ui.tree_menu` opens menu, viewport pointer down dismisses it.
    call(cx, &view, "ui.tree_menu", json!({ "id": "f1" })).expect("open tree menu");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "tree:menu"));
    let vp = find_handle(cx, "viewport");
    let corner = gpui_kit::point(gpui_kit::px(vp.x + 20.0), gpui_kit::px(vp.y + 20.0));
    cx.simulate_mouse_down(
        corner,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        corner,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        !has_handle(cx, "tree:menu"),
        "viewport drag/press must dismiss tree:menu"
    );

    // Trigger 3: Document change dismisses `tree:menu`.
    call(cx, &view, "ui.tree_menu", json!({ "id": "f1" })).expect("open tree menu");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "tree:menu"));
    call(cx, &view, "doc.create_body", json!({})).expect("f3");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        !has_handle(cx, "tree:menu"),
        "document change must dismiss tree:menu"
    );

    // Trigger 4 + Row 1: Visibility.
    call(cx, &view, "ui.tree_menu", json!({ "id": "f1" })).expect("open menu for f1");
    cx.update(|window, cx| window.render_frame(cx));
    let vis_row = find_handle(cx, "tree:menu:visibility");
    click_at(cx, centre(&vis_row), gpui_kit::Modifiers::default());
    assert!(!has_handle(cx, "tree:menu"));
    assert!(cx.update(|_, cx| view.read(cx).session().features()[0].hidden));

    // Row 2: Suppress / Unsuppress.
    call(cx, &view, "ui.tree_menu", json!({ "id": "f1" })).expect("open menu for f1");
    cx.update(|window, cx| window.render_frame(cx));
    let sup_row = find_handle(cx, "tree:menu:suppress");
    click_at(cx, centre(&sup_row), gpui_kit::Modifiers::default());
    assert!(!has_handle(cx, "tree:menu"));
    assert!(cx.update(|_, cx| view.read(cx).session().features()[0].suppressed));

    // Row 3: Rollback here (active f2 -> index 1) and Roll forward here (rolled back f2 -> index 2).
    call(cx, &view, "ui.tree_menu", json!({ "id": "f2" })).expect("open menu for f2");
    cx.update(|window, cx| window.render_frame(cx));
    let rb_row = find_handle(cx, "tree:menu:rollback");
    assert_eq!(rb_row.params, Some(json!({ "index": 1 })));
    click_at(cx, centre(&rb_row), gpui_kit::Modifiers::default());
    assert!(!has_handle(cx, "tree:menu"));
    assert_eq!(cx.update(|_, cx| view.read(cx).session().rollback()), 1);

    call(cx, &view, "ui.tree_menu", json!({ "id": "f2" })).expect("reopen menu for rolled back f2");
    cx.update(|window, cx| window.render_frame(cx));
    let rf_row = find_handle(cx, "tree:menu:rollback");
    assert_eq!(rf_row.params, Some(json!({ "index": 2 })));
    press(cx, &view, "tree:menu:rollback").expect("press roll forward");
    assert!(!has_handle(cx, "tree:menu"));
    assert_eq!(cx.update(|_, cx| view.read(cx).session().rollback()), 2);
    call(cx, &view, "doc.rollback", json!({ "index": 3 })).expect("restore rollback to end");

    // Row 4: Rename opens pre-filled `ui.task` for `doc.rename_feature` with `name` focused.
    let old_name = cx.update(|_, cx| view.read(cx).session().features()[0].name.clone());
    call(cx, &view, "ui.tree_menu", json!({ "id": "f1" })).expect("open menu for rename");
    cx.update(|window, cx| window.render_frame(cx));
    let rename_row = find_handle(cx, "tree:menu:rename");
    assert_eq!(
        rename_row.params,
        Some(json!({
            "command": "doc.rename_feature",
            "params": { "id": "f1", "name": old_name },
        }))
    );
    click_at(cx, centre(&rename_row), gpui_kit::Modifiers::default());
    assert!(!has_handle(cx, "tree:menu"));
    assert!(has_handle(cx, "task:commit"));
    assert!(has_handle(cx, "task:input:name"));

    // Type suffix and press Enter to commit rename directly from focused text field.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("space P r o enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "task:commit"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features()[0].name.clone()),
        format!("{old_name} Pro")
    );

    // Row 5: Delete removes `f3`.
    call(cx, &view, "ui.tree_menu", json!({ "id": "f3" })).expect("open menu for delete");
    cx.update(|window, cx| window.render_frame(cx));
    let del_row = find_handle(cx, "tree:menu:delete");
    click_at(cx, centre(&del_row), gpui_kit::Modifiers::default());
    assert!(!has_handle(cx, "tree:menu"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        2
    );
}

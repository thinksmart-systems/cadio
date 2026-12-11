//! Wave 8 desktop shell integration tests: 3D direct-manipulation gizmos
//! (`Dimension` & `Move` triad), live non-mutating pre-commit task preview +
//! early refusal highlighting, selection slot auto-filtering + `task:banner`,
//! and viewport `Window` / `Crossing` marquee selection.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_viewer::{PickFilter, Viewport};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{MouseButton, TestAppContext};
use serde_json::{Value, json};

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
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

fn screen_of(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    world: (f32, f32, f32),
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let handle = snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == "viewport")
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

fn box_screen_bounds(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    lo: (f32, f32, f32),
    hi: (f32, f32, f32),
) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for x in [lo.0, hi.0] {
        for y in [lo.1, hi.1] {
            for z in [lo.2, hi.2] {
                let p = screen_of(view, cx, (x, y, z));
                min_x = min_x.min(f32::from(p.x));
                min_y = min_y.min(f32::from(p.y));
                max_x = max_x.max(f32::from(p.x));
                max_y = max_y.max(f32::from(p.y));
            }
        }
    }
    (min_x, min_y, max_x, max_y)
}

#[gpui_kit::test]
fn gizmo_dimension_drag_and_move_triad_edit_committed_body_in_single_undo(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");

    // 1. Dimension gizmo handles appear outside body center and strictly inside viewport bounds.
    let vp = find_handle(cx, "viewport");
    let above_tip = find_handle(cx, "gizmo:above");
    let width_tip = find_handle(cx, "gizmo:width");
    let body_center = screen_of(&view, cx, (0.0, 0.0, 0.0));
    let tip_cx = above_tip.x + above_tip.width * 0.5;
    let tip_cy = above_tip.y + above_tip.height * 0.5;
    assert!(
        tip_cx >= vp.x && tip_cx <= vp.x + vp.width && tip_cy >= vp.y && tip_cy <= vp.y + vp.height,
        "gizmo:above must lie inside viewport bounds ({above_tip:?} vs {vp:?})"
    );
    assert!(
        (tip_cx - f32::from(body_center.x)).hypot(tip_cy - f32::from(body_center.y)) > 20.0,
        "gizmo tip must sit outside body center ({above_tip:?} vs {width_tip:?})"
    );

    let vol0 = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol0 - 2000.0).abs() < 1e-6);

    // 2. Drag `gizmo:above` by +4.0 -> total height becomes 14.0 (vol 2800), single undo restores 2000.
    let dragged = call(
        cx,
        &view,
        "ui.gizmo_drag",
        json!({ "handle": "gizmo:above", "delta": 4.0 }),
    )
    .expect("drag gizmo:above");
    assert_eq!(dragged["applied"], json!(true));
    let vol1 = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol1 - 2800.0).abs() < 1e-4, "expected 2800.0, got {vol1}");

    call(cx, &view, "doc.undo", json!({})).expect("single undo dimension drag");
    let vol_undone = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol_undone - 2000.0).abs() < 1e-6);

    // 3. Switch to Move triad with `g` key, verify X/Y/Z handles, drag X by +6.0, single undo restores 0.
    cx.simulate_keystrokes("g");
    cx.update(|window, cx| window.render_frame(cx));
    for name in ["gizmo:move:x", "gizmo:move:y", "gizmo:move:z"] {
        let h = find_handle(cx, name);
        let hx = h.x + h.width * 0.5;
        let hy = h.y + h.height * 0.5;
        assert!(
            hx >= vp.x && hx <= vp.x + vp.width && hy >= vp.y && hy <= vp.y + vp.height,
            "Move triad handle `{name}` must lie inside viewport ({h:?} vs {vp:?})"
        );
    }

    call(
        cx,
        &view,
        "ui.gizmo_drag",
        json!({ "handle": "gizmo:move:x", "delta": 6.0 }),
    )
    .expect("drag gizmo:move:x");
    let x1 = cx.update(|_, cx| view.read(cx).session().features()[0].placement.x);
    assert!((x1 - 6.0).abs() < 1e-6, "expected x=6.0, got {x1}");

    call(cx, &view, "doc.undo", json!({})).expect("single undo move drag");
    let x0 = cx.update(|_, cx| view.read(cx).session().features()[0].placement.x);
    assert!(
        x0.abs() < 1e-6,
        "expected x=0.0 after single undo, got {x0}"
    );
}

#[gpui_kit::test]
fn task_live_preview_and_selection_slots_preview_fillet_boolean_and_refusals(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");

    let rev_before = cx.update(|_, cx| view.read(cx).session().revision());

    // 1. Open Fillet task: auto-switches PickFilter to Edges, publishes banner/preview/edges/gizmo.
    call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("open fillet task");
    let filter = cx.update(|_, cx| view.read(cx).session().view().selection().filter());
    assert_eq!(filter, PickFilter::Edges, "Fillet auto-switches to Edges");
    for h in [
        "task:banner",
        "task:preview_toggle",
        "task:preview_status",
        "task:edges",
        "gizmo:radius",
    ] {
        assert!(has_handle(cx, h), "missing handle `{h}` on fillet task");
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before,
        "opening live task preview must not mutate revision"
    );

    // Drag `gizmo:radius` pre-commit and verify revision stays unchanged and preview entity renders.
    call(
        cx,
        &view,
        "ui.gizmo_drag",
        json!({ "handle": "gizmo:radius", "delta": 0.5 }),
    )
    .expect("drag fillet gizmo");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before
    );
    let hl_preview = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert!(
        !hl_preview.is_empty(),
        "live preview must produce highlight descriptors"
    );

    // Oversized radius triggers pre-commit Refused highlight before clicking Commit.
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "radius", "value": 100.0 }),
    )
    .expect("set oversize radius");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before
    );
    let hl_refused = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert!(
        !hl_refused.is_empty(),
        "pre-commit refusal must highlight conflicting entity"
    );

    // Cancel task restores PickFilter::Both and preserved selection on f1.
    call(cx, &view, "ui.task_preview", json!({ "enabled": false })).expect("disable preview");
    call(cx, &view, "ui.task_cancel", json!({})).expect("cancel task");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Both
    );
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .session()
            .selected_feature_id()
            .map(str::to_owned)),
        Some("f1".to_owned())
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before
    );

    // 2. Boolean cut preview & slot clear/focus.
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 8.0, "height": 8.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create overlapping f2");
    call(cx, &view, "doc.place", json!({ "id": "f2", "x": 4.0 })).expect("center f2 for cut");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("sel f1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("add f2");

    call(
        cx,
        &view,
        "ui.task",
        json!({ "command": "doc.boolean", "params": { "operation": "difference" } }),
    )
    .expect("open boolean difference");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Faces
    );
    call(cx, &view, "ui.task_preview", json!({ "enabled": true })).expect("enable preview");
    assert!(has_handle(cx, "task:slot_clear:b"));
    press(cx, &view, "task:slot_clear:b").expect("clear b slot");
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "b", "value": "f2" }),
    )
    .expect("restore b slot");

    // Disable preview -> dual semantic slot highlights on f1 and f2.
    call(cx, &view, "ui.task_preview", json!({ "enabled": false })).expect("disable preview");
    let hl_slots = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert!(hl_slots.len() >= 2, "slot role highlights must appear");

    // Commit exact boolean cut and restore PickFilter::Both.
    call(cx, &view, "ui.task_commit", json!({})).expect("commit boolean");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Both
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        3
    );

    // 3. Open `doc.shell` with live preview enabled -> `gizmo:wall` stays inside viewport bounds.
    call(cx, &view, "select.entity", json!({ "entity": "f3" })).expect("select boolean result f3");
    call(cx, &view, "ui.task_preview", json!({ "enabled": true })).expect("enable shell preview");
    call(cx, &view, "ui.task", json!({ "command": "doc.shell" })).expect("open shell task");
    let vp = find_handle(cx, "viewport");
    let wall = find_handle(cx, "gizmo:wall");
    let wx = wall.x + wall.width * 0.5;
    let wy = wall.y + wall.height * 0.5;
    assert!(
        wx >= vp.x && wx <= vp.x + vp.width && wy >= vp.y && wy <= vp.y + vp.height,
        "gizmo:wall under live shell preview must lie inside viewport ({wall:?} vs {vp:?})"
    );
    call(cx, &view, "ui.task_cancel", json!({})).expect("cancel shell task");
}

#[gpui_kit::test]
fn marquee_window_and_crossing_box_select_and_fillet_edge_sync(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f2");
    call(cx, &view, "doc.place", json!({ "id": "f2", "x": 40.0 })).expect("separate f2");
    call(cx, &view, "view.fit", json!({})).expect("fit");

    // 1. Toggle box-select mode via `w` shortcut & verify Escape clears box mode before selection.
    assert!(has_handle(cx, "nav:box_select"));
    cx.simulate_keystrokes("w");
    cx.update(|window, cx| window.render_frame(cx));
    let esc = call(cx, &view, "ui.escape", json!({})).expect("escape exits box_select_mode");
    assert_eq!(esc["escaped"], json!("box_select"));

    // 2. Window drag left-to-right enclosing f1 (and grazing towards f2's center) selects only f1.
    call(cx, &view, "select.box_mode", json!({ "enabled": true })).expect("arm box mode");
    let vp = find_handle(cx, "viewport");
    let (min_x, min_y, _max_x, max_y) =
        box_screen_bounds(&view, cx, (-5.0, -5.0, -5.0), (5.0, 5.0, 5.0));
    let f2_center = screen_of(&view, cx, (40.0, 0.0, 0.0));
    let win_start = gpui_kit::point(
        gpui_kit::px((min_x - 8.0).clamp(vp.x + 2.0, vp.x + vp.width - 2.0)),
        gpui_kit::px((min_y - 8.0).clamp(vp.y + 2.0, vp.y + vp.height - 2.0)),
    );
    let win_end = gpui_kit::point(
        gpui_kit::px(f32::from(f2_center.x).clamp(vp.x + 2.0, vp.x + vp.width - 2.0)),
        gpui_kit::px((max_y + 8.0).clamp(vp.y + 2.0, vp.y + vp.height - 2.0)),
    );

    cx.simulate_mouse_down(win_start, MouseButton::Left, gpui_kit::Modifiers::default());
    cx.simulate_mouse_move(
        win_end,
        Some(MouseButton::Left),
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "viewport:marquee"),
        "active marquee drag must show viewport:marquee badge"
    );
    cx.simulate_mouse_up(win_end, MouseButton::Left, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "viewport:marquee"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec!["f1".to_owned()]
    );

    // 3. Crossing drag right-to-left selects both f1 and f2.
    cx.simulate_mouse_down(win_end, MouseButton::Left, gpui_kit::Modifiers::default());
    cx.simulate_mouse_move(
        win_start,
        Some(MouseButton::Left),
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(win_start, MouseButton::Left, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec!["f1".to_owned(), "f2".to_owned()]
    );

    // 4. Switch to Top view & Edges filter: Crossing marquee across mid-height of f1 grabs 4
    // vertical fillet edges, seeds `doc.fillet`, and `task:edges:clear` clears them cleanly.
    call(cx, &view, "select.clear", json!({})).expect("clear selection");
    call(cx, &view, "view.named", json!({ "name": "top" })).expect("top view");
    call(cx, &view, "select.filter", json!({ "filter": "edges" })).expect("edges filter");
    let (t_min_x, t_min_y, t_max_x, t_max_y) =
        box_screen_bounds(&view, cx, (-5.0, -5.0, -5.0), (5.0, 5.0, 5.0));
    let mid_y = (t_min_y + t_max_y) * 0.5;
    let edge_start = gpui_kit::point(
        gpui_kit::px((t_max_x + 8.0).clamp(vp.x + 2.0, vp.x + vp.width - 2.0)),
        gpui_kit::px((mid_y + 2.0).clamp(vp.y + 2.0, vp.y + vp.height - 2.0)),
    );
    let edge_end = gpui_kit::point(
        gpui_kit::px((t_min_x - 8.0).clamp(vp.x + 2.0, vp.x + vp.width - 2.0)),
        gpui_kit::px((mid_y - 2.0).clamp(vp.y + 2.0, vp.y + vp.height - 2.0)),
    );
    cx.simulate_mouse_down(
        edge_start,
        MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_move(
        edge_end,
        Some(MouseButton::Left),
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(edge_end, MouseButton::Left, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));

    let v_edges = cx.update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"));
    assert_eq!(v_edges.as_ref().map(Vec::len), Some(4));

    call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("open fillet task");
    assert!(has_handle(cx, "task:edges"));
    assert!(has_handle(cx, "task:edges:clear"));
    press(cx, &view, "task:edges:clear").expect("clear explicit edges");
    assert!(!has_handle(cx, "task:edges:clear"));
}

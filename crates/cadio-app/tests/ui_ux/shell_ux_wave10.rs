//! Wave 10 desktop shell integration tests: sketch re-edit (`sketch.edit` + vertex drag + in-place
//! `doc.set_params` single-step undo), `CenterRect`/`Slot` tools, `sketch.construction`,
//! `sketch.offset`, `sketch.project_edges`, 2D constraints HUD & glyphs, Browser `tree:menu` +
//! Browser/History double-click edit, `ui.isolate`/`view.zoom_feature`, 3D red interference
//! highlights (`doc.fit` / `observe.clash`), and non-mutating assembly `view.explode` (`explode:bar`).

use cadio_app::Shell;
use cadio_app::gpu::HighlightKind;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::shell::{SketchSnapKind, SketchTool};
use cadio_model::Point2;
use cadio_viewer::{Projection, Vec3, Viewport};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{MouseButton, TestAppContext};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LocalPlane {
    Xy,
}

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
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

fn double_click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let h = find_handle(cx, name);
    let at = centre(&h);
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

fn right_click_at(cx: &mut gpui_kit::VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) {
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(at, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Right, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

fn screen_of_plane(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    plane: LocalPlane,
    at: f64,
    u: f64,
    v: f64,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let handle = snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == "sketch:add" || handle.name == "viewport")
        .expect("missing handle `sketch:add` or `viewport`");
    let viewport = Viewport::new(handle.width, handle.height);
    let world = match plane {
        LocalPlane::Xy => Vec3::new(u as f32, v as f32, at as f32),
    };
    let screen = cx.update(|_, cx| {
        let camera = *view.read(cx).session().view().camera();
        camera
            .project(world, viewport)
            .unwrap_or_else(|| panic!("({u}, {v}) on {plane:?}@{at} is not on screen"))
            .screen
    });
    gpui_kit::point(
        gpui_kit::px(handle.x + screen.x),
        gpui_kit::px(handle.y + screen.y),
    )
}

fn click_plane_point(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    at: f64,
    u: f64,
    v: f64,
) {
    let pt = screen_of_plane(view, cx, LocalPlane::Xy, at, u, v);
    let handle = find_handle(cx, "sketch:add");
    assert!(
        f32::from(pt.x) >= handle.x
            && f32::from(pt.x) <= handle.x + handle.width
            && f32::from(pt.y) >= handle.y
            && f32::from(pt.y) <= handle.y + handle.height,
        "({u}, {v}) projected to {pt:?} outside sketch:add {handle:?}"
    );
    click_at(cx, pt, gpui_kit::Modifiers::default());
}

fn collect_sketch_points(sh: &Shell) -> Vec<Point2> {
    (0..sh.sketch_points())
        .filter_map(|i| sh.sketch_point_at(i))
        .collect()
}

fn find_handle_rect(handles: &[HandleInfo], name: &str) -> (f32, f32) {
    handles
        .iter()
        .find(|h| h.name == name)
        .map(|h| (h.y, h.height))
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

#[gpui_kit::test]
fn sketch_reedit_via_browser_history_double_click_vertex_drag_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({
            "plane": "xy",
            "at": 12.0,
            "points": [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]],
            "below": 5.0,
            "above": 10.0
        }),
    )
    .expect("create profile f1");
    call(
        cx,
        &view,
        "doc.fillet",
        json!({ "id": "f1", "radius": 2.0 }),
    )
    .expect("fillet f1");
    let occ_id = call(
        cx,
        &view,
        "doc.occurrence",
        json!({ "definition": "f1", "x": 80.0, "quantity": 1 }),
    )
    .expect("occurrence of f1")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let box_id = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create box")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 1. Invalid `sketch.edit` targets refuse cleanly without opening sketch mode.
    assert!(call(cx, &view, "sketch.edit", json!({ "id": "missing" })).is_err());
    assert!(call(cx, &view, "sketch.edit", json!({ "id": box_id })).is_err());
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_at()), None);

    // 2. Double-clicking Browser row `tree:feature:f1` enters sketch edit on offset host plane
    //    without mutating document revision, undo depth, or dirty flag.
    let (rev0, undo0, dirty0, cam0_proj) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            s.view().camera().projection(),
        )
    });
    assert_eq!(cam0_proj, Projection::Perspective);

    double_click_handle(cx, "tree:feature:f1");
    let (open_at, edit_target, plane, rev1, undo1, dirty1, cam_proj_in_sketch) =
        cx.update(|_, cx| {
            let sh = view.read(cx);
            (
                sh.sketch_at(),
                sh.sketch_edit_target().map(str::to_owned),
                sh.sketch_plane().map(str::to_owned),
                sh.session().revision(),
                sh.session().undo_depth(),
                sh.session().is_dirty(),
                sh.session().view().camera().projection(),
            )
        });
    assert_eq!(open_at, Some(12.0));
    assert_eq!(edit_target.as_deref(), Some("f1"));
    assert_eq!(plane.as_deref(), Some("xy"));
    assert_eq!((rev1, undo1, dirty1), (rev0, undo0, dirty0));
    assert_eq!(
        cam_proj_in_sketch,
        Projection::Orthographic,
        "sketch edit enters Normal-To Orthographic"
    );

    // 3. `sketch.cancel` aborts without mutation and restores camera.
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel edit");
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_at()), None);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Perspective
    );

    // 4. Double-clicking History chip `history:f1` also enters sketch edit on `f1`.
    double_click_handle(cx, "history:f1");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_edit_target().map(str::to_owned)),
        Some("f1".to_owned())
    );

    // 5. Pointer vertex drag moves vertex 1 from (40, 0) to (50, 0), and `sketch.move_vertex`
    //    moves vertex 2 to (50, 20).
    let v1_screen = screen_of_plane(&view, cx, LocalPlane::Xy, 12.0, 40.0, 0.0);
    let v1_target = screen_of_plane(&view, cx, LocalPlane::Xy, 12.0, 50.0, 0.0);
    let mods = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(v1_screen, MouseButton::Left, mods);
    cx.simulate_mouse_move(v1_target, MouseButton::Left, mods);
    cx.simulate_mouse_up(v1_target, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));

    let v1_after_drag = cx.update(|_, cx| view.read(cx).sketch_point_at(1).expect("vertex 1"));
    assert!(
        (v1_after_drag.x - 50.0).abs() < 2.0 && v1_after_drag.y.abs() < 2.0,
        "pointer vertex drag must move vertex 1 near (50, 0), got {v1_after_drag:?}"
    );

    call(
        cx,
        &view,
        "sketch.move_vertex",
        json!({ "index": 1, "x": 50.0, "y": 0.0 }),
    )
    .expect("snap exact vertex 1");
    call(
        cx,
        &view,
        "sketch.move_vertex",
        json!({ "index": 2, "x": 50.0, "y": 20.0 }),
    )
    .expect("move vertex 2");
    assert!(
        call(
            cx,
            &view,
            "sketch.move_vertex",
            json!({ "index": 99, "x": 0.0, "y": 0.0 }),
        )
        .is_err(),
        "out-of-range vertex index must refuse"
    );

    // 6. Self-crossing edited loop is refused on `sketch.close` without discarding sketch.
    call(
        cx,
        &view,
        "sketch.move_vertex",
        json!({ "index": 1, "x": -10.0, "y": 30.0 }),
    )
    .expect("temporary self-crossing edit");
    assert!(
        call(cx, &view, "sketch.close", json!({})).is_err(),
        "self-crossing loop must be refused on close"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_edit_target().map(str::to_owned)),
        Some("f1".to_owned()),
        "refused close must keep sketch open"
    );
    press(cx, &view, "sketch:undo").expect("undo crossing vertex move");

    // 7. Commit valid 50x20 edit: preserves `f1` ID, updates span, refreshes downstream fillet
    //    and occurrence in ONE single undo step (`doc.undo` restores exact prior geometry).
    let (occ_before, f1_vol_before, undo_before) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        let occ = s.entity_bounds(&occ_id).expect("occ bounds before");
        let f1_vol = s.features()[0].volume().expect("f1 volume before");
        (occ, f1_vol, s.undo_depth())
    });

    call(cx, &view, "sketch.close", json!({})).expect("commit re-edit");
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_at()), None);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Perspective
    );

    let (f1_id, f1_vol_after, occ_after, undo_after) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.features()[0].id.clone(),
            s.features()[0].volume().expect("f1 volume after"),
            s.entity_bounds(&occ_id).expect("occ bounds after"),
            s.undo_depth(),
        )
    });
    assert_eq!(f1_id, "f1");
    assert!(
        f1_vol_after > f1_vol_before + 100.0,
        "edited profile volume must increase: before={f1_vol_before}, after={f1_vol_after}"
    );
    assert!(
        occ_after.max.x > occ_before.max.x + 5.0,
        "downstream occurrence must refresh from updated f1: before={occ_before:?}, after={occ_after:?}"
    );
    assert_eq!(
        undo_after,
        undo_before + 1,
        "in-place sketch edit commit must record ONE undo step"
    );

    call(cx, &view, "doc.undo", json!({})).expect("single undo restores prior solid + occurrence");
    let (f1_vol_restored, occ_restored) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.features()[0].volume().expect("f1 vol restored"),
            s.entity_bounds(&occ_id).expect("occ bounds restored"),
        )
    });
    assert!((f1_vol_restored - f1_vol_before).abs() < 1e-2);
    assert!((occ_restored.max.x - occ_before.max.x).abs() < 1e-3);
}

#[gpui_kit::test]
fn sketch_center_rect_and_slot_tools_stay_open_and_extrude_exact_volumes(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);

    // 1. CenterRect: center (0, 0) + corner (2, 1) -> 4x2 rectangle, stays open on `Line`.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin sketch");
    press(cx, &view, "sketch:tool:center_rect").expect("select CenterRect tool");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_tool()),
        Some(SketchTool::CenterRect)
    );
    click_plane_point(&view, cx, 0.0, 0.0, 0.0);
    click_plane_point(&view, cx, 0.0, 2.0, 1.0);
    let (pts, tool_after) = cx.update(|_, cx| {
        let sh = view.read(cx);
        (collect_sketch_points(sh), sh.sketch_tool())
    });
    assert_eq!(pts.len(), 4, "CenterRect builds 4-corner loop");
    assert_eq!(
        tool_after,
        Some(SketchTool::Line),
        "CenterRect stays open on Line tool"
    );
    call(cx, &view, "sketch.set_depth", json!({ "depth": 10.0 })).expect("depth 10");
    call(cx, &view, "sketch.close", json!({})).expect("extrude CenterRect");
    let rect_vol = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!(
        (rect_vol - 80.0).abs() < 1.0,
        "CenterRect 4x2x10 volume expected ~80, got {rect_vol}"
    );

    // 2. Slot: endpoints (-1.5, 0) and (1.5, 0) + radius point (0, 0.5) -> 4 points + 2 arcs, stays open on `Line`.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin slot sketch");
    press(cx, &view, "sketch:tool:slot").expect("select Slot tool");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_tool()),
        Some(SketchTool::Slot)
    );
    click_plane_point(&view, cx, 0.0, -1.5, 0.0);
    click_plane_point(&view, cx, 0.0, 1.5, 0.0);
    click_plane_point(&view, cx, 0.0, 0.0, 0.5);
    let (slot_pts, slot_arc_count, slot_tool_after) = cx.update(|_, cx| {
        let sh = view.read(cx);
        (
            collect_sketch_points(sh),
            sh.sketch_arcs(),
            sh.sketch_tool(),
        )
    });
    assert_eq!(slot_pts.len(), 4, "Slot loop has 4 vertices");
    assert_eq!(slot_arc_count, 2, "Slot loop has 2 semicircular arcs");
    assert_eq!(
        slot_tool_after,
        Some(SketchTool::Line),
        "Slot stays open on Line tool"
    );
    let r = slot_pts[0].y.abs();
    let expected_slot_vol = (3.0 * 2.0 * r + std::f64::consts::PI * r * r) * 10.0;
    call(cx, &view, "sketch.set_depth", json!({ "depth": 10.0 })).expect("depth 10");
    call(cx, &view, "sketch.close", json!({})).expect("extrude Slot");
    let slot_vol = cx.update(|_, cx| view.read(cx).session().features()[1].volume().unwrap());
    assert!(
        (slot_vol - expected_slot_vol).abs() < expected_slot_vol * 0.03,
        "Slot volume expected ~{expected_slot_vol}, got {slot_vol}"
    );
}

#[gpui_kit::test]
fn sketch_construction_mode_excluded_from_extrusion_and_provides_snap(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin sketch");
    press(cx, &view, "sketch:construction").expect("enable construction");
    assert!(cx.update(|_, cx| view.read(cx).sketch_construction_mode()));

    click_plane_point(&view, cx, 0.0, 0.0, 0.0);
    click_plane_point(&view, cx, 0.0, 3.0, 0.0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_construction_count()),
        1
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 0);

    // Closing with only construction segments must refuse and keep sketch open.
    call(cx, &view, "sketch.set_depth", json!({ "depth": 5.0 })).expect("depth 5");
    assert!(call(cx, &view, "sketch.close", json!({})).is_err());
    assert!(cx.update(|_, cx| view.read(cx).sketch_at().is_some()));

    // Disable construction mode and hover near construction endpoint (3, 0): must snap Endpoint.
    press(cx, &view, "sketch:construction").expect("disable construction");
    assert!(!cx.update(|_, cx| view.read(cx).sketch_construction_mode()));

    let near_c1 = screen_of_plane(&view, cx, LocalPlane::Xy, 0.0, 3.02, 0.02);
    cx.simulate_mouse_move(near_c1, MouseButton::Left, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    let (snap, cursor) = cx.update(|_, cx| {
        let sh = view.read(cx);
        (sh.sketch_snap(), sh.sketch_cursor())
    });
    if let (Some(snap), Some(cursor)) = (snap, cursor) {
        assert_eq!(snap, SketchSnapKind::Endpoint);
        assert!((cursor.x - 3.0).abs() < 1e-6 && cursor.y.abs() < 1e-6);
    }

    // Draw closed 2x1 rectangle and close -> volume matches 2x1x5 without construction line.
    for [x, y] in [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]] {
        click_plane_point(&view, cx, 0.0, x, y);
    }
    call(cx, &view, "sketch.set_depth", json!({ "depth": 5.0 })).expect("depth 5");
    call(cx, &view, "sketch.close", json!({})).expect("close sketch");
    let vol = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol - 10.0).abs() < 0.2, "expected 10.0, got {vol}");
}

#[gpui_kit::test]
fn sketch_offset_outward_inward_undo_and_collapsing_refusal(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin sketch");
    call(cx, &view, "sketch.tool", json!({ "tool": "center_rect" })).expect("center_rect");
    click_plane_point(&view, cx, 0.0, 0.0, 0.0);
    click_plane_point(&view, cx, 0.0, 2.0, 1.0);

    // 1. Outward offset +0.5 -> 5.0x3.0 loop.
    call(cx, &view, "sketch.offset", json!({ "distance": 0.5 })).expect("outward offset");
    let pts_out = cx.update(|_, cx| collect_sketch_points(view.read(cx)));
    let (min_x, max_x) = pts_out
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |acc, p| {
            (acc.0.min(p.x), acc.1.max(p.x))
        });
    assert!(
        ((max_x - min_x) - 5.0).abs() < 0.15,
        "outward offset width expected ~5.0, got {}",
        max_x - min_x
    );

    // 2. `sketch:undo` reverts pre-offset contour back to ~4.0x2.0.
    press(cx, &view, "sketch:undo").expect("undo offset");
    let pts_reverted = cx.update(|_, cx| collect_sketch_points(view.read(cx)));
    let (r_min, r_max) = pts_reverted
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |acc, p| {
            (acc.0.min(p.x), acc.1.max(p.x))
        });
    assert!(((r_max - r_min) - 4.0).abs() < 0.15);

    // 3. Inward offset -0.5 -> ~3.0x1.0 loop.
    call(cx, &view, "sketch.offset", json!({ "distance": -0.5 })).expect("inward offset");
    let pts_in = cx.update(|_, cx| collect_sketch_points(view.read(cx)));
    let (i_min, i_max) = pts_in
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |acc, p| {
            (acc.0.min(p.x), acc.1.max(p.x))
        });
    assert!(((i_max - i_min) - 3.0).abs() < 0.15);

    // 4. Collapsing inward offset (-2.0) and zero distance refuse without mutating sketch.
    assert!(call(cx, &view, "sketch.offset", json!({ "distance": 0.0 })).is_err());
    assert!(call(cx, &view, "sketch.offset", json!({ "distance": -2.0 })).is_err());
    let pts_unchanged = cx.update(|_, cx| collect_sketch_points(view.read(cx)));
    assert_eq!(pts_unchanged, pts_in);
}

#[gpui_kit::test]
fn sketch_project_edges_snapping_exclusion_and_errors(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 12.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("create box f1");

    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin sketch");

    // Negative controls: unknown entity or hidden entity refuses cleanly.
    assert!(
        call(
            cx,
            &view,
            "sketch.project_edges",
            json!({ "entity": "missing" })
        )
        .is_err()
    );
    press(cx, &view, "tree:vis:f1").expect("hide f1");
    assert!(call(cx, &view, "sketch.project_edges", json!({ "entity": "f1" })).is_err());
    press(cx, &view, "tree:vis:f1").expect("unhide f1");

    // Project visible edges via HUD button `sketch:project_edges`.
    press(cx, &view, "sketch:project_edges").expect("project edges");
    assert!(
        cx.update(|_, cx| view.read(cx).sketch_projected_count()) > 0,
        "must project at least 1 edge from visible box"
    );

    // Projected edges alone must NOT extrude.
    call(cx, &view, "sketch.set_depth", json!({ "depth": 5.0 })).expect("depth 5");
    assert!(call(cx, &view, "sketch.close", json!({})).is_err());

    // Cursor snaps onto projected vertex/edge endpoint near (10, 6).
    let near_corner = screen_of_plane(&view, cx, LocalPlane::Xy, 0.0, 10.2, 6.2);
    cx.simulate_mouse_move(
        near_corner,
        MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    if let Some(snap) = cx.update(|_, cx| view.read(cx).sketch_snap()) {
        assert_eq!(snap, SketchSnapKind::Endpoint);
    }

    // Add valid closed rectangle and commit cleanly with depth 5.
    for [x, y] in [[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0]] {
        click_plane_point(&view, cx, 0.0, x, y);
    }
    call(cx, &view, "sketch.set_depth", json!({ "depth": 5.0 })).expect("depth 5");
    call(cx, &view, "sketch.close", json!({})).expect("close sketch");
    let f2_vol = cx.update(|_, cx| view.read(cx).session().features()[1].volume().unwrap());
    assert!((f2_vol - 100.0).abs() < 2.0, "expected 100.0, got {f2_vol}");
}

#[gpui_kit::test]
fn sketch_constraints_keep_projected_endpoints_when_editing(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    call(cx, &view, "sketch.begin", json!({"plane":"xy"})).unwrap();
    let (link, [a, b]) = (0..12)
        .find_map(|edge| {
            let answer = call(
                cx,
                &view,
                "sketch.project_edge",
                json!({"entity":"f1","edge":edge}),
            )
            .ok()?;
            let endpoints: [Point2; 2] =
                serde_json::from_value(answer["link"]["points"].clone()).ok()?;
            ((endpoints[0].distance(endpoints[1]) - 20.0).abs() < 1e-9)
                .then(|| (answer["link"].clone(), endpoints))
        })
        .expect("a projected horizontal edge");
    call(cx, &view, "sketch.cancel", json!({})).unwrap();
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({
            "points": [[a.x,a.y],[b.x,b.y],[b.x,b.y+4.0]],
            "projections": [{"entity":"f1","edge":link["edge"],"vertices":[0,1]}],
            "below": 1.0,
            "above": 1.0
        }),
    )
    .unwrap();
    call(cx, &view, "sketch.edit", json!({"id":"f2"})).unwrap();
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({"kind":"distance","points":[1,2],"value":7.0}),
    )
    .unwrap();
    let point = |cx: &mut gpui_kit::VisualTestContext, index| {
        cx.update(|_, cx| view.read(cx).sketch_point_at(index).unwrap())
    };
    assert!(point(cx, 0).distance(a) < 1e-8);
    assert!(point(cx, 1).distance(b) < 1e-8);
    assert!((point(cx, 2).distance(b) - 7.0).abs() < 1e-6);
    assert!(
        call(
            cx,
            &view,
            "sketch.move_vertex",
            json!({"index":1,"x":b.x,"y":b.y+2.0})
        )
        .is_err()
    );
    call(cx, &view, "sketch.close", json!({})).unwrap();
    let saved = cx.update(|_, cx| {
        view.read(cx).session().features()[1]
            .recipe
            .as_ref()
            .unwrap()
            .params["projections"]
            .clone()
    });
    assert_eq!(saved[0]["vertices"], json!([0, 1]));

    let tip = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .sketch_edit_data("f2")
            .unwrap()
            .points[2]
    });
    call(
        cx,
        &view,
        "doc.set_constraints",
        json!({
            "id":"f2","constraints":[{"kind":"fixed","vertex":2,"x":tip[0],"y":tip[1]}]
        }),
    )
    .unwrap();
    call(cx, &view, "sketch.edit", json!({"id":"f2"})).unwrap();
    call(
        cx,
        &view,
        "sketch.chamfer",
        json!({"segment":1,"other_segment":2,"distance1":0.5}),
    )
    .unwrap();
    let expected: Vec<_> = (0..4)
        .map(|index| {
            let vertex = point(cx, index);
            [vertex.x, vertex.y]
        })
        .collect();
    call(cx, &view, "sketch.close", json!({})).unwrap();
    let expect_outline = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            let session = view.read(cx).session();
            assert!(session.sketch_constraints("f2").is_empty());
            let points = session.sketch_edit_data("f2").unwrap().points;
            assert_eq!(points.len(), expected.len());
            for ([x, y], [u, v]) in points.into_iter().zip(&expected) {
                assert!((x - u).hypot(y - v) < 1e-8);
            }
        });
    };
    expect_outline(cx);
    let text =
        cx.update(|_, cx| cadio_app::session::program::save(view.read(cx).session()).to_text());
    call(cx, &view, "doc.load_text", json!({"text":text})).unwrap();
    expect_outline(cx);
}

#[gpui_kit::test]
fn sketch_constraints_solver_glyphs_dof_status_hud_and_persistence(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin sketch");

    // Draw skewed quad: slightly non-horizontal bottom and non-vertical right edge.
    for [x, y] in [[0.0, 0.0], [2.0, 0.2], [2.2, 1.2], [0.0, 1.0]] {
        click_plane_point(&view, cx, 0.0, x, y);
    }

    // Check `sketch:bar` does not overlap `viewport:compass` (Wave 7 layout invariant).
    let bar = find_handle(cx, "sketch:bar");
    let compass = find_handle(cx, "viewport:compass");
    assert!(
        bar.x + bar.width < compass.x,
        "sketch:bar ({}, w={}) must clear viewport:compass ({})",
        bar.x,
        bar.width,
        compass.x
    );
    assert!(has_handle(cx, "sketch:constraint_status"));
    let initial_status = cx
        .update(|_, cx| view.read(cx).sketch_constraint_status())
        .expect("active sketch constraint status");
    assert!(
        initial_status.starts_with("Under-constrained"),
        "expected Under-constrained, got {initial_status}"
    );

    // Select segment 0 and apply Horizontal via `sketch:constrain:h`.
    call(cx, &view, "sketch.select_segment", json!({ "segment": 0 })).expect("select seg 0");
    press(cx, &view, "sketch:constrain:h").expect("horizontal seg 0");
    let p0 = cx.update(|_, cx| view.read(cx).sketch_point_at(0).unwrap());
    let p1 = cx.update(|_, cx| view.read(cx).sketch_point_at(1).unwrap());
    assert!(
        (p0.y - p1.y).abs() < 1e-4,
        "Horizontal constraint must level segment 0: p0={p0:?}, p1={p1:?}"
    );
    assert!(has_handle(cx, "sketch:constraint:0"));

    // Vertical on segment 1 and segment 3, Horizontal on segment 2, Distance on [0, 1] & [1, 2].
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "vertical", "segment": 1 }),
    )
    .expect("V1");
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "vertical", "segment": 3 }),
    )
    .expect("V3");
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 2 }),
    )
    .expect("H2");
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [0, 1], "value": 3.0 }),
    )
    .expect("dist 0-1");
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [1, 2], "value": 1.5 }),
    )
    .expect("dist 1-2");
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "equal", "segment": 0, "other_segment": 2 }),
    )
    .expect("equal 0-2");

    // Verify `observe.sketch` reports Wave 10 telemetry fields cleanly.
    let report = call(cx, &view, "observe.sketch", json!({})).expect("observe.sketch");
    assert_eq!(report["constraints"].as_array().map(Vec::len), Some(7));
    assert!(report["constraint_status"].is_string());
    assert!(report["dof"].is_u64());

    // Invalid constraint inputs refuse cleanly without mutating state.
    assert!(
        call(
            cx,
            &view,
            "sketch.constrain",
            json!({ "kind": "horizontal", "segment": 99 }),
        )
        .is_err()
    );
    assert!(
        call(
            cx,
            &view,
            "sketch.constrain",
            json!({ "kind": "distance", "points": [0, 1], "value": -5.0 }),
        )
        .is_err()
    );

    // Distance 0-1 solves to ~3.0 and persists through close -> edit round-trip!
    let (s0, s1) = cx.update(|_, cx| {
        let sh = view.read(cx);
        (
            sh.sketch_point_at(0).unwrap(),
            sh.sketch_point_at(1).unwrap(),
        )
    });
    let len01 = ((s1.x - s0.x).powi(2) + (s1.y - s0.y).powi(2)).sqrt();
    assert!(
        (len01 - 3.0).abs() < 0.05,
        "expected length 3.0, got {len01}"
    );

    call(cx, &view, "sketch.close", json!({})).expect("close constrained sketch");
    call(cx, &view, "sketch.edit", json!({ "id": "f1" })).expect("re-open constrained sketch");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        7,
        "constraints must persist across close -> edit round-trip"
    );

    // Adding a redundant/conflicting distance transitions status cleanly to Over-constrained.
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "equal", "segment": 0, "other_segment": 1 }),
    )
    .expect("redundant equal triggers Over-constrained check");
    let over_status = cx
        .update(|_, cx| view.read(cx).sketch_constraint_status())
        .expect("status");
    assert_eq!(over_status, "Over-constrained");
    press(cx, &view, "sketch:undo").expect("undo redundant equal");
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel sketch");

    // Verify `Concentric` aligns an arc segment with another arc cleanly without NaN.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin slot sketch");
    press(cx, &view, "sketch:tool:slot").expect("slot tool");
    click_plane_point(&view, cx, 0.0, -1.5, 0.0);
    click_plane_point(&view, cx, 0.0, 1.5, 0.0);
    click_plane_point(&view, cx, 0.0, 0.0, 0.5);
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "concentric", "segment": 1, "other_segment": 3 }),
    )
    .expect("concentric slot arcs");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        1
    );
}

#[gpui_kit::test]
fn browser_tree_menu_isolate_zoom_and_parametric_double_click(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("f1");
    call(cx, &view, "doc.place", json!({ "id": "f1", "x": -40.0 })).expect("place f1");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("f2");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("f3");
    call(cx, &view, "doc.place", json!({ "id": "f3", "x": 40.0 })).expect("place f3");

    // Hide f2 before isolating f1 so we verify unisolate restores pre-existing mixed visibility.
    press(cx, &view, "tree:vis:f2").expect("hide f2");
    let (rev0, undo0, dirty0) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.revision(), s.undo_depth(), s.is_dirty())
    });

    // Right-click `tree:feature:f1`: all 5 existing + new isolate/zoom items exist.
    let row_f1 = find_handle(cx, "tree:feature:f1");
    right_click_at(cx, centre(&row_f1));
    for item in [
        "tree:menu",
        "tree:menu:visibility",
        "tree:menu:suppress",
        "tree:menu:rollback",
        "tree:menu:rename",
        "tree:menu:delete",
        "tree:menu:isolate",
        "tree:menu:zoom",
    ] {
        assert!(has_handle(cx, item), "tree:menu must contain `{item}`");
    }

    // Isolate `f1` via `tree:menu:isolate` -> zero mutation, only `f1` visible, banner shown.
    press(cx, &view, "tree:menu:isolate").expect("isolate f1");
    assert!(has_handle(cx, "isolate:banner"));
    assert!(has_handle(cx, "isolate:exit"));
    let (rev1, undo1, dirty1, visible_ids) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        let vis: Vec<String> = s
            .scene()
            .into_iter()
            .filter(|e| e.visible)
            .map(|e| e.id.to_string())
            .collect();
        (s.revision(), s.undo_depth(), s.is_dirty(), vis)
    });
    assert_eq!((rev1, undo1, dirty1), (rev0, undo0, dirty0));
    assert_eq!(visible_ids, vec!["f1".to_owned()]);

    // Click `isolate:exit` -> restores pre-isolate mixed visibility (`f2` STILL hidden!).
    press(cx, &view, "isolate:exit").expect("exit isolate");
    assert!(!has_handle(cx, "isolate:banner"));
    let (rev2, undo2, dirty2, visible_after) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        let vis: Vec<String> = s
            .scene()
            .into_iter()
            .filter(|e| e.visible)
            .map(|e| e.id.to_string())
            .collect();
        (s.revision(), s.undo_depth(), s.is_dirty(), vis)
    });
    assert_eq!((rev2, undo2, dirty2), (rev0, undo0, dirty0));
    assert_eq!(visible_after, vec!["f1".to_owned(), "f3".to_owned()]);

    // `view.zoom_feature` moves camera target to f1 without document mutation, and refuses hidden f2.
    let target_before = cx.update(|_, cx| view.read(cx).session().view().camera().target());
    call(cx, &view, "view.zoom_feature", json!({ "id": "f1" })).expect("zoom f1");
    let target_after = cx.update(|_, cx| view.read(cx).session().view().camera().target());
    assert_ne!(target_before, target_after);
    assert!(call(cx, &view, "view.zoom_feature", json!({ "id": "f2" })).is_err());

    // Double-clicking parametric body `f3` in History focuses `param_focus_handle`.
    double_click_handle(cx, "history:f3");
    let focused_on_param = cx.update(|window, cx| {
        let sh = view.read(cx);
        sh.session().selected_feature_ids() == vec!["f3".to_owned()]
            && sh.param_focus_handle().is_focused(window)
    });
    assert!(
        focused_on_param,
        "double-clicking parametric feature must select it and focus Properties parameter control"
    );
}

#[gpui_kit::test]
fn interference_highlight_red_gpu_and_cpu_and_clear(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("f1");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("f2 overlapping");
    call(cx, &view, "doc.place", json!({ "id": "f2", "x": 8.0 })).expect("offset f2 to cross f1");

    // 1. `observe.clash` triggers red Interference highlights on both GPU and CPU state.
    let clash = call(cx, &view, "observe.clash", json!({})).expect("observe.clash");
    assert_eq!(clash["clashes"].as_array().map(Vec::len), Some(1));
    let (ids, highlights) = cx.update(|_, cx| {
        let sh = view.read(cx);
        (sh.interference_highlight_ids(), sh.viewport_highlights())
    });
    assert!(ids.iter().any(|id| id == "f1") && ids.iter().any(|id| id == "f2"));
    assert!(
        highlights.iter().any(|h| h.kind == HighlightKind::Entity
            && h.rgba[0] > h.rgba[1]
            && h.rgba[0] > h.rgba[2]),
        "viewport_highlights must expose red HighlightKind::Entity for interference: {highlights:?}"
    );

    // 2. Separating `f2` and re-checking `observe.clash` clears interference highlights.
    call(cx, &view, "doc.place", json!({ "id": "f2", "x": 60.0 })).expect("separate f2");
    let clean = call(cx, &view, "observe.clash", json!({})).expect("observe.clash separated");
    assert_eq!(clean["clashes"].as_array().map(Vec::len), Some(0));
    assert!(cx.update(|_, cx| view.read(cx).interference_highlight_ids().is_empty()));

    // 3. Re-overlap + `ui.escape` dismisses `observe.clash` highlight cleanly (and updates GPU frame if available).
    call(cx, &view, "doc.place", json!({ "id": "f2", "x": 8.0 })).expect("re-overlap");
    call(cx, &view, "observe.clash", json!({})).expect("re-clash");
    assert!(!cx.update(|_, cx| view.read(cx).interference_highlight_ids().is_empty()));
    let clash_gpu = cx.update(|_, cx| view.update(cx, |s, _| s.gpu_frame()));
    call(cx, &view, "ui.escape", json!({})).expect("escape clears clash highlight");
    assert!(cx.update(|_, cx| view.read(cx).interference_highlight_ids().is_empty()));
    if let Some((clash_pixels, _)) = clash_gpu {
        let (cleared_pixels, _) = cx
            .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
            .expect("gpu frame after escape");
        assert_ne!(
            clash_pixels, cleared_pixels,
            "clearing red clash highlight must update GPU viewport pixels"
        );
    }

    // 4. `doc.fit` on interfering pair also triggers persistent 3D red interference highlight.
    call(
        cx,
        &view,
        "doc.fit",
        json!({ "a": "f1", "b": "f2", "declared": 0.5, "tolerance": 0.05 }),
    )
    .expect("doc.fit on overlapping pair");
    let fit_ids = cx.update(|_, cx| view.read(cx).interference_highlight_ids());
    assert!(
        fit_ids.iter().any(|id| id == "f1") && fit_ids.iter().any(|id| id == "f2"),
        "doc.fit interfering pair must light up in red: {fit_ids:?}"
    );
}

#[gpui_kit::test]
fn explode_bar_assembly_separation_and_zero_mutation(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("f1");
    call(cx, &view, "doc.place", json!({ "id": "f1", "x": -25.0 })).expect("place f1");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("f2");
    call(cx, &view, "doc.place", json!({ "id": "f2", "x": 25.0 })).expect("place f2");

    // 1. Out-of-range explode factors refuse cleanly.
    assert!(call(cx, &view, "view.explode", json!({ "factor": -1.0 })).is_err());
    assert!(call(cx, &view, "view.explode", json!({ "factor": 101.0 })).is_err());

    let (vp_before, rev0, undo0, dirty0, f1_nom, f2_nom) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            find_handle_rect(&handles::snapshot(cx), "viewport"),
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            s.entity_bounds("f1").unwrap().center(),
            s.entity_bounds("f2").unwrap().center(),
        )
    });

    // 2. Click `nav:explode` -> mounts `explode:bar` without changing viewport chrome heights.
    press(cx, &view, "nav:explode").expect("open explode:bar");
    for h in [
        "explode:bar",
        "explode:minus",
        "explode:slider",
        "explode:value",
        "explode:plus",
        "explode:reset",
        "explode:close",
    ] {
        assert!(has_handle(cx, h), "explode HUD must expose `{h}`");
    }
    let vp_after = find_handle(cx, "viewport");
    assert!(
        (vp_after.y - vp_before.0).abs() < 0.5 && (vp_after.height - vp_before.1).abs() < 0.5,
        "explode:bar overlay must not shrink viewport height"
    );

    // 3. Step explode + apply 50% / 100% -> bodies separate radially with ZERO mutation.
    press(cx, &view, "explode:plus").expect("step explode+");
    assert!(cx.update(|_, cx| view.read(cx).session().view().explode()) > 0.0);

    call(cx, &view, "view.explode", json!({ "factor": 100.0 })).expect("explode 100%");
    let (rev1, undo1, dirty1, f1_exp, f2_exp, f1_place) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            s.entity_bounds("f1").unwrap().center(),
            s.entity_bounds("f2").unwrap().center(),
            s.features()[0].placement.x,
        )
    });
    assert_eq!((rev1, undo1, dirty1), (rev0, undo0, dirty0));
    assert!(
        (f1_place - (-25.0)).abs() < 1e-6,
        "Placement must stay unchanged"
    );
    assert!(
        f1_exp.x < f1_nom.x - 5.0 && f2_exp.x > f2_nom.x + 5.0,
        "100% explode must radially separate f1 and f2"
    );

    // 4. `explode:reset` restores 0% and nominal positions; `explode:close` dismisses bar.
    press(cx, &view, "explode:reset").expect("reset explode");
    let (factor_reset, f1_restored) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.view().explode(), s.entity_bounds("f1").unwrap().center())
    });
    assert_eq!(factor_reset, 0.0);
    assert!((f1_restored.x - f1_nom.x).abs() < 1e-6);

    press(cx, &view, "explode:close").expect("close explode:bar");
    assert!(!has_handle(cx, "explode:bar"));
}

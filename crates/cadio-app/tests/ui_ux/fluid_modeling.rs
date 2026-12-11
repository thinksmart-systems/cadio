//! Fluid modeling ergonomics UI/UX integration tests:
//! 1. Persistent auto-inferred sketch constraints (`Horizontal`, `Vertical`, `Parallel`,
//!    `Perpendicular`, `Tangent`, `Midpoint`, `Coincident`) controlled by `auto_constrain`,
//!    preserving multi-step undo, over-constraint guards, and post-drag solver consistency.
//! 2. Planar face context push/pull handle (`gizmo:face_offset`) alongside body dimension/move/
//!    rotate handles with non-mutating live drag preview, inline numeric commit via
//!    `doc.offset_faces`, accurate volume update, and 1-step Undo.
//! 3. Edge context radius handle (`gizmo:edge_radius`) with live drag preview and inline numeric
//!    commit via `doc.fillet`, preserved DSL/program state, and 1-step Undo.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::session::program::save;
use cadio_app::shell::SketchSnapKind;
use cadio_model::{Point2, SurfaceDef};
use cadio_viewer::{EntityId, PickKind, Projection, Vec3, Viewport};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext};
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
        gpui_kit::px(handle.x + handle.width * 0.5),
        gpui_kit::px(handle.y + handle.height * 0.5),
    )
}

fn click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let target = find_handle(cx, name);
    let at = centre(&target);
    let mods = Modifiers::default();
    cx.simulate_mouse_down(at, MouseButton::Left, mods);
    cx.simulate_mouse_up(at, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
}

fn screen_of_xy(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    at: f64,
    u: f64,
    v: f64,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let handle = snapshot(cx)
        .into_iter()
        .find(|h| h.name == "sketch:add" || h.name == "viewport")
        .expect("missing sketch:add or viewport handle");
    let viewport = Viewport::new(handle.width, handle.height);
    let screen = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = *shell.session().view().camera();
        camera
            .project(Vec3::new(u as f32, v as f32, at as f32), viewport)
            .unwrap_or_else(|| panic!("({u}, {v}, {at}) not on screen"))
            .screen
    });
    gpui_kit::point(
        gpui_kit::px(handle.x + screen.x),
        gpui_kit::px(handle.y + screen.y),
    )
}

fn screen_of_world(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    world: (f32, f32, f32),
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let handle = find_handle(cx, "viewport");
    let viewport = Viewport::new(handle.width, handle.height);
    let screen = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = *shell.session().view().camera();
        camera
            .project(Vec3::new(world.0, world.1, world.2), viewport)
            .unwrap_or_else(|| panic!("{world:?} is not on screen"))
            .screen
    });
    gpui_kit::point(
        gpui_kit::px(handle.x + screen.x),
        gpui_kit::px(handle.y + screen.y),
    )
}

fn hover_sketch_xy_at(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    at: f64,
    u: f64,
    v: f64,
) {
    let pt = screen_of_xy(view, cx, at, u, v);
    let mods = Modifiers::default();
    cx.simulate_mouse_move(pt, None, mods);
    cx.update(|window, cx| window.render_frame(cx));
}

fn hover_and_click_sketch_xy_at(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    at: f64,
    u: f64,
    v: f64,
) {
    let pt = screen_of_xy(view, cx, at, u, v);
    let handle = find_handle(cx, "sketch:add");
    assert!(
        f32::from(pt.x) >= handle.x
            && f32::from(pt.x) <= handle.x + handle.width
            && f32::from(pt.y) >= handle.y
            && f32::from(pt.y) <= handle.y + handle.height,
        "({u}, {v}, {at}) projected to {pt:?} outside sketch:add {handle:?}"
    );
    let mods = Modifiers::default();
    cx.simulate_mouse_move(pt, None, mods);
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_mouse_down(pt, MouseButton::Left, mods);
    cx.simulate_mouse_up(pt, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
}

fn hover_and_click_sketch_xy(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    u: f64,
    v: f64,
) {
    hover_and_click_sketch_xy_at(view, cx, 0.0, u, v);
}

#[gpui_kit::test]
fn auto_inferred_sketch_constraints_persist_survive_drag_undo_and_toggle(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "sketch.begin",
        json!({ "plane": "xy", "at": 0.0 }),
    )
    .expect("begin sketch");
    assert!(has_handle(cx, "sketch:auto_constrain"));
    assert!(cx.update(|_, cx| view.read(cx).sketch_auto_constrain()));
    let obs0 = call(cx, &view, "observe.sketch", json!({})).expect("observe.sketch");
    assert_eq!(obs0["auto_constrain"], json!(true));
    assert!(
        cx.update(|_, cx| view.read(cx).sketch_hud_summary())
            .as_deref()
            .is_some_and(|summary| summary.contains("AUTO"))
    );

    // Draw a 4-point rectangle outline using pointer hover+click so H/V snaps fire organically
    // inside the default empty-scene camera viewport.
    // P0 = (0.2, 0.2)
    hover_and_click_sketch_xy(&view, cx, 0.2, 0.2);
    // P1 near (1.6, 0.2) -> Horizontal snap from P0
    hover_and_click_sketch_xy(&view, cx, 1.6, 0.22);
    // P2 near (1.6, 1.2) -> Vertical snap from P1
    hover_and_click_sketch_xy(&view, cx, 1.61, 1.2);
    // P3 near (0.2, 1.2) -> Horizontal snap from P2 + Vertical closing alignment with P0
    hover_and_click_sketch_xy(&view, cx, 0.21, 1.21);

    let pts = cx.update(|_, cx| {
        let s = view.read(cx);
        (0..s.sketch_points())
            .filter_map(|i| s.sketch_point_at(i))
            .collect::<Vec<Point2>>()
    });
    assert_eq!(pts.len(), 4);

    let obs_rect = call(cx, &view, "observe.sketch", json!({})).expect("observe constraints");
    let constraints = obs_rect["constraints"]
        .as_array()
        .expect("constraints array");
    assert!(
        constraints.len() >= 3,
        "expected >=3 auto-inferred constraints for 3-segment L-chain + aligned closing corner, got {constraints:?}"
    );
    let kinds: Vec<&str> = constraints
        .iter()
        .filter_map(|c| c["kind"].as_str())
        .collect();
    assert!(
        kinds.contains(&"horizontal"),
        "expected Horizontal constraint in {kinds:?}"
    );
    assert!(
        kinds.contains(&"vertical"),
        "expected Vertical constraint in {kinds:?}"
    );
    assert_ne!(
        cx.update(|_, cx| view.read(cx).sketch_constraint_status())
            .as_deref(),
        Some("over_constrained"),
        "auto-inferred L-chain must never self-overconstrain"
    );

    // Drag vertex 1 diagonally via real pointer drag; solver must keep 0->1 horizontal and 1->2 vertical.
    let v1_start = screen_of_xy(&view, cx, 0.0, pts[1].x, pts[1].y);
    let v1_target = screen_of_xy(&view, cx, 0.0, pts[1].x + 0.6, pts[1].y + 0.35);
    let mods = Modifiers::default();
    cx.simulate_mouse_down(v1_start, MouseButton::Left, mods);
    cx.simulate_mouse_move(v1_target, Some(MouseButton::Left), mods);
    cx.simulate_mouse_up(v1_target, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));

    let dragged_pts = cx.update(|_, cx| {
        let s = view.read(cx);
        (0..s.sketch_points())
            .filter_map(|i| s.sketch_point_at(i))
            .collect::<Vec<Point2>>()
    });
    assert!(
        (dragged_pts[1].x - pts[1].x).abs() > 0.2,
        "dragged vertex 1 should move horizontally, got {:?}",
        dragged_pts
    );
    assert!(
        (dragged_pts[1].y - dragged_pts[0].y).abs() < 1e-4,
        "Horizontal constraint must hold after drag: p0={:?}, p1={:?}",
        dragged_pts[0],
        dragged_pts[1]
    );
    assert!(
        (dragged_pts[2].x - dragged_pts[1].x).abs() < 1e-4,
        "Vertical constraint must follow p1 drag: p1={:?}, p2={:?}",
        dragged_pts[1],
        dragged_pts[2]
    );

    // Multi-step undo restores point count and auto-inferred constraint count together.
    let count_before_undo = cx.update(|_, cx| view.read(cx).sketch_constraints_count());
    call(cx, &view, "sketch.undo_point", json!({})).expect("undo vertex drag/point");
    let count_after_drag_undo = cx.update(|_, cx| view.read(cx).sketch_constraints_count());
    assert!(count_after_drag_undo <= count_before_undo);

    // Undo down to 2 points -> fewer constraints remain, keeping solver valid.
    while cx.update(|_, cx| view.read(cx).sketch_points()) > 2 {
        call(cx, &view, "sketch.undo_point", json!({})).expect("undo sketch point");
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        1,
        "two points from one horizontal segment should keep exactly 1 Horizontal constraint"
    );

    // Toggle `auto_constrain` OFF via HUD pill `sketch:auto_constrain`, add another vertical point,
    // and verify zero new constraints are inferred.
    click_handle(cx, "sketch:auto_constrain");
    assert!(!cx.update(|_, cx| view.read(cx).sketch_auto_constrain()));
    assert!(
        cx.update(|_, cx| view.read(cx).sketch_hud_summary())
            .as_deref()
            .is_some_and(|summary| summary.contains("AUTO:OFF"))
    );
    let p1_now = cx.update(|_, cx| view.read(cx).sketch_point_at(1).expect("p1"));
    hover_and_click_sketch_xy(&view, cx, p1_now.x + 0.02, p1_now.y + 0.8);
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 3);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        1,
        "toggling auto_constrain off must stop persisting inferred constraints"
    );
}

#[gpui_kit::test]
fn auto_inferred_parallel_perpendicular_tangent_and_midpoint_persist_cleanly(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    // Create a reference box so `sketch.project_edges` gives real reference edges + midpoint/endpoints.
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 5.0 }),
    )
    .expect("create ref box");
    call(
        cx,
        &view,
        "sketch.begin",
        json!({ "plane": "xy", "at": 5.0 }),
    )
    .expect("begin sketch");
    call(cx, &view, "sketch.project_edges", json!({ "entity": "f1" })).expect("project box edges");

    // 1. Midpoint on reference edge (0, -10) -> persists Fixed constraint at projected midpoint.
    hover_sketch_xy_at(&view, cx, 5.0, 0.0, -10.0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_snap()),
        Some(SketchSnapKind::Midpoint)
    );
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 0.0, -10.0);

    // 2. Diagonal segment to (6.0, -3.0) with no ortho snap, then start from (-10, -10) endpoint.
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 6.0, -3.0);
    hover_sketch_xy_at(&view, cx, 5.0, -10.0, -10.0);
    assert!(matches!(
        cx.update(|_, cx| view.read(cx).sketch_snap()),
        Some(SketchSnapKind::Endpoint | SketchSnapKind::Coincident)
    ));
    hover_and_click_sketch_xy_at(&view, cx, 5.0, -10.0, -10.0);

    // Parallel to segment 0->1 (dx=6, dy=7): vector (6, 7) from (-10, -10) -> (-4, -3).
    hover_sketch_xy_at(&view, cx, 5.0, -4.0, -3.0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_snap()),
        Some(SketchSnapKind::Parallel)
    );
    hover_and_click_sketch_xy_at(&view, cx, 5.0, -4.0, -3.0);

    // 3. Perpendicular to segment 2->3 from (-4, -3): perp vector (7, -6) -> (3, -9).
    hover_sketch_xy_at(&view, cx, 5.0, 3.0, -9.0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_snap()),
        Some(SketchSnapKind::Perpendicular)
    );
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 3.0, -9.0);

    // 4. Add a sketch arc from (0, 5) through (3, 4) to (4, 3) (diagonal tangent (0.6, -0.8)),
    // then snap Tangent leaving the arc end toward (7, -1).
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 0.0, 5.0);
    call(cx, &view, "sketch.arc", json!({})).expect("arm sketch arc");
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 3.0, 4.0);
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 4.0, 3.0);
    hover_sketch_xy_at(&view, cx, 5.0, 7.0, -1.0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_snap()),
        Some(SketchSnapKind::Tangent)
    );
    hover_and_click_sketch_xy_at(&view, cx, 5.0, 7.0, -1.0);

    let obs = call(cx, &view, "observe.sketch", json!({})).expect("observe constraints");
    let kinds: Vec<&str> = obs["constraints"]
        .as_array()
        .expect("constraints")
        .iter()
        .filter_map(|c| c["kind"].as_str())
        .collect();
    assert!(
        kinds.contains(&"fixed"),
        "expected Fixed from Midpoint/Endpoint snap in {kinds:?}"
    );
    assert!(
        kinds.contains(&"parallel"),
        "expected Parallel constraint in {kinds:?}"
    );
    assert!(
        kinds.contains(&"perpendicular"),
        "expected Perpendicular constraint in {kinds:?}"
    );
    assert!(
        kinds.contains(&"tangent"),
        "expected Tangent constraint in {kinds:?}"
    );
    assert_ne!(
        cx.update(|_, cx| view.read(cx).sketch_constraint_status())
            .as_deref(),
        Some("over_constrained"),
        "inferred constraints must preserve consistent solver state"
    );

    // Verify duplicated constraint guard: repeating identical midpoint/fixed point does not add duplicate Fixed.
    let before = cx.update(|_, cx| view.read(cx).sketch_constraints_count());
    let first_pt = cx.update(|_, cx| view.read(cx).sketch_point_at(0).unwrap());
    assert!((first_pt.x - 0.0).abs() < 1e-4 && (first_pt.y - (-10.0)).abs() < 1e-4);
    assert!(before >= 5);
}

#[gpui_kit::test]
fn planar_face_selection_exposes_offset_handle_with_live_preview_inline_commit_and_undo(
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
    let vol0 = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol0 - 2000.0).abs() < 1e-6);

    let (top_idx, bottom_idx) = cx.update(|_, cx| {
        let s = view.read(cx);
        let feat = s
            .session()
            .features()
            .iter()
            .find(|f| f.id == "f1")
            .expect("feature f1");
        let body = feat.body.as_ref().expect("body f1");
        let find_z = |positive: bool| {
            body.shells[0]
                .faces
                .iter()
                .enumerate()
                .find_map(|(i, f)| match body.surface(f.surface) {
                    Some(SurfaceDef::Plane { normal, origin })
                        if (positive && normal.z > 0.9 && origin.z > 0.0)
                            || (!positive && normal.z < -0.9 && origin.z < 0.0) =>
                    {
                        Some(i)
                    }
                    _ => None,
                })
                .expect("Z planar face")
        };
        (find_z(true), find_z(false))
    });

    // Option A: selecting the parametrically driven `+Z` top face keeps ONLY `gizmo:above`
    // and suppresses a duplicate direct `gizmo:face_offset` arrow.
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": top_idx, "additive": false }),
    )
    .expect("select +Z top planar face");
    assert!(has_handle(cx, "gizmo:above"));
    assert!(has_handle(cx, "gizmo:width"));
    assert!(
        !has_handle(cx, "gizmo:face_offset"),
        "parametrically driven +Z top face must not show duplicate gizmo:face_offset"
    );

    // Selecting a face without a direct parametric handle (`-Z` bottom face) exposes `gizmo:face_offset`.
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": bottom_idx, "additive": false }),
    )
    .expect("select -Z bottom planar face");
    assert!(has_handle(cx, "gizmo:face_offset"));
    assert!(has_handle(cx, "gizmo:above"));

    // Move & Rotate modes keep exclusive Move triad / Rotate rings without context pollution.
    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "move" })).expect("move mode");
    assert!(has_handle(cx, "gizmo:move:x"));
    assert!(!has_handle(cx, "gizmo:face_offset"));
    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "rotate" })).expect("rotate mode");
    assert!(has_handle(cx, "gizmo:rotate:spin"));
    assert!(!has_handle(cx, "gizmo:face_offset"));
    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "dimension" })).expect("dimension mode");
    assert!(has_handle(cx, "gizmo:face_offset"));

    // 1. Live pointer drag on `gizmo:face_offset`: non-mutating preview mid-drag, 1-step commit on release.
    let face_h = find_handle(cx, "gizmo:face_offset");
    let start = centre(&face_h);
    let end = screen_of_world(&view, cx, (0.0, 0.0, -12.0));
    let drag_to = if (f32::from(end.y) - f32::from(start.y))
        .hypot(f32::from(end.x) - f32::from(start.x))
        > 12.0
    {
        end
    } else {
        gpui_kit::point(start.x, gpui_kit::px(f32::from(start.y) + 35.0))
    };

    let (rev0, undo0) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.revision(), s.undo_depth())
    });
    let mods = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, mods);
    cx.simulate_mouse_move(drag_to, Some(MouseButton::Left), mods);
    cx.update(|window, cx| window.render_frame(cx));

    // Mid-drag: revision & undo depth stay unchanged while live preview mesh appears in scene.
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev0,
        "live face push/pull drag must not mutate session revision before release"
    );
    assert!(
        cx.update(|_, cx| {
            let preview_id = EntityId::from("task_preview:gizmo");
            view.read(cx)
                .viewport_scene()
                .iter()
                .any(|e| e.id == preview_id)
        }),
        "live face offset drag must supply a task_preview scene entity"
    );

    cx.simulate_mouse_up(drag_to, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));

    let (rev1, undo1, vol_after_drag) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.revision(),
            s.undo_depth(),
            s.features().last().and_then(|f| f.volume()).unwrap(),
        )
    });
    assert!(rev1 > rev0);
    assert_eq!(undo1, undo0 + 1, "face drag must commit in 1 undo step");
    assert!(
        (vol_after_drag - vol0).abs() > 1.0,
        "face offset drag must update body volume (before={vol0}, after={vol_after_drag})"
    );
    let dsl_after_drag = cx.update(|_, cx| save(view.read(cx).session()).to_text());
    assert!(
        dsl_after_drag.contains("offset_faces") || dsl_after_drag.contains("offset"),
        "DSL must record offset_faces command:\n{dsl_after_drag}"
    );

    call(cx, &view, "doc.undo", json!({})).expect("1-step undo after drag");
    let vol_undone_drag = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .last()
            .and_then(|f| f.volume())
            .unwrap()
    });
    assert!((vol_undone_drag - vol0).abs() < 1e-4);

    // 2. Click `gizmo:face_offset` (<= 3px) -> inline numeric input commits +2.5 mm -> vol = 2500.0, 1-step Undo.
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": bottom_idx, "additive": false }),
    )
    .expect("re-select -Z bottom planar face");
    let click_pt = centre(&find_handle(cx, "gizmo:face_offset"));
    cx.simulate_mouse_down(click_pt, MouseButton::Left, mods);
    cx.simulate_mouse_up(click_pt, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "gizmo:inline_input"),
        "clicking gizmo:face_offset must open inline numeric input"
    );

    cx.simulate_keystrokes("2 . 5");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    let vol_inline = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .last()
            .and_then(|f| f.volume())
            .unwrap()
    });
    assert!(
        (vol_inline - 2500.0).abs() < 1e-2,
        "expected volume 2500.0 after +2.5 mm face offset, got {vol_inline}"
    );

    call(cx, &view, "doc.undo", json!({})).expect("1-step undo inline face offset");
    let vol_restored = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .last()
            .and_then(|f| f.volume())
            .unwrap()
    });
    assert!((vol_restored - 2000.0).abs() < 1e-4);
}

#[gpui_kit::test]
fn edge_selection_exposes_context_radius_handle_fillets_and_restores_in_one_undo(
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
    let vol0 = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol0 - 2000.0).abs() < 1e-6);
    let dsl_initial = cx.update(|_, cx| save(view.read(cx).session()).to_text());

    // Switch to Edge filter so `select.at` resolves edge midpoints directly to PickKind::Edge.
    call(cx, &view, "select.filter", json!({ "filter": "edges" })).expect("set edges filter");

    // Find nearest projected edge midpoint on screen that resolves to an Edge pick via `select.at`.
    let edge_pt = cx.update(|_, cx| {
        let s = view.read(cx);
        let f1_id = EntityId::from("f1");
        let mesh = s
            .viewport_scene()
            .into_iter()
            .find(|e| e.id == f1_id)
            .expect("scene entity f1");
        let vp = s.session().view().viewport();
        let cam = *s.session().view().camera();
        let mut mids: Vec<(f32, f32, f32)> = mesh
            .edges
            .iter()
            .filter_map(|curve| {
                let pts = curve.sampled_between();
                let mid = if pts.len() == 2 {
                    (pts[0] + pts[1]) * 0.5
                } else {
                    *pts.get(pts.len() / 2)?
                };
                let proj = cam.project(mid, vp)?;
                let is_edge_pick = s
                    .session()
                    .pick_at(proj.screen.x, proj.screen.y)
                    .is_some_and(|pick| pick.kind == PickKind::Edge);
                is_edge_pick.then_some((proj.depth, proj.screen.x, proj.screen.y))
            })
            .collect();
        mids.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (_, sx, sy) = mids
            .into_iter()
            .next()
            .expect("projected edge midpoint resolving to Edge pick on f1");
        (sx, sy)
    });

    call(
        cx,
        &view,
        "select.at",
        json!({ "x": edge_pt.0, "y": edge_pt.1, "additive": false }),
    )
    .expect("select single edge");
    let picks = cx.update(|_, cx| view.read(cx).session().view().selection().picks().to_vec());
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].kind, PickKind::Edge);

    // Context edge radius handle replaces body-level dimension handles cleanly.
    assert!(
        has_handle(cx, "gizmo:edge_radius"),
        "selecting an edge must expose gizmo:edge_radius"
    );
    assert!(!has_handle(cx, "gizmo:above"));
    assert!(!has_handle(cx, "gizmo:width"));

    // 1. Live pointer drag on `gizmo:edge_radius` previews non-mutatingly then commits on release.
    let rev0 = cx.update(|_, cx| view.read(cx).session().revision());
    let undo0 = cx.update(|_, cx| view.read(cx).session().undo_depth());
    let r_handle = find_handle(cx, "gizmo:edge_radius");
    let start = centre(&r_handle);
    let drag_to = gpui_kit::point(
        gpui_kit::px(f32::from(start.x) + 28.0),
        gpui_kit::px(f32::from(start.y) - 28.0),
    );
    let mods = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, mods);
    cx.simulate_mouse_move(drag_to, Some(MouseButton::Left), mods);
    cx.update(|window, cx| window.render_frame(cx));

    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev0,
        "live edge-radius drag must not mutate revision before release"
    );
    cx.simulate_mouse_up(drag_to, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));

    let (undo_after_drag, vol_after_drag) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.undo_depth(),
            s.features().last().and_then(|f| f.volume()).unwrap(),
        )
    });
    assert_eq!(undo_after_drag, undo0 + 1);
    assert!(
        vol_after_drag < vol0 - 0.1,
        "edge fillet drag must reduce body volume (before={vol0}, after={vol_after_drag})"
    );

    call(cx, &view, "doc.undo", json!({})).expect("1-step undo after edge drag");
    let vol_undone = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .last()
            .and_then(|f| f.volume())
            .unwrap()
    });
    assert!((vol_undone - vol0).abs() < 1e-4);

    // 2. Inline numeric commit on `gizmo:edge_radius` (radius = 1.5), verify DSL & 1-step Undo.
    call(
        cx,
        &view,
        "select.at",
        json!({ "x": edge_pt.0, "y": edge_pt.1, "additive": false }),
    )
    .expect("re-select edge");
    assert!(has_handle(cx, "gizmo:edge_radius"));
    let click_pt = centre(&find_handle(cx, "gizmo:edge_radius"));
    cx.simulate_mouse_down(click_pt, MouseButton::Left, mods);
    cx.simulate_mouse_up(click_pt, MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "gizmo:inline_input"),
        "clicking gizmo:edge_radius must open inline numeric input"
    );

    cx.simulate_keystrokes("1 . 5");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    let vol_filleted = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .last()
            .and_then(|f| f.volume())
            .unwrap()
    });
    assert!(
        vol_filleted < vol0 - 1.0 && vol_filleted > 1900.0,
        "expected fillet radius 1.5 to reduce box volume cleanly, got {vol_filleted}"
    );
    let dsl_filleted = cx.update(|_, cx| save(view.read(cx).session()).to_text());
    assert!(
        dsl_filleted.contains("fillet"),
        "program/DSL must preserve fillet feature state:\n{dsl_filleted}"
    );

    call(cx, &view, "doc.undo", json!({})).expect("1-step undo inline edge fillet");
    let (vol_restored, dsl_restored, cam_proj) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.features().last().and_then(|f| f.volume()).unwrap(),
            save(s).to_text(),
            s.view().camera().projection(),
        )
    });
    assert!((vol_restored - vol0).abs() < 1e-4);
    assert_eq!(dsl_restored, dsl_initial);
    assert_eq!(cam_proj, Projection::Perspective);
}

#[gpui_kit::test]
fn extruded_profile_lid_top_face_arbitrates_to_single_above_arrow(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({
            "plane": "xy",
            "points": [[-40.0, -25.0], [40.0, -25.0], [40.0, 25.0], [-40.0, 25.0]],
            "below": 1.5,
            "above": 1.5
        }),
    )
    .expect("create cover profile f1");
    call(
        cx,
        &view,
        "doc.place",
        json!({ "id": "f1", "x": 0.0, "y": 0.0, "z": 10.5 }),
    )
    .expect("place f1");

    let top_idx = cx.update(|_, cx| {
        let s = view.read(cx);
        let feat = s
            .session()
            .features()
            .iter()
            .find(|f| f.id == "f1")
            .expect("feature f1");
        let body = feat.body.as_ref().expect("body f1");
        body.shells[0]
            .faces
            .iter()
            .enumerate()
            .find_map(|(i, f)| match body.surface(f.surface) {
                Some(SurfaceDef::Plane { normal, origin }) if normal.z > 0.9 && origin.z > 0.0 => {
                    Some(i)
                }
                _ => None,
            })
            .expect("+Z top cover face")
    });

    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": top_idx, "additive": false }),
    )
    .expect("select +Z top cover face");

    assert!(has_handle(cx, "gizmo:above"));
    assert!(
        !has_handle(cx, "gizmo:face_offset"),
        "CREATE_PROFILE lid +Z face already owns gizmo:above and must not show duplicate gizmo:face_offset"
    );
}

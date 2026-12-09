//! Round 4 / S1-5: closing a sketch — `sketch.extend`, `sketch.fillet`, `sketch.chamfer` — with the
//! live snap preview and the constraint state the overlay, the status bar and the inspector share.
//!
//! 1. `sketch.extend` moves one end of an open segment along its own line to the nearest neighbour,
//!    refuses when nothing lies ahead, and undoes to the exact pre-edit geometry.
//! 2. `sketch.fillet` rounds a closed outline's corner with a tangent arc, `sketch.chamfer` bevels
//!    it, both trim the two segments, and both refuse a radius or a distance that does not fit.
//! 3. Undo restores the pre-edit loop identically, and redoing the command reproduces it exactly.
//! 4. The live inference cue under the cursor is published as one word, and it clears on cancel.
//! 5. The DOF count and the constraint state are drawn in the sketch overlay and the inspector, and
//!    both read them through named handles.

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_model::Point2;
use cadio_viewer::{Vec3, Viewport};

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

fn refuse(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> String {
    call(cx, view, id, params)
        .err()
        .unwrap_or_else(|| panic!("`{id}` had to refuse and did not"))
        .to_string()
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

fn cx_volume(shell: &Shell) -> f64 {
    shell
        .session()
        .features()
        .iter()
        .find_map(|feature| feature.volume())
        .unwrap_or_default()
}

fn points(view: &gpui_kit::Entity<Shell>, cx: &mut gpui_kit::VisualTestContext) -> Vec<Point2> {
    cx.update(|_, cx| {
        let shell = view.read(cx);
        (0..shell.sketch_points())
            .filter_map(|index| shell.sketch_point_at(index))
            .collect()
    })
}

/// The viewport-relative pixel a plane point is painted at.
fn screen_of_plane(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    u: f64,
    v: f64,
) -> (f32, f32) {
    let handle = snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == "sketch:add" || handle.name == "viewport")
        .expect("missing handle `sketch:add` or `viewport`");
    let viewport = Viewport::new(handle.width, handle.height);
    cx.update(|_, cx| {
        let camera = *view.read(cx).session().view().camera();
        let screen = camera
            .project(Vec3::new(u as f32, v as f32, 0.0), viewport)
            .unwrap_or_else(|| panic!("({u}, {v}) is not on screen"))
            .screen;
        (screen.x, screen.y)
    })
}

#[gpui_kit::test]
fn wave39_extend_fillet_chamfer_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);

    // 1. An open segment extended to the construction line ahead of it.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    for [x, y] in [[0.0, 0.0], [4.0, 0.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add point");
    }
    call(cx, &view, "sketch.construction", json!({ "enabled": true })).expect("construction mode");
    for [x, y] in [[8.0, -2.0], [8.0, 2.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add construction point");
    }
    call(
        cx,
        &view,
        "sketch.construction",
        json!({ "enabled": false }),
    )
    .expect("contour mode");

    let before = points(&view, cx);
    let extended = call(cx, &view, "sketch.extend", json!({ "segment": 0 })).expect("extend");
    assert_eq!(extended["segment"], json!(0));
    assert_eq!(extended["to"], json!([8.0, 0.0]));
    let after = points(&view, cx);
    assert_eq!(after.len(), before.len());
    assert!(
        (after[1].x - 8.0).abs() < 1e-6 && after[1].y.abs() < 1e-6,
        "the end moved onto the construction line: {after:?}"
    );

    // Undo puts the end back exactly where it was, and redoing reproduces the same geometry.
    call(cx, &view, "sketch.undo_point", json!({})).expect("undo extend");
    assert_eq!(points(&view, cx), before, "undo restores the pre-edit loop");
    assert_eq!(
        call(cx, &view, "sketch.extend", json!({ "segment": 0 })).expect("extend again"),
        extended,
        "redoing the edit reproduces it"
    );
    assert_eq!(points(&view, cx), after);

    // A segment with nothing ahead refuses in words and leaves the geometry alone.
    let untouched = points(&view, cx);
    let why = refuse(
        cx,
        &view,
        "sketch.extend",
        json!({ "segment": 0, "end": false }),
    );
    assert!(
        why.contains("cannot be extended"),
        "the refusal names the condition: {why}"
    );
    assert_eq!(points(&view, cx), untouched);
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel");

    // 2. A fillet rounds the closed outline's corner with a tangent arc.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    call(cx, &view, "sketch.tool", json!({ "tool": "center_rect" })).expect("center_rect");
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add rectangle corner");
    }
    let rectangle = points(&view, cx);
    assert_eq!(rectangle.len(), 4, "a rectangle is four corners");
    let fillet = call(
        cx,
        &view,
        "sketch.fillet",
        json!({ "segment": 0, "other_segment": 1, "radius": 0.5 }),
    )
    .expect("fillet");
    assert_eq!(fillet["radius"], json!(0.5));
    assert!((fillet["tangent_length"].as_f64().unwrap() - 0.5).abs() < 1e-6);
    let filleted = points(&view, cx);
    assert_eq!(filleted.len(), 5, "the corner became two tangent points");
    let arcs = cx.update(|_, cx| view.read(cx).sketch_arcs());
    assert_eq!(arcs, 1, "the fillet is one tangent arc");

    // Undo restores the rectangle identically, with its arc gone.
    call(cx, &view, "sketch.undo_point", json!({})).expect("undo fillet");
    assert_eq!(points(&view, cx), rectangle);
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_arcs()), 0);
    // Redoing it reproduces the same loop, so the edit is deterministic.
    call(
        cx,
        &view,
        "sketch.fillet",
        json!({ "segment": 0, "other_segment": 1, "radius": 0.5 }),
    )
    .expect("fillet again");
    assert_eq!(points(&view, cx), filleted);

    // Negative controls: a zero radius, a radius too large for the legs, and one segment twice.
    for params in [
        json!({ "segment": 0, "other_segment": 1, "radius": 0.0 }),
        json!({ "segment": 0, "other_segment": 1, "radius": 50.0 }),
        json!({ "segment": 1, "other_segment": 1, "radius": 0.2 }),
        json!({ "segment": 0, "other_segment": 2, "radius": 0.2 }),
    ] {
        let why = refuse(cx, &view, "sketch.fillet", params);
        assert!(!why.is_empty());
    }
    assert_eq!(points(&view, cx), filleted, "refusals change nothing");

    // The rounded loop still closes into a body, losing exactly the corner the arc cut away: the
    // 2 x 1 rectangle with one r = 0.5 corner keeps 2 - 0.25 + pi * 0.25 / 4 mm2 per unit depth.
    call(cx, &view, "sketch.set_depth", json!({ "depth": 10.0 })).expect("depth");
    call(cx, &view, "sketch.close", json!({})).expect("close the filleted loop");
    let volume = cx.update(|_, cx| cx_volume(view.read(cx)));
    let expected = 10.0 * (2.0 - 0.25 + std::f64::consts::PI * 0.25 / 4.0);
    assert!(
        (volume - expected).abs() < 0.05,
        "the filleted body keeps {expected:.3} mm3, got {volume:.3}"
    );

    // 3. A chamfer bevels the corner with an unequal pair of distances.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    call(cx, &view, "sketch.tool", json!({ "tool": "center_rect" })).expect("center_rect");
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add rectangle corner");
    }
    let chamfer = call(
        cx,
        &view,
        "sketch.chamfer",
        json!({ "segment": 0, "other_segment": 1, "distance1": 0.5, "distance2": 0.25 }),
    )
    .expect("chamfer");
    assert_eq!(chamfer["distance1"], json!(0.5));
    assert_eq!(chamfer["distance2"], json!(0.25));
    assert_eq!(points(&view, cx).len(), 5);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_arcs()),
        0,
        "a chamfer is a straight bevel, not an arc"
    );
    // Negative controls: a zero distance, one past the end of a leg, and the same segment twice.
    for params in [
        json!({ "segment": 0, "other_segment": 1, "distance1": 0.0 }),
        json!({ "segment": 0, "other_segment": 1, "distance1": 50.0 }),
        json!({ "segment": 0, "other_segment": 0, "distance1": 0.2 }),
    ] {
        let why = refuse(cx, &view, "sketch.chamfer", params);
        assert!(!why.is_empty());
    }
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel");
}

#[gpui_kit::test]
fn wave39_snap_preview_and_constraint_state(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    for [x, y] in [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add point");
    }

    // 1. Hovering level with the previous point infers a horizontal cue, published as one word.
    // `dy = 0.02` is inside the 0.08 inference tolerance and `dx = 2.0` is well outside it.
    // Zoom out so the whole outline is on screen before asking where its pixels are.
    call(cx, &view, "view.zoom", json!({ "factor": 4.0 })).expect("zoom");
    let (hx, hy) = screen_of_plane(&view, cx, 2.0, 2.02);
    let canvas = find_handle(cx, "sketch:add");
    let at = gpui_kit::point(gpui_kit::px(canvas.x + hx), gpui_kit::px(canvas.y + hy));
    cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    let preview = cx.update(|_, cx| view.read(cx).sketch_snap_preview());
    assert_eq!(
        preview,
        Some("horizontal"),
        "the live cue reads as one word, and it is not silently absent"
    );
    // The overlay publishes the same word, and the status bar shows the same snap badge.
    let badge = find_handle(cx, "sketch:snap_preview");
    assert!(
        badge.width > 0.0 && badge.height > 0.0,
        "the cue is painted"
    );
    let summary = cx
        .update(|_, cx| view.read(cx).sketch_hud_summary())
        .expect("an active sketch has a HUD summary");
    assert!(
        summary.contains("[H]"),
        "the status overlay names the horizontal inference: {summary}"
    );
    let dof_handle = find_handle(cx, "sketch:dof");
    assert!(dof_handle.width > 0.0, "the DOF chip is painted");
    assert!(has_handle(cx, "sketch:constraint_state"));

    // 2. The inspector carries the same state through its own named handles.
    assert!(has_handle(cx, "inspector:sketch"), "the inspector card");
    assert!(has_handle(cx, "inspector:sketch:status"));
    assert!(has_handle(cx, "inspector:sketch:dof"));
    assert!(has_handle(cx, "inspector:sketch:state"));
    let state = cx.update(|_, cx| view.read(cx).sketch_constraint_state());
    assert_eq!(state, Some("under_constrained"), "a free sketch is under");
    let start_dof = cx.update(|_, cx| view.read(cx).sketch_dof()).unwrap();
    assert!(start_dof > 0, "a free sketch has freedom left");

    // 3. A constraint lowers the live DOF, and the inspector says so.
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    )
    .expect("horizontal");
    let after_h = cx.update(|_, cx| view.read(cx).sketch_dof()).unwrap();
    assert!(after_h < start_dof, "the constraint removed freedom");

    // 4. Closing the sketch clears the preview and the constraint card.
    call(cx, &view, "sketch.close", json!({})).expect("close");
    assert!(
        cx.update(|_, cx| view.read(cx).sketch_snap_preview())
            .is_none(),
        "the preview clears with the sketch"
    );
    assert!(!has_handle(cx, "inspector:sketch"));
}

#[gpui_kit::test]
fn wave39_corner_edits_drop_stale_constraints_and_keep_their_geometry(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);

    // A constrained closed rectangle: `horizontal` on segment 0 names a segment index that the
    // corner edit is about to renumber, so it must not be re-applied to the new bevel.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    call(cx, &view, "sketch.tool", json!({ "tool": "center_rect" })).expect("center_rect");
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add rectangle corner");
    }
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    )
    .expect("horizontal");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        1
    );

    // The fillet still rounds the corner: the constraint is dropped rather than misread, so the
    // arc is not flattened back onto the two vertices it replaced.
    call(
        cx,
        &view,
        "sketch.fillet",
        json!({ "segment": 0, "other_segment": 1, "radius": 0.5 }),
    )
    .expect("fillet");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        0,
        "the constraint naming the old segment index is dropped"
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_arcs()), 1);
    let filleted = points(&view, cx);
    assert_eq!(filleted.len(), 5);
    for expected in [Point2::new(0.5, -0.5), Point2::new(1.0, 0.0)] {
        assert!(
            filleted
                .iter()
                .any(|point| point.distance(expected) <= 1e-6),
            "the tangent point {expected:?} survives the re-solve: {filleted:?}"
        );
    }

    // The same holds for a chamfer's unequal distances.
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel");
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    call(cx, &view, "sketch.tool", json!({ "tool": "center_rect" })).expect("center_rect");
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add rectangle corner");
    }
    call(
        cx,
        &view,
        "sketch.constrain",
        json!({ "kind": "vertical", "segment": 1 }),
    )
    .expect("vertical");
    call(
        cx,
        &view,
        "sketch.chamfer",
        json!({ "segment": 0, "other_segment": 1, "distance1": 0.5, "distance2": 0.25 }),
    )
    .expect("chamfer");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        0
    );
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_arcs()), 0);
    let chamfered = points(&view, cx);
    assert_eq!(chamfered.len(), 5);
    for expected in [Point2::new(0.5, -0.5), Point2::new(1.0, -0.25)] {
        assert!(
            chamfered
                .iter()
                .any(|point| point.distance(expected) <= 1e-6),
            "the bevel point {expected:?} survives the re-solve: {chamfered:?}"
        );
    }
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel");
}

#[gpui_kit::test]
fn wave39_extend_construction_segment_onto_a_contour_segment(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);

    // A contour segment standing at x = 8, which the construction line will be run onto.
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
    for [x, y] in [[8.0, -2.0], [8.0, 2.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add contour point");
    }
    let contour = points(&view, cx);

    // A construction segment ending short of it, at (4, 0).
    call(cx, &view, "sketch.construction", json!({ "enabled": true })).expect("construction on");
    for [x, y] in [[0.0, 0.0], [4.0, 0.0]] {
        call(
            cx,
            &view,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add construction point");
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_construction_count()),
        1,
        "one construction segment was drawn"
    );

    // Extending it names a construction index, so every contour segment is a cutter: the end
    // lands on the contour at (8, 0) rather than finding nothing ahead.
    let extended = call(
        cx,
        &view,
        "sketch.extend",
        json!({ "segment": 0, "construction": true, "end": true }),
    )
    .expect("extend the construction segment");
    assert_eq!(extended["construction"], json!(true));
    assert_eq!(extended["segment"], json!(0));
    assert_eq!(extended["from"], json!([4.0, 0.0]));
    assert_eq!(extended["to"], json!([8.0, 0.0]));

    // The contour it ran onto is untouched: a construction extend rules against the loop, it does
    // not rewrite it.
    assert_eq!(
        points(&view, cx),
        contour,
        "the contour segment did not move"
    );
    // Now that the end sits on the contour there is nothing further ahead, and the refusal says so.
    let why = refuse(
        cx,
        &view,
        "sketch.extend",
        json!({ "segment": 0, "construction": true, "end": true }),
    );
    assert!(
        why.contains("cannot be extended"),
        "the refusal names the condition: {why}"
    );
    call(cx, &view, "sketch.cancel", json!({})).expect("cancel");
}

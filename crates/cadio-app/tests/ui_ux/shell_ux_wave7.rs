//! Wave 7 desktop shell integration tests: selected planar face sketching with flush
//! `at`-offset extrusion, auto Normal-To + Orthographic framing & exit restore,
//! Line/Rectangle/Circle tools, plane switcher, `Backspace`/`sketch.undo_point`,
//! on-canvas `sketch:dim` pills, direct keyboard numeric entry (`sketch.input` /
//! `sketch:typed`), and compact `sketch:bar` non-overlap with `viewport:compass`.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{HandleInfo, Placement};
use cadio_viewer::{Projection, Viewport};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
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

#[gpui_kit::test]
fn sketch_on_selected_planar_face_aligns_camera_extrudes_flush_and_restores_view(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);

    // 1. Refuse `on_face: true` before any face is selected.
    let no_face = call(cx, &view, "sketch.begin", json!({ "on_face": true }))
        .expect_err("on_face without face refuses");
    assert_eq!(no_face["kind"], json!("refused"));

    // 2. Build box `f1` (20 x 10 x 10 centered at origin, +Z top face at z = +5).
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

    let top_idx = cx.update(|_, cx| {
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
            .find_map(|(i, f)| match body.surface(f.surface) {
                Some(cadio_model::SurfaceDef::Plane { normal, origin })
                    if normal.z.abs() > 0.9 && origin.z > 0.0 =>
                {
                    Some(i)
                }
                _ => None,
            })
            .expect("+Z top face")
    });

    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": box1, "index": top_idx, "additive": false }),
    )
    .expect("select +Z face");

    // 3. Context menu exposes `viewport:menu:sketch` (`"Sketch on face"`), entering aligned Ortho view.
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Perspective
    );
    call(cx, &view, "ui.viewport_menu", json!({})).expect("open viewport menu");
    assert!(has_handle(cx, "viewport:menu:sketch"));
    press(cx, &view, "viewport:menu:sketch").expect("start sketch on face");

    assert!(has_handle(cx, "sketch:bar"));
    let (proj, eye_dir, at) = cx.update(|_, cx| {
        let s = view.read(cx);
        let cam = *s.session().view().camera();
        (
            cam.projection(),
            (cam.eye() - cam.target()).normalize().unwrap(),
            s.sketch_at(),
        )
    });
    assert_eq!(proj, Projection::Orthographic);
    assert!(
        eye_dir.z > 0.999,
        "camera must look Normal-To +Z: {eye_dir:?}"
    );
    assert_eq!(at, Some(5.0));

    // 4. Switch to Rectangle tool and commit flush 8x4x10 boss via `sketch.input`.
    call(cx, &view, "sketch.tool", json!({ "tool": "rect" })).expect("rect tool");
    call(cx, &view, "sketch.input", json!({ "value": "-4, -2" })).expect("corner 1");
    let committed = call(cx, &view, "sketch.input", json!({ "value": "8x4" })).expect("commit 8x4");
    let boss_id = committed["id"].as_str().unwrap().to_owned();
    assert!(
        !has_handle(cx, "sketch:bar"),
        "sketch closed after Rect commit"
    );

    // Boss lands flush on top of f1 (Placement::default, Z in [5.0, 15.0], exact 320 mm³).
    let (placement, vol, min_z, max_z, restored_proj) = cx.update(|_, cx| {
        let s = view.read(cx);
        let feat = s
            .session()
            .features()
            .iter()
            .find(|f| f.id == boss_id)
            .unwrap();
        let body = feat.body.as_ref().unwrap();
        let tris = cadio_kernel::tessellate(body, cadio_model::Tolerance::default()).unwrap();
        let (mut lo_z, mut hi_z) = (f64::INFINITY, f64::NEG_INFINITY);
        for tri in tris {
            for v in [tri.a, tri.b, tri.c] {
                lo_z = lo_z.min(v.z);
                hi_z = hi_z.max(v.z);
            }
        }
        (
            feat.placement,
            cadio_kernel::mass::volume(body),
            lo_z,
            hi_z,
            s.session().view().camera().projection(),
        )
    });
    assert_eq!(placement, Placement::default());
    assert!((vol - 320.0).abs() < 1e-6, "expected 320.0 mm³, got {vol}");
    assert!((min_z - 5.0).abs() < 1e-6, "flush bottom at z=5: {min_z}");
    assert!((max_z - 15.0).abs() < 1e-6, "boss top at z=15: {max_z}");
    assert_eq!(restored_proj, Projection::Perspective);

    // 5. Tilted face refuses clearly.
    call(
        cx,
        &view,
        "doc.place",
        json!({ "id": box1, "x": 0.0, "y": 0.0, "z": 0.0, "spin": 0.0, "tilt": 35.0, "roll": 0.0 }),
    )
    .expect("tilt f1");
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": box1, "index": top_idx, "additive": false }),
    )
    .expect("reselect tilted face");
    let tilted = call(cx, &view, "sketch.begin", json!({ "on_face": true }))
        .expect_err("tilted face refuses");
    assert!(
        tilted["message"]
            .as_str()
            .unwrap_or("")
            .contains("XY, XZ, or YZ"),
        "unexpected tilted face message: {tilted:?}"
    );
}

#[gpui_kit::test]
fn circle_tool_and_numeric_input_commit_exact_cylindrical_solid(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "view.zoom", json!({ "factor": 4.0 })).expect("zoom out for circle radius");
    call(
        cx,
        &view,
        "sketch.begin",
        json!({ "plane": "xy", "tool": "circle" }),
    )
    .expect("circle sketch");

    // Set center via numeric input, hover off-center (via both mouse move & `sketch.hover`) to trigger `sketch:dim`, preview `sketch:typed`.
    call(cx, &view, "sketch.input", json!({ "value": "0, 0" })).expect("circle center");
    let vp_handle = find_handle(cx, "sketch:add");
    let hover_pt = screen_of(&view, cx, (4.5, 0.0, 0.0));
    call(
        cx,
        &view,
        "sketch.hover",
        json!({
            "x": f32::from(hover_pt.x) - vp_handle.x,
            "y": f32::from(hover_pt.y) - vp_handle.y,
        }),
    )
    .expect("sketch.hover updates cursor");
    assert!(
        cx.update(|_, cx| view.read(cx).sketch_cursor().is_some()),
        "sketch.hover sets cursor"
    );
    cx.simulate_mouse_move(hover_pt, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "sketch:dim"),
        "expected live radius dimension pill"
    );

    call(
        cx,
        &view,
        "sketch.input",
        json!({ "value": "4.5", "commit": false }),
    )
    .expect("preview typed input");
    assert!(
        has_handle(cx, "sketch:typed"),
        "expected sketch:typed badge"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_typed().map(str::to_owned)),
        Some("4.5".to_owned())
    );

    // Commit radius 4.5 mm -> exact cylindrical volume π * 4.5² * 10 with 2 semicircular Cylinder surfaces.
    call(cx, &view, "sketch.input", json!({ "value": "4.5" })).expect("commit circle");
    let (features_len, cyl_count, volume) = cx.update(|_, cx| {
        let s = view.read(cx);
        let feats = s.session().features();
        let body = feats[0].body.as_ref().unwrap();
        let cyls = body
            .surfaces
            .iter()
            .filter(|surf| matches!(surf, cadio_model::SurfaceDef::Cylinder { .. }))
            .count();
        (feats.len(), cyls, cadio_kernel::mass::volume(body))
    });
    assert_eq!(features_len, 1);
    assert_eq!(cyl_count, 2);
    let expected = std::f64::consts::PI * 4.5 * 4.5 * 10.0;
    assert!(
        (volume - expected).abs() < 1e-6,
        "got {volume}, expected {expected}"
    );

    // Single undo removes committed cylinder.
    call(cx, &view, "doc.undo", json!({})).expect("undo circle");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        0
    );
}

#[gpui_kit::test]
fn line_tool_undo_point_plane_switcher_and_typed_escape_hierarchy(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "view.zoom", json!({ "factor": 4.0 })).expect("zoom out for XZ line");
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("xy sketch");

    // 1. Verify compact sketch:bar stays cleanly clear of ViewCube (`viewport:compass`).
    let bar = find_handle(cx, "sketch:bar");
    let compass = find_handle(cx, "viewport:compass");
    assert!(
        bar.x + bar.width < compass.x,
        "sketch:bar must stay left of ViewCube: bar={bar:?} compass={compass:?}"
    );
    assert!(has_handle(cx, "sketch:plane:xz"));

    // 2. Plane switcher updates plane and aligns camera along +Y; refuses once points exist.
    press(cx, &view, "sketch:plane:xz").expect("switch to XZ");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_plane().map(str::to_owned)),
        Some("xz".to_owned())
    );
    let eye_dir = cx.update(|_, cx| {
        let cam = *view.read(cx).session().view().camera();
        (cam.eye() - cam.target()).normalize().unwrap()
    });
    assert!(
        eye_dir.y > 0.99,
        "camera aligned along +Y for XZ: {eye_dir:?}"
    );

    call(cx, &view, "sketch.input", json!({ "value": "0, 0" })).expect("origin pt");
    let plane_refused = call(cx, &view, "sketch.plane", json!({ "plane": "yz" }))
        .expect_err("cannot switch plane after points");
    assert_eq!(plane_refused["kind"], json!("refused"));

    // 3. Hover +X direction, check live `sketch:dim`, advance exact length 10, then undo point.
    let along_x = screen_of(&view, cx, (5.0, 0.0, 0.0));
    cx.simulate_mouse_move(along_x, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "sketch:dim"));

    call(cx, &view, "sketch.input", json!({ "value": "10" })).expect("step length 10");
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 2);

    let undo = call(cx, &view, "sketch.undo_point", json!({})).expect("undo_point");
    assert_eq!(undo["undone"], json!(true));
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 1);

    // 4. Two-stage Escape hierarchy: first Escape clears `sketch:typed`, second cancels sketch.
    call(
        cx,
        &view,
        "sketch.input",
        json!({ "value": "12", "commit": false }),
    )
    .expect("preview typed");
    assert!(has_handle(cx, "sketch:typed"));

    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "sketch:typed"));
    assert!(
        has_handle(cx, "sketch:bar"),
        "first Escape only clears typed buffer"
    );

    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "sketch:bar"), "second Escape exits sketch");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().camera().projection()),
        Projection::Perspective
    );
}

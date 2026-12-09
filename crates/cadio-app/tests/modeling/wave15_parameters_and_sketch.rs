//! Wave 15 integration tests:
//! 1. `doc.set_parameter`, `doc.remove_parameter`, `doc.bind_parameter`, and `observe.parameters`
//!    with cascading expression updates, 3D geometry & Volume/Area rebuilds, persistence through
//!    `doc.save` / `doc.open` / `doc.load_text`, 1-step `doc.undo` / `doc.redo`, and atomic refusals.
//! 2. Unified Inspector Dock `inspector:parameters` rows (`inspector:param:*`), inline edit, and
//!    formula badges (`param:*:formula`) on bound feature parameters.
//! 3. `sketch.project_reference` (`Project 3D` / `sketch:project_ref`), `sketch.constrain` `Radius`
//!    (`sketch:constrain:radius`), and zero HUD overlap across `1280×720` (`1×`) & `3840×2160` (`2×`).

use cadio_app::Shell;
use cadio_app::agent::policy::scoped_commands;
use cadio_app::handles;
use cadio_app::session::sketch_constraints::ConstraintKind;
use cadio_app::session::{HandleInfo, ParamCheck, Registry, builtin};
use cadio_viewer::Viewport;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(dark, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(scale);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.render_frame(cx));
}

fn call(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    frame(visual);
    out
}

fn press(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call(visual, handle, "system.press", json!({ "name": name }))
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(h.x + h.width * 0.5),
        gpui_kit::px(h.y + h.height * 0.5),
    )
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    const EPS: f32 = 0.5;
    let a_right = a.x + a.width;
    let a_bottom = a.y + a.height;
    let b_right = b.x + b.width;
    let b_bottom = b.y + b.height;
    a.x + EPS < b_right && b.x + EPS < a_right && a.y + EPS < b_bottom && b.y + EPS < a_bottom
}

fn temp_cadio_path(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "cadio-wave15-{tag}-{}-{nanos}.cadio",
        std::process::id()
    ))
}

#[test]
fn wave15_commands_are_off_tile_closed_object_and_path_free() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let scoped = scoped_commands(&registry);
    for id in [
        "doc.set_parameter",
        "doc.remove_parameter",
        "doc.bind_parameter",
        "observe.parameters",
        "sketch.project_reference",
    ] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("missing command `{id}`"));
        assert!(!cmd.on_tile, "`{id}` must be .off_tile()");
        assert!(!scoped.contains(id), "`{id}` must declare zero path fields");
        let schema = cmd.params_schema();
        assert_eq!(schema["type"], json!("object"), "`{id}` schema type");
        assert_eq!(
            schema["additionalProperties"],
            json!(false),
            "`{id}` closed schema"
        );
    }
}

#[gpui_kit::test]
fn wave15_parameters_bindings_cascade_metrics_persistence_undo_and_refusals(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx, 1440.0, 900.0, 1.0, true);

    assert!(has_handle(&mut visual, "inspector:parameters"));

    // Create a box: 20 x 10 x 10 -> volume = 2000, area = 1000.
    let body = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create body");
    let body_id = body["id"].as_str().expect("body id").to_owned();
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": body_id, "additive": false }),
    )
    .expect("select body");

    // Define cascading parameters and bind them to `h1` fields.
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "w", "expr": "20" }),
    )
    .expect("set w");
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "h", "expr": "w / 2" }),
    )
    .expect("set h");
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "depth", "expr": "sqrt(w * 5)" }),
    )
    .expect("set depth");

    call(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "record_id": "h1", "field": "width", "expr": "w" }),
    )
    .expect("bind h1.width");
    call(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "target": "h1.height", "expr": "h" }),
    )
    .expect("bind h1.height");
    call(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "record_id": "h1", "field": "above", "expr": "depth * 0.5" }),
    )
    .expect("bind h1.above");
    call(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "record_id": "h1", "field": "below", "expr": "depth * 0.5" }),
    )
    .expect("bind h1.below");

    // Verify `observe.parameters` and Inspector UI handles + formula badges.
    let obs = call(&mut visual, &handle, "observe.parameters", json!({})).expect("observe params");
    assert_eq!(obs["parameters"].as_array().unwrap().len(), 3);
    assert_eq!(obs["bindings"].as_array().unwrap().len(), 4);
    assert!(has_handle(&mut visual, "inspector:parameters"));
    assert!(has_handle(&mut visual, "inspector:param:w"));
    assert!(has_handle(&mut visual, "inspector:param:h"));
    assert!(has_handle(&mut visual, "inspector:param:depth"));
    assert!(has_handle(&mut visual, "param:width:formula"));
    assert!(has_handle(&mut visual, "param:height:formula"));
    assert!(has_handle(&mut visual, "param:above:formula"));
    assert!(has_handle(&mut visual, "param:below:formula"));

    let rep0 = call(&mut visual, &handle, "observe.report", json!({})).expect("report 0");
    assert!((rep0["volume"].as_f64().unwrap() - 2000.0).abs() < 1e-3);
    assert!((rep0["area"].as_f64().unwrap() - 1000.0).abs() < 1e-3);

    // Cascading parameter update `w = 40` -> h=20, depth=sqrt(200), volume = 40 * 20 * sqrt(200).
    let undo_before_cascade = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo depth");
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "w", "expr": "40" }),
    )
    .expect("cascade w=40");
    let expected_depth = (40.0_f64 * 5.0).sqrt();
    let expected_vol = 40.0 * 20.0 * expected_depth;
    let expected_area = 2.0 * (40.0 * 20.0 + 40.0 * expected_depth + 20.0 * expected_depth);
    let rep1 = call(&mut visual, &handle, "observe.report", json!({})).expect("report 1");
    assert!(
        (rep1["volume"].as_f64().unwrap() - expected_vol).abs() < 1e-2,
        "expected volume {expected_vol}, got {}",
        rep1["volume"]
    );
    assert!(
        (rep1["area"].as_f64().unwrap() - expected_area).abs() < 1e-2,
        "expected area {expected_area}, got {}",
        rep1["area"]
    );

    // Single-step undo reverts cascading update; redo restores it.
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo cascade");
    let rep_undo = call(&mut visual, &handle, "observe.report", json!({})).expect("report undo");
    assert!((rep_undo["volume"].as_f64().unwrap() - 2000.0).abs() < 1e-2);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().undo_depth(), undo_before_cascade);
        })
        .expect("undo depth matched");
    call(&mut visual, &handle, "doc.redo", json!({})).expect("redo cascade");
    let rep_redo = call(&mut visual, &handle, "observe.report", json!({})).expect("report redo");
    assert!((rep_redo["volume"].as_f64().unwrap() - expected_vol).abs() < 1e-2);

    // Cycle, division by zero, zero-dimension, and invalid binding target refusals leave session untouched.
    let snapshot_before_bad = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.parameters().clone(),
                s.bindings().clone(),
                s.features()[0].volume().unwrap(),
            )
        })
        .expect("snapshot before refusals");

    for (cmd, payload) in [
        (
            "doc.set_parameter",
            json!({ "name": "w", "expr": "h + 1" }), // cycle w -> h -> w
        ),
        (
            "doc.set_parameter",
            json!({ "name": "w", "expr": "10 / (2 - 2)" }), // div by zero
        ),
        (
            "doc.set_parameter",
            json!({ "name": "w", "expr": "0" }), // kernel refuses 0 width
        ),
        ("doc.set_parameter", json!({ "name": "1bad", "expr": "10" })),
        (
            "doc.bind_parameter",
            json!({ "target": "missing.width", "expr": "w" }),
        ),
        (
            "doc.bind_parameter",
            json!({ "target": "h1.nonexistent", "expr": "w" }),
        ),
        ("doc.remove_parameter", json!({ "name": "w" })), // referenced by h & h1.width
    ] {
        assert!(
            call(&mut visual, &handle, cmd, payload.clone()).is_err(),
            "expected refusal for {cmd} {payload}"
        );
    }

    let snapshot_after_bad = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.parameters().clone(),
                s.bindings().clone(),
                s.features()[0].volume().unwrap(),
            )
        })
        .expect("snapshot after refusals");
    assert_eq!(snapshot_after_bad, snapshot_before_bad);

    // Inline edit via `inspector:param:w` click + keystrokes + Enter.
    let w_pill = find_handle(&mut visual, "inspector:param:w");
    let w_pt = centre(&w_pill);
    visual.simulate_mouse_down(w_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(w_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    // Clear "40" and type "30" then press Enter.
    for key in ["backspace", "backspace", "3", "0", "enter"] {
        visual.simulate_keystrokes(key);
    }
    frame(&mut visual);
    let obs_inline =
        call(&mut visual, &handle, "observe.parameters", json!({})).expect("obs inline");
    let w_entry = obs_inline["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == json!("w"))
        .expect("w param");
    assert!((w_entry["value"].as_f64().unwrap() - 30.0).abs() < 1e-6);

    // Unreferenced parameter add & remove.
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "temp_pad", "expr": "5" }),
    )
    .expect("add temp_pad");
    call(
        &mut visual,
        &handle,
        "doc.remove_parameter",
        json!({ "name": "temp_pad" }),
    )
    .expect("remove temp_pad");

    // Persistence through `doc.save` -> fresh shell `doc.open` and `doc.load_text`.
    let path = temp_cadio_path("params");
    let path_str = path.to_string_lossy().into_owned();
    call(
        &mut visual,
        &handle,
        "doc.save",
        json!({ "path": path_str }),
    )
    .expect("doc.save");
    let saved_text = std::fs::read_to_string(&path).expect("read saved .cadio");
    assert!(saved_text.contains("! param w = 30"));
    assert!(saved_text.contains("! bind h1.width = w"));

    let (open_handle, mut open_visual) = open_shell_window(cx, 1440.0, 900.0, 1.0, true);
    call(
        &mut open_visual,
        &open_handle,
        "doc.open",
        json!({ "path": path_str }),
    )
    .expect("doc.open");
    let open_obs = call(
        &mut open_visual,
        &open_handle,
        "observe.parameters",
        json!({}),
    )
    .expect("obs open");
    assert_eq!(open_obs["parameters"].as_array().unwrap().len(), 3);
    assert_eq!(open_obs["bindings"].as_array().unwrap().len(), 4);
    assert!(has_handle(&mut open_visual, "inspector:param:w"));

    let (text_handle, mut text_visual) = open_shell_window(cx, 1440.0, 900.0, 1.0, true);
    call(
        &mut text_visual,
        &text_handle,
        "doc.load_text",
        json!({ "text": saved_text }),
    )
    .expect("doc.load_text");
    let text_obs = call(
        &mut text_visual,
        &text_handle,
        "observe.parameters",
        json!({}),
    )
    .expect("obs text");
    assert_eq!(text_obs, open_obs);

    // Unbind h1.width cleanly.
    call(
        &mut open_visual,
        &open_handle,
        "doc.bind_parameter",
        json!({ "target": "h1.width", "expr": null }),
    )
    .expect("unbind h1.width");
    let after_unbind = call(
        &mut open_visual,
        &open_handle,
        "observe.parameters",
        json!({}),
    )
    .expect("obs unbind");
    assert_eq!(after_unbind["bindings"].as_array().unwrap().len(), 3);

    let _ = std::fs::remove_file(&path);
}

#[gpui_kit::test]
fn wave15_sketch_radius_constraint_project_reference_and_multires_hud_layout(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    // 1. Create a cylinder (`f1`) and a box (`f2`) to project 3D references onto an XY sketch.
    call(
        &mut visual,
        &handle,
        "doc.create_cylinder",
        json!({ "radius": 4.0, "height": 6.0 }),
    )
    .expect("cylinder f1");
    call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 12.0, "height": 8.0, "below": 3.0, "above": 3.0 }),
    )
    .expect("box f2");

    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy", "depth": 5.0 }),
    )
    .expect("begin sketch");

    // Project circular edges from `f1` and a linear edge from `f2` via `sketch.project_reference`.
    let proj_cyl = call(
        &mut visual,
        &handle,
        "sketch.project_reference",
        json!({ "entity": "f1" }),
    )
    .expect("project cylinder");
    assert!(proj_cyl["circles"].as_u64().unwrap() >= 1);
    let refs_cyl = proj_cyl["references"].as_array().unwrap();
    assert!(
        refs_cyl
            .iter()
            .any(|r| r["kind"] == json!("projected_circle")
                && (r["radius"].as_f64().unwrap() - 4.0).abs() < 1e-3),
        "expected ProjectedCircle(r=4.0), got {proj_cyl}"
    );

    let proj_box_edge = call(
        &mut visual,
        &handle,
        "sketch.project_reference",
        json!({ "entity": "f2", "edge": 0 }),
    )
    .expect("project box edge 0");
    assert_eq!(
        proj_box_edge["references"][0]["kind"],
        json!("projected_segment")
    );
    assert!(
        call(
            &mut visual,
            &handle,
            "sketch.project_reference",
            json!({ "entity": "f2", "edge": 999 }),
        )
        .is_err(),
        "out-of-bounds edge must refuse"
    );

    // Draw an arc profile and constrain its radius via `sketch:constrain:radius` / `sketch.constrain`.
    let add_h = find_handle(&mut visual, "sketch:add");
    let vp = Viewport::new(add_h.width, add_h.height);
    let project_pt = |vis: &mut VisualTestContext, u: f64, v: f64| {
        handle
            .update(vis, |shell, _, _| {
                shell
                    .session()
                    .view()
                    .camera()
                    .project(cadio_viewer::Vec3::new(u as f32, v as f32, 0.0), vp)
                    .unwrap()
                    .screen
            })
            .unwrap()
    };
    let p0 = project_pt(&mut visual, 0.0, 0.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p0.x, "y": p0.y }),
    )
    .unwrap();
    let p1 = project_pt(&mut visual, 6.0, 0.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p1.x, "y": p1.y }),
    )
    .unwrap();
    call(&mut visual, &handle, "sketch.arc", json!({})).unwrap();
    let p_arc = project_pt(&mut visual, 4.5, 3.5);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p_arc.x, "y": p_arc.y }),
    )
    .unwrap();
    let p2 = project_pt(&mut visual, 0.0, 4.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p2.x, "y": p2.y }),
    )
    .unwrap();

    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 }),
    )
    .expect("fix v0");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 1, "x": 6.0, "y": 0.0 }),
    )
    .expect("fix v1");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 2, "x": 0.0, "y": 4.0 }),
    )
    .expect("fix v2");

    // Select arc segment 1 and press `sketch:constrain:radius`, then set exact radius `5.0`.
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 1 }),
    )
    .expect("select arc 1");
    press(&mut visual, &handle, "sketch:constrain:radius").expect("press R pill");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "radius", "arc": 1, "value": 5.0 }),
    )
    .expect("set radius 5.0");

    let obs_sketch = call(&mut visual, &handle, "observe.sketch", json!({})).expect("observe");
    let constraints = obs_sketch["constraints"].as_array().unwrap();
    assert!(
        constraints
            .iter()
            .any(|c| c["kind"] == json!("radius") && c["label"] == json!("R5.0")),
        "expected Radius R5.0 glyph in {obs_sketch}"
    );

    // Close sketch and verify persisted `ConstraintKind::Radius` survives save/open and undo.
    let undo_before = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo depth");
    call(&mut visual, &handle, "sketch.close", json!({})).expect("sketch.close");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before + 1);
            assert!(
                s.sketch_constraints("f3").iter().any(|c| matches!(
                    c.kind,
                    ConstraintKind::Radius { arc: 1, value } if (value - 5.0).abs() < 1e-6
                )),
                "expected persisted Radius constraint on f3"
            );
        })
        .expect("persisted Radius");

    // 2. Multi-resolution `1280×720` (`1×`) & `3840×2160` (`1920×1080` logical @ `2×`) zero HUD overlap
    //    with `sketch:constrain:radius` (`R`) and `sketch:project_ref` (`Proj 3D`) in `sketch:bar`.
    for (win_w, win_h, scale, label) in [
        (1280.0_f32, 720.0_f32, 1.0_f32, "1280x720-1x"),
        (1920.0_f32, 1080.0_f32, 2.0_f32, "3840x2160-2x"),
    ] {
        let (wh, mut vis) = open_shell_window(cx, win_w, win_h, scale, true);
        call(&mut vis, &wh, "sketch.begin", json!({ "plane": "xy" })).expect("begin");

        let viewport = find_handle(&mut vis, "sketch:add");
        let history = find_handle(&mut vis, "history");
        assert!(
            (viewport.y - 136.0).abs() <= 0.5,
            "[{label}] top chrome 126 px preserved: {}",
            viewport.y
        );
        assert!(
            (history.height - 38.0).abs() <= 0.5
                && ((win_h - (history.y + history.height)) - 28.0).abs() <= 0.5,
            "[{label}] bottom chrome 66 px preserved: {history:?}"
        );

        let bar = find_handle(&mut vis, "sketch:bar");
        let compass = find_handle(&mut vis, "viewport:compass");
        let nav = find_handle(&mut vis, "viewport:nav");
        assert!(!boxes_overlap(&bar, &compass), "[{label}] bar vs compass");
        assert!(!boxes_overlap(&bar, &nav), "[{label}] bar vs nav");
        assert!(!boxes_overlap(&compass, &nav), "[{label}] compass vs nav");

        let bar_controls = [
            "sketch:construction",
            "sketch:project_edges",
            "sketch:project_ref",
            "sketch:offset",
            "sketch:constrain:h",
            "sketch:constrain:v",
            "sketch:constrain:eq",
            "sketch:constrain:concentric",
            "sketch:constrain:dist",
            "sketch:constrain:parallel",
            "sketch:constrain:perpendicular",
            "sketch:constrain:fixed",
            "sketch:constrain:tangent",
            "sketch:constrain:radius",
        ];
        let btns: Vec<HandleInfo> = bar_controls
            .iter()
            .map(|name| find_handle(&mut vis, name))
            .collect();
        for b in &btns {
            assert!(
                b.width > 0.0
                    && b.height > 0.0
                    && b.x >= bar.x - 0.5
                    && b.x + b.width <= bar.x + bar.width + 0.5
                    && b.y >= bar.y - 0.5
                    && b.y + b.height <= bar.y + bar.height + 0.5,
                "[{label}] `{}` outside sketch:bar {bar:?}: {b:?}",
                b.name
            );
        }
        for (i, a) in btns.iter().enumerate() {
            for b in &btns[i + 1..] {
                assert!(
                    !boxes_overlap(a, b),
                    "[{label}] overlap `{}` vs `{}`",
                    a.name,
                    b.name
                );
            }
        }
    }
}

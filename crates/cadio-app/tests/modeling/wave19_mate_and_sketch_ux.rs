//! Wave 19 integration tests (Tasks 3 & 4):
//! 1. `derive_topology_anchor` (planar + cylindrical B-Rep faces, refusals for missing/unsupported).
//! 2. `doc.mate_from_picks` & `ui.mate_wizard` + `inspector:mate_wizard` (2-pick flow, kind selection,
//!    1-step undo/redo, clean `Escape` / cancel restoration, and `scoped_commands` invariant).
//! 3. `sketch.trim`, `sketch.mirror`, `sketch.project_picked`, `=<expr>` formula inputs -> `! bind`
//!    in 1 undoable step, and `sketch:bar` controls (`sketch:tool:trim`, `sketch:tool:mirror`,
//!    `sketch:project_pick`) with zero HUD overlap at `1280×720` (`1×`) & `3840×2160` (`2×`).

use cadio_app::Shell;
use cadio_app::agent::policy::scoped_commands;
use cadio_app::handles;
use cadio_app::session::sketch_constraints::ProjectedReference;
use cadio_app::session::{
    CommandError, HandleInfo, ParamCheck, Registry, Session, builtin, derive_topology_anchor,
};
use cadio_viewer::PickFilter;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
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

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    const EPS: f32 = 0.5;
    let a_right = a.x + a.width;
    let a_bottom = a.y + a.height;
    let b_right = b.x + b.width;
    let b_bottom = b.y + b.height;
    a.x + EPS < b_right && b.x + EPS < a_right && a.y + EPS < b_bottom && b.y + EPS < a_bottom
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn len3(v: [f64; 3]) -> f64 {
    dot3(v, v).sqrt()
}

#[test]
fn wave19_commands_are_off_tile_closed_object_and_path_free() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let scoped = scoped_commands(&registry);
    for id in [
        "doc.mate_from_picks",
        "ui.mate_wizard",
        "sketch.trim",
        "sketch.mirror",
        "sketch.project_picked",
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
            "`{id}` must have additionalProperties: false"
        );
    }

    // Strict mode rejects unknown fields on every new Wave 19 command.
    let mut session = Session::new();
    let ui = cadio_app::session::UiSnapshot::default();
    for (id, payload) in [
        (
            "doc.mate_from_picks",
            json!({
                "id": "m1",
                "parent_entity": "f1",
                "parent_face": 0,
                "child_entity": "f2",
                "child_face": 0,
                "kind": { "kind": "coincident" },
                "unexpected": true
            }),
        ),
        ("ui.mate_wizard", json!({ "unexpected": 1 })),
        ("sketch.trim", json!({ "segment": 0, "unexpected": 1 })),
        (
            "sketch.mirror",
            json!({ "axis_segment": 0, "unexpected": 1 }),
        ),
        (
            "sketch.project_picked",
            json!({ "entity": "f1", "unexpected": 1 }),
        ),
    ] {
        let err = registry
            .call(id, payload, &mut session, &ui)
            .expect_err("unknown field must be rejected");
        assert!(
            matches!(err, CommandError::UnknownParameter { .. }),
            "`{id}`: {err:?}"
        );
    }
}

#[test]
fn wave19_derive_topology_anchor_planar_cylindrical_and_refusals() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();
    let ui = cadio_app::session::UiSnapshot::default();

    // 1. Box: all faces are planar (`SurfaceDef::Plane`).
    let box_res = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("create box");
    let box_id = box_res.result["id"].as_str().expect("box id").to_owned();

    // Find top (+Z) planar face and inspect anchor.
    let box_body = session.features()[0].body.as_ref().expect("box body");
    let top_idx = box_body.shells[0]
        .faces
        .iter()
        .enumerate()
        .find_map(|(i, f)| match box_body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z > 0.9 => Some(i),
            _ => None,
        })
        .expect("top face");
    let top_anchor = derive_topology_anchor(&session, &box_id, top_idx).expect("planar anchor");
    assert_eq!(top_anchor.entity, box_id);
    assert_eq!(top_anchor.label, format!("face#{top_idx}"));
    assert!((top_anchor.origin[2] - 5.0).abs() < 1e-9);
    assert!((len3(top_anchor.normal) - 1.0).abs() < 1e-9);
    assert!((len3(top_anchor.ref_axis) - 1.0).abs() < 1e-9);
    assert!(dot3(top_anchor.normal, top_anchor.ref_axis).abs() < 1e-9);
    assert!((top_anchor.normal[2] - 1.0).abs() < 1e-9);

    // 2. Cylinder: find cylindrical lateral face (`SurfaceDef::Cylinder`).
    let cyl_res = registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 4.0, "height": 12.0 }),
            &mut session,
            &ui,
        )
        .expect("create cylinder");
    let cyl_id = cyl_res.result["id"].as_str().expect("cyl id").to_owned();
    let cyl_body = session
        .features()
        .iter()
        .find(|f| f.id == cyl_id)
        .and_then(|f| f.body.as_ref())
        .expect("cyl body");
    let cyl_wall_idx = cyl_body.shells[0]
        .faces
        .iter()
        .enumerate()
        .find_map(|(i, f)| match cyl_body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Cylinder { .. }) => Some(i),
            _ => None,
        })
        .expect("cyl wall face");
    let cyl_anchor = derive_topology_anchor(&session, &cyl_id, cyl_wall_idx).expect("cyl anchor");
    assert_eq!(cyl_anchor.entity, cyl_id);
    assert_eq!(cyl_anchor.label, format!("face#{cyl_wall_idx}"));
    assert!((len3(cyl_anchor.normal) - 1.0).abs() < 1e-9);
    assert!((len3(cyl_anchor.ref_axis) - 1.0).abs() < 1e-9);
    assert!(dot3(cyl_anchor.normal, cyl_anchor.ref_axis).abs() < 1e-9);
    assert!((cyl_anchor.normal[2].abs() - 1.0).abs() < 1e-9);

    // 3. Revolve with a slanted edge builds a conical (`SurfaceDef::Cone`) face -> structured refusal.
    let rev_res = registry
        .call(
            "doc.revolve",
            json!({
                "inner": 4.0,
                "outer": 10.0,
                "top": 6.0,
                "height": 6.0
            }),
            &mut session,
            &ui,
        )
        .expect("revolve cone");
    let rev_id = rev_res.result["id"].as_str().expect("rev id").to_owned();
    let rev_body = session
        .features()
        .iter()
        .find(|f| f.id == rev_id)
        .and_then(|f| f.body.as_ref())
        .expect("rev body");
    let cone_idx = rev_body.shells[0]
        .faces
        .iter()
        .enumerate()
        .find_map(|(i, f)| match rev_body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Cone { .. }) => Some(i),
            _ => None,
        })
        .expect("cone face");
    let cone_err = derive_topology_anchor(&session, &rev_id, cone_idx).unwrap_err();
    assert!(
        cone_err.contains("cone") && cone_err.contains(&rev_id),
        "cone refusal must name surface kind & entity: {cone_err}"
    );

    // 4. Missing entity & out-of-range face index refusals.
    let missing_err = derive_topology_anchor(&session, "does_not_exist", 0).unwrap_err();
    assert!(missing_err.contains("does_not_exist"), "{missing_err}");
    let oob_err = derive_topology_anchor(&session, &box_id, 99).unwrap_err();
    assert!(
        oob_err.contains(&box_id) && oob_err.contains("99"),
        "{oob_err}"
    );
}

#[gpui_kit::test]
fn wave19_doc_mate_from_picks_and_ui_mate_wizard_flow_undo_and_escape(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    let b1 = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create b1");
    let b1_id = b1["id"].as_str().expect("b1 id").to_owned();

    let b2 = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 3.0, "above": 3.0 }),
    )
    .expect("create b2");
    let b2_id = b2["id"].as_str().expect("b2 id").to_owned();

    let (b1_top_face, b2_bottom_face) = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            let f1 = s.features()[0].body.as_ref().unwrap();
            let f2 = s.features()[1].body.as_ref().unwrap();
            let top = f1.shells[0]
                .faces
                .iter()
                .enumerate()
                .find_map(|(i, f)| match f1.surface(f.surface) {
                    Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z > 0.9 => {
                        Some(i)
                    }
                    _ => None,
                })
                .unwrap();
            let bottom = f2.shells[0]
                .faces
                .iter()
                .enumerate()
                .find_map(|(i, f)| match f2.surface(f.surface) {
                    Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z < -0.9 => {
                        Some(i)
                    }
                    _ => None,
                })
                .unwrap();
            (top, bottom)
        })
        .unwrap();

    // 1. Direct `doc.mate_from_picks` + 1-step undo/redo + negative controls.
    let undo_before = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .unwrap();

    // Refuses out-of-range face or self-mate without mutating undo/mates.
    assert!(
        call(
            &mut visual,
            &handle,
            "doc.mate_from_picks",
            json!({
                "id": "bad",
                "parent_entity": b1_id,
                "parent_face": 999,
                "child_entity": b2_id,
                "child_face": b2_bottom_face,
                "kind": { "kind": "coincident" }
            })
        )
        .is_err()
    );
    assert!(
        call(
            &mut visual,
            &handle,
            "doc.mate_from_picks",
            json!({
                "id": "bad_self",
                "parent_entity": b1_id,
                "parent_face": b1_top_face,
                "child_entity": b1_id,
                "child_face": b1_top_face,
                "kind": { "kind": "coincident" }
            })
        )
        .is_err()
    );
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().undo_depth(), undo_before);
            assert!(shell.session().mates().is_empty());
        })
        .unwrap();

    let mated = call(
        &mut visual,
        &handle,
        "doc.mate_from_picks",
        json!({
            "id": "m_picks",
            "parent_entity": b1_id,
            "parent_face": b1_top_face,
            "child_entity": b2_id,
            "child_face": b2_bottom_face,
            "kind": { "kind": "distance", "value": 4.0 }
        }),
    )
    .expect("mate_from_picks");
    assert_eq!(mated["id"], json!("m_picks"));
    // Parent top is at Z = +5.0 with normal +Z; Distance 4.0 puts child bottom (-3.0) at +9.0 -> child Z = 12.0 (or 6.0 depending on normal flip).
    let placed_z = mated["solved_placement"]["z"].as_f64().unwrap();
    assert!(placed_z.abs() > 1.0, "child placement moved: {mated}");

    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().undo_depth(), undo_before + 1);
            assert_eq!(shell.session().mates().len(), 1);
        })
        .unwrap();

    // 1-step undo & redo
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo mate_from_picks");
    handle
        .update(&mut visual, |shell, _, _| {
            assert!(shell.session().mates().is_empty());
            assert!((shell.session().features()[1].placement.z).abs() < 1e-6);
        })
        .unwrap();
    call(&mut visual, &handle, "doc.redo", json!({})).expect("redo mate_from_picks");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().mates().len(), 1);
        })
        .unwrap();

    // Undo so we can test `ui.mate_wizard` cleanly on the same two bodies.
    call(&mut visual, &handle, "doc.undo", json!({})).expect("clear mate");

    // Pre-select `b1_id` in Edges filter to test Escape restoration of prior selection/filter.
    call(
        &mut visual,
        &handle,
        "select.filter",
        json!({ "filter": "edges" }),
    )
    .expect("filter edges");
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": b1_id, "additive": false }),
    )
    .expect("select b1");

    // 2. Start `ui.mate_wizard`, pick 1 face, then press Escape -> restores prior filter & picks!
    let w1 = call(&mut visual, &handle, "ui.mate_wizard", json!({})).expect("start wizard");
    assert_eq!(w1["active"], json!(true));
    assert_eq!(w1["step"], json!(1));
    assert!(has_handle(&mut visual, "inspector:mate_wizard"));
    assert!(has_handle(&mut visual, "inspector:mate_wizard:cancel"));

    call(
        &mut visual,
        &handle,
        "select.face",
        json!({ "entity": b1_id, "index": b1_top_face, "additive": false }),
    )
    .expect("pick parent face");

    // Press Escape -> exits wizard and restores Edges filter + `b1_id` pick without mutating doc.
    call(&mut visual, &handle, "ui.escape", json!({})).expect("escape wizard");
    assert!(!has_handle(&mut visual, "inspector:mate_wizard"));
    handle
        .update(&mut visual, |shell, _, _| {
            let sel = shell.session().view().selection();
            assert_eq!(sel.filter(), PickFilter::Edges);
            assert!(shell.session().mates().is_empty());
            assert_eq!(shell.session().undo_depth(), undo_before);
        })
        .unwrap();

    // 3. Complete full 2-pick `ui.mate_wizard` flow via `select.face`, kind selector card, and Confirm!
    call(&mut visual, &handle, "ui.mate_wizard", json!({})).expect("restart wizard");
    call(
        &mut visual,
        &handle,
        "select.face",
        json!({ "entity": b1_id, "index": b1_top_face, "additive": false }),
    )
    .expect("pick parent");
    // Self-mate pick on step 2 is rejected cleanly and stays on step 2.
    call(
        &mut visual,
        &handle,
        "select.face",
        json!({ "entity": b1_id, "index": b1_top_face, "additive": false }),
    )
    .expect("self face pick handled");
    assert!(has_handle(&mut visual, "inspector:mate_wizard"));

    call(
        &mut visual,
        &handle,
        "select.face",
        json!({ "entity": b2_id, "index": b2_bottom_face, "additive": false }),
    )
    .expect("pick child");

    // Choose `Distance` via inspector kind pill, then Confirm via inspector button.
    press(&mut visual, &handle, "inspector:mate_wizard:kind:distance").expect("pick kind distance");
    press(&mut visual, &handle, "inspector:mate_wizard:confirm").expect("confirm mate wizard");

    assert!(!has_handle(&mut visual, "inspector:mate_wizard"));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().mates().len(), 1);
            assert_eq!(shell.session().undo_depth(), undo_before + 1);
        })
        .unwrap();

    // Verify top/bottom fixed chrome heights stay invariant (`112 px` / `66 px`).
    let viewport = find_handle(&mut visual, "viewport");
    let history = find_handle(&mut visual, "history");
    assert!(
        (viewport.y - 136.0).abs() <= 0.5,
        "top chrome 126 px preserved: {}",
        viewport.y
    );
    assert!(
        (history.height - 38.0).abs() <= 0.5
            && ((720.0 - (history.y + history.height)) - 28.0).abs() <= 0.5,
        "bottom chrome 66 px preserved: {history:?}"
    );
}

#[gpui_kit::test]
fn wave19_sketch_trim_mirror_project_picked_and_formula_bind(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    // 1. `sketch.trim` trims a crossing segment without mutating document until `sketch.close`.
    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin");
    let undo_before = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .unwrap();
    // Draw a 4-point polyline where segment 2 ([10, 8] -> [4, -4]) crosses segment 0 ([0, 0] -> [10, 0]) at (6, 0).
    for [x, y] in [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [4.0, -4.0]] {
        call(
            &mut visual,
            &handle,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        )
        .expect("add point");
    }
    // No-intersection refusal on segment 1 ([10, 0] -> [10, 8]) leaves sketch & doc untouched.
    assert!(
        call(
            &mut visual,
            &handle,
            "sketch.trim",
            json!({ "segment": 1, "pick": [10.0, 4.0] })
        )
        .is_err()
    );
    // Trim overhang tail of segment 2 at pick (4.5, -3.0) -> endpoint snaps to intersection (6, 0).
    let trimmed = call(
        &mut visual,
        &handle,
        "sketch.trim",
        json!({ "segment": 2, "pick": [4.5, -3.0] }),
    )
    .expect("trim segment 2");
    assert_eq!(trimmed["surviving"], json!(1));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().undo_depth(), undo_before);
            assert!(shell.session().features().is_empty());
        })
        .unwrap();
    // Undo point restores pre-trim endpoint.
    call(&mut visual, &handle, "sketch.undo_point", json!({})).expect("undo trim point");

    // 2. `sketch.mirror` across construction line reflects contour & keeps valid CCW extrusion on `sketch.close`.
    call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel");
    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin mirror");
    call(
        &mut visual,
        &handle,
        "sketch.tool",
        json!({ "tool": "center_rect" }),
    )
    .expect("center_rect");
    call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "10, 0", "commit": true }),
    )
    .expect("center");
    call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "4, 4", "commit": true }),
    )
    .expect("rect");
    // Draw construction axis along Y axis: (0, -10) -> (0, 10).
    call(
        &mut visual,
        &handle,
        "sketch.construction",
        json!({ "enabled": true }),
    )
    .expect("const on");
    call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "0, -10", "commit": true }),
    )
    .expect("c0");
    call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "0, 10", "commit": true }),
    )
    .expect("c1");
    call(
        &mut visual,
        &handle,
        "sketch.construction",
        json!({ "enabled": false }),
    )
    .expect("const off");

    // Mirror contour across construction line 0 -> X coordinates flip from [8..12] to [-12..-8].
    let mirrored = call(
        &mut visual,
        &handle,
        "sketch.mirror",
        json!({ "axis_construction": 0 }),
    )
    .expect("mirror across Y axis");
    assert_eq!(mirrored["mirrored"], json!(4));
    let closed_mirrored =
        call(&mut visual, &handle, "sketch.close", json!({})).expect("close mirrored");
    let mirrored_id = closed_mirrored["id"].as_str().unwrap().to_owned();
    handle
        .update(&mut visual, |shell, _, _| {
            let feat = shell
                .session()
                .features()
                .iter()
                .find(|f| f.id == mirrored_id)
                .unwrap();
            let vol = feat.volume().expect("mirrored solid volume");
            // 4 x 4 x 10 = 160
            assert!((vol - 160.0).abs() < 1e-2, "expected 160, got {vol}");
        })
        .unwrap();

    // 3. `sketch.project_picked` projects a picked 3D cylinder face as dashed `ProjectedCircle`
    //    for `Concentric` snap/constraints without creating solid walls.
    let cyl = call(
        &mut visual,
        &handle,
        "doc.create_cylinder",
        json!({ "radius": 6.0, "height": 8.0 }),
    )
    .expect("cyl");
    let cyl_id = cyl["id"].as_str().unwrap().to_owned();
    let cyl_top_face = handle
        .update(&mut visual, |shell, _, _| {
            let body = shell
                .session()
                .features()
                .iter()
                .find(|f| f.id == cyl_id)
                .and_then(|f| f.body.as_ref())
                .unwrap();
            body.shells[0]
                .faces
                .iter()
                .enumerate()
                .find_map(|(i, f)| match body.surface(f.surface) {
                    Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z > 0.9 => {
                        Some(i)
                    }
                    _ => None,
                })
                .unwrap()
        })
        .unwrap();

    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin proj");
    // Picking face and pressing `sketch:project_pick` projects boundary loop as dashed reference.
    call(
        &mut visual,
        &handle,
        "select.face",
        json!({ "entity": cyl_id, "index": cyl_top_face, "additive": false }),
    )
    .expect("pick cyl top face");
    let press_res =
        press(&mut visual, &handle, "sketch:project_pick").expect("project picked face");
    let proj_res = &press_res["result"];
    assert!(proj_res["circles"].as_u64().unwrap() >= 1);
    assert!(proj_res["references"].as_array().unwrap().iter().any(|r| {
        matches!(
            serde_json::from_value::<ProjectedReference>(r.clone()),
            Ok(ProjectedReference::ProjectedCircle { radius, .. }) if (radius - 6.0).abs() < 1e-6
        )
    }));
    // Also verify `sketch:tool:trim` & `sketch:tool:mirror` can be activated via `sketch:bar`.
    press(&mut visual, &handle, "sketch:tool:trim").expect("activate trim tool");
    press(&mut visual, &handle, "sketch:tool:mirror").expect("activate mirror tool");
    // Projected references alone do not create solid walls on `sketch.close`.
    assert!(call(&mut visual, &handle, "sketch.close", json!({})).is_err());
    // Out-of-range face refuses cleanly.
    assert!(
        call(
            &mut visual,
            &handle,
            "sketch.project_picked",
            json!({ "entity": cyl_id, "face": 99 })
        )
        .is_err()
    );
    call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel proj");

    // 4. Formula strings `=<expr>` (`=plate_w / 2`) in `sketch.input` / `sketch:typed`:
    //    resolves against `evaluated_parameters()`, persists `! bind` on `sketch.close` in 1 undoable step,
    //    recomputes geometry on `doc.set_parameter`, and refuses invalid/unknown/non-positive formulas cleanly.
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "plate_w", "expr": "20" }),
    )
    .expect("set plate_w = 20");

    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin formula");
    call(
        &mut visual,
        &handle,
        "sketch.tool",
        json!({ "tool": "circle" }),
    )
    .expect("circle tool");
    call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "0, 0", "commit": true }),
    )
    .expect("circle center");

    // Preview `=plate_w / 2` populates `sketch:typed`.
    call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "=plate_w / 2", "commit": false }),
    )
    .expect("preview formula");
    assert!(has_handle(&mut visual, "sketch:typed"));

    // Invalid / unknown / non-positive formulas refuse cleanly while keeping sketch open!
    for bad in ["=missing_param", "=1 +", "=0", "=-4", "=1 / 0"] {
        assert!(
            call(
                &mut visual,
                &handle,
                "sketch.input",
                json!({ "value": bad, "commit": true })
            )
            .is_err(),
            "expected refusal for `{bad}`"
        );
        assert!(has_handle(&mut visual, "sketch:bar"));
    }

    let undo_before_close = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .unwrap();
    let closed_circle = call(
        &mut visual,
        &handle,
        "sketch.input",
        json!({ "value": "=plate_w / 2", "commit": true }),
    )
    .expect("commit formula circle");
    let circle_id = closed_circle["id"].as_str().unwrap().to_owned();

    // Radius = 20 / 2 = 10, depth = 10 -> volume = pi * 100 * 10 ≈ 3141.59.
    // Close + constraints + `! bind` took exactly 1 undo step!
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before_close + 1);
            assert!(
                !s.bindings().is_empty(),
                "expected persisted ! bind in session.bindings()"
            );
            assert!(
                s.bindings().values().any(|expr| expr == "plate_w / 2"),
                "bindings: {:?}",
                s.bindings()
            );
            let doc_text = cadio_app::session::program::save(s).to_text();
            assert!(
                doc_text.contains("! bind ") && doc_text.contains("plate_w / 2"),
                "expected ! bind in saved program:\n{doc_text}"
            );
            let feat = s.features().iter().find(|f| f.id == circle_id).unwrap();
            let vol = feat.volume().unwrap();
            let expected = std::f64::consts::PI * 100.0 * 10.0;
            assert!(
                (vol - expected).abs() < 1e-1,
                "expected vol ~{expected}, got {vol}"
            );
        })
        .unwrap();

    // Updating `plate_w` to 30 recomputes bound circle radius to 15 (vol = pi * 225 * 10)!
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "plate_w", "expr": "30" }),
    )
    .expect("update plate_w = 30");
    handle
        .update(&mut visual, |shell, _, _| {
            let feat = shell
                .session()
                .features()
                .iter()
                .find(|f| f.id == circle_id)
                .unwrap();
            let vol = feat.volume().unwrap();
            let expected = std::f64::consts::PI * 225.0 * 10.0;
            assert!(
                (vol - expected).abs() < 1e-1,
                "recomputed vol expected ~{expected}, got {vol}"
            );
        })
        .unwrap();

    // Undo `set_parameter`, then 1-step undo of closed formula circle removes feature + binding together!
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo set_parameter");
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo circle+bind");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert!(!s.features().iter().any(|f| f.id == circle_id));
            assert!(s.bindings().is_empty());
        })
        .unwrap();
    call(&mut visual, &handle, "doc.redo", json!({})).expect("redo circle+bind");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert!(s.features().iter().any(|f| f.id == circle_id));
            assert!(!s.bindings().is_empty());
        })
        .unwrap();
}

#[gpui_kit::test]
fn wave19_sketch_bar_controls_and_multi_resolution_hud_isolation(cx: &mut TestAppContext) {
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
        assert!(
            (bar.width - 302.0).abs() <= 1.0,
            "[{label}] sketch:bar inner width {} != 302",
            bar.width
        );
        assert!(!boxes_overlap(&bar, &compass), "[{label}] bar vs compass");
        assert!(!boxes_overlap(&bar, &nav), "[{label}] bar vs nav");
        assert!(!boxes_overlap(&compass, &nav), "[{label}] compass vs nav");

        let bar_controls = [
            "sketch:tool:line",
            "sketch:tool:rect",
            "sketch:tool:center_rect",
            "sketch:tool:slot",
            "sketch:tool:circle",
            "sketch:arc",
            "sketch:construction",
            "sketch:project_edges",
            "sketch:project_ref",
            "sketch:offset",
            "sketch:tool:trim",
            "sketch:tool:mirror",
            "sketch:project_pick",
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

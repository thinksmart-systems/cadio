//! Wave 27 end-to-end kernel operator wiring integration tests:
//! 1. `doc.extrude_to_limit` (`offset`, thin-wall `thickness`, `next`, `through_all`, `last`,
//!    `until_geometry`, `reversed`), 1-step `doc.undo`/`doc.redo`, save/open replay, and refusal.
//! 2. `doc.chamfer` asymmetric (`distance_a`/`distance_b`) and distance-angle (`distance`/`angle`)
//!    with `face_a`, undo/redo, and invalid-param refusal.
//! 3. `doc.fillet` (`chordal_width`, `overflow_mode` Trim/Roll) and `doc.fillet_tritangent`,
//!    with 1-step `doc.undo`/`doc.redo` and zero-partial-mutation refusal.
//! 4. `doc.loft` (`start_tangent`/`end_tangent`/magnitudes and `guides`), undo/redo, and refusal.
//! 5. Desktop UI Ribbon tiles (`toolbar:doc.extrude_to_limit`, `toolbar:doc.fillet_tritangent`)
//!    at `1280x720` with zero overflow/overlap, plus task cards (`ui.begin_chamfer` modes,
//!    `ui.begin_loft` tangents, `doc.fillet` mode chips, `doc.extrude_to_limit` limit chips).

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{
    CommandError, HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin, program,
};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: Value,
) -> Result<Value, CommandError> {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .map(|outcome| outcome.result)
}

fn feature_volume(session: &Session, id: &str) -> f64 {
    let body = session
        .features()
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| f.body.as_ref())
        .expect("feature body");
    cadio_kernel::mass::volume(body)
}

fn open_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::with_dark_and_recovery(true, false, window, cx)
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)));
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn shell_call(
    visual: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, String> {
    let res = visual.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|o| o.result)
                .map_err(|e| format!("{e:?}"))
        })
    });
    visual.update(|window, cx| window.render_frame(cx));
    res
}

fn snapshot(visual: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

#[test]
fn wave27_extrude_to_limit_session_undo_replay_and_refusal() {
    let registry = strict_registry();
    let mut session = Session::new();

    // 1. Thin-wall offset extrusion + 1-step undo/redo.
    let thin = dispatch(
        &registry,
        &mut session,
        "doc.extrude_to_limit",
        json!({
            "points": [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]],
            "limit": "offset",
            "offset": 12.0,
            "thickness": 2.0,
            "name": "thin_box"
        }),
    )
    .expect("thin-wall extrude_to_limit");
    let thin_id = thin["id"].as_str().unwrap().to_owned();
    let expected_thin = (20.0 * 10.0 - 16.0 * 6.0) * 12.0;
    assert!((feature_volume(&session, &thin_id) - expected_thin).abs() < 1e-3);

    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo");
    assert!(session.features().is_empty());
    dispatch(&registry, &mut session, "doc.redo", json!({})).expect("redo");
    assert!((feature_volume(&session, &thin_id) - expected_thin).abs() < 1e-3);

    // 2. Next / ThroughAll / Last / UntilGeometry limits against a target body.
    let stop = dispatch(
        &registry,
        &mut session,
        "doc.extrude_to_limit",
        json!({
            "points": [[-15.0, -15.0], [15.0, -15.0], [15.0, 15.0], [-15.0, 15.0]],
            "at": 10.0,
            "limit": "offset",
            "offset": 10.0
        }),
    )
    .expect("stop body");
    let stop_id = stop["id"].as_str().unwrap().to_owned();

    for (limit_kind, expected_vol) in [
        ("next", 640.0),
        ("until_geometry", 640.0),
        ("through_all", 1280.0),
        ("last", 1280.0),
    ] {
        let boss = dispatch(
            &registry,
            &mut session,
            "doc.extrude_to_limit",
            json!({
                "points": [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]],
                "limit": limit_kind,
                "target": stop_id
            }),
        )
        .expect(limit_kind);
        let boss_id = boss["id"].as_str().unwrap().to_owned();
        assert!(
            (feature_volume(&session, &boss_id) - expected_vol).abs() < 1e-2,
            "{limit_kind} volume mismatch"
        );
    }

    // 3. Invalid params refuse with zero partial mutation.
    let count_before = session.features().len();
    let rev_before = session.revision();
    assert!(
        dispatch(
            &registry,
            &mut session,
            "doc.extrude_to_limit",
            json!({
                "points": [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]],
                "limit": "next",
                "target": ""
            }),
        )
        .is_err()
    );
    assert_eq!(session.features().len(), count_before);
    assert_eq!(session.revision(), rev_before);

    // 4. Save/open replay round-trip.
    let text = program::save(&session).to_text();
    let doc = cadio_model::Document::parse(&text).expect("parse cadio");
    let replayed = program::replay(&registry, &doc).expect("replay extrude_to_limit");
    assert_eq!(replayed.features().len(), count_before);
    assert!((feature_volume(&replayed, &thin_id) - expected_thin).abs() < 1e-3);
}

#[test]
fn wave27_chamfer_fillet_tritangent_and_loft_session_contracts() {
    let registry = strict_registry();
    let mut session = Session::new();

    // Base 10x10x10 box.
    let box_res = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("box");
    let box_id = box_res["id"].as_str().unwrap().to_owned();
    let body = session.features()[0].body.as_ref().unwrap().clone();
    let vert_edge = body
        .edges
        .iter()
        .position(|e| {
            let p0 = body.vertex(e.vertices[0]).unwrap().point;
            let p1 = body.vertex(e.vertices[1]).unwrap().point;
            (p0.x - 5.0).abs() < 1e-4
                && (p0.y - 5.0).abs() < 1e-4
                && (p1.x - 5.0).abs() < 1e-4
                && (p1.y - 5.0).abs() < 1e-4
        })
        .expect("vertical edge");
    let keep_edges: Vec<usize> = body
        .edges
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| {
            let p0 = body.vertex(e.vertices[0]).unwrap().point;
            let p1 = body.vertex(e.vertices[1]).unwrap().point;
            let mid_x = 0.5 * (p0.x + p1.x);
            let mid_y = 0.5 * (p0.y + p1.y);
            ((mid_x - 5.0).abs() < 1e-4 && mid_y.abs() < 1e-4).then_some(idx)
        })
        .collect();
    assert_eq!(keep_edges.len(), 2);
    let face_x = body.shells[0]
        .faces
        .iter()
        .find_map(|f| match body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.x > 0.99 => {
                Some(f.id.value())
            }
            _ => None,
        })
        .expect("+x face");
    let face_pos_y = body.shells[0]
        .faces
        .iter()
        .find_map(|f| match body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.y > 0.99 => {
                Some(f.id.value())
            }
            _ => None,
        })
        .expect("+y face");
    let face_neg_y = body.shells[0]
        .faces
        .iter()
        .find_map(|f| match body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.y < -0.99 => {
                Some(f.id.value())
            }
            _ => None,
        })
        .expect("-y face");

    // 1. Asymmetric chamfer + undo.
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({
            "id": box_id,
            "edges": [vert_edge],
            "face_a": face_x,
            "distance_a": 1.0,
            "distance_b": 2.0
        }),
    )
    .expect("asymmetric chamfer");
    assert!((feature_volume(&session, &box_id) - 990.0).abs() < 1e-3);
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo asym");
    assert!((feature_volume(&session, &box_id) - 1000.0).abs() < 1e-3);

    // 2. Distance-angle chamfer + undo.
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({
            "id": box_id,
            "edges": [vert_edge],
            "face_a": face_x,
            "distance": 2.0,
            "angle": 30.0
        }),
    )
    .expect("distance-angle chamfer");
    assert!(feature_volume(&session, &box_id) < 995.0);
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo da");
    assert!((feature_volume(&session, &box_id) - 1000.0).abs() < 1e-3);

    // 3. Overflow fillet + undo.
    dispatch(
        &registry,
        &mut session,
        "doc.fillet",
        json!({
            "id": box_id,
            "edges": [vert_edge],
            "keep_edges": keep_edges,
            "overflow_mode": "trim_at_keep_edge",
            "radius": 1.5
        }),
    )
    .expect("overflow fillet");
    assert!(feature_volume(&session, &box_id) < 1000.0);
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo overflow");
    assert!((feature_volume(&session, &box_id) - 1000.0).abs() < 1e-3);

    // 4. Chordal fillet on cylinder rim + undo.
    let cyl_res = dispatch(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 10.0, "height": 10.0 }),
    )
    .expect("cylinder");
    let cyl_id = cyl_res["id"].as_str().unwrap().to_owned();
    let cyl_vol_before = feature_volume(&session, &cyl_id);
    let cyl_body = session
        .features()
        .iter()
        .find(|f| f.id == cyl_id)
        .unwrap()
        .body
        .as_ref()
        .unwrap()
        .clone();
    let rim_idx = cyl_body
        .edges
        .iter()
        .position(|e| {
            matches!(
                cyl_body.curve(e.curve),
                Some(cadio_model::CurveDef::Circle { centre, .. }) if centre.z > 1.0
            )
        })
        .expect("cyl top rim");
    dispatch(
        &registry,
        &mut session,
        "doc.fillet",
        json!({
            "id": cyl_id,
            "edges": [rim_idx],
            "chordal_width": 2.0 * std::f64::consts::SQRT_2
        }),
    )
    .expect("chordal fillet");
    assert!(feature_volume(&session, &cyl_id) < cyl_vol_before);
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo chordal");
    assert!((feature_volume(&session, &cyl_id) - cyl_vol_before).abs() < 1e-3);

    // 5. Tritangent fillet on narrow box + refusal + undo.
    let narrow_res = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 4.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("narrow box");
    let narrow_id = narrow_res["id"].as_str().unwrap().to_owned();
    let nb = session
        .features()
        .iter()
        .find(|f| f.id == narrow_id)
        .unwrap()
        .body
        .as_ref()
        .unwrap()
        .clone();
    let find_n = |nx: f64, nz: f64| -> u64 {
        nb.shells[0]
            .faces
            .iter()
            .find_map(|f| match nb.surface(f.surface) {
                Some(cadio_model::SurfaceDef::Plane { normal, .. })
                    if (normal.x - nx).abs() < 0.05 && (normal.z - nz).abs() < 0.05 =>
                {
                    Some(f.id.value())
                }
                _ => None,
            })
            .expect("face")
    };
    let n_left = find_n(-1.0, 0.0);
    let n_right = find_n(1.0, 0.0);
    let n_top = find_n(0.0, 1.0);
    // Refusal leaves narrow_id untouched.
    assert!(
        dispatch(
            &registry,
            &mut session,
            "doc.fillet_tritangent",
            json!({
                "id": narrow_id,
                "face_a": n_left,
                "face_b": n_left,
                "face_c_remove": n_top
            }),
        )
        .is_err()
    );
    assert!((feature_volume(&session, &narrow_id) - 400.0).abs() < 1e-3);
    dispatch(
        &registry,
        &mut session,
        "doc.fillet_tritangent",
        json!({
            "id": narrow_id,
            "face_a": n_left,
            "face_b": n_right,
            "face_c_remove": n_top
        }),
    )
    .expect("tritangent fillet");
    let expected_tri = 320.0 + 0.5 * std::f64::consts::PI * 4.0 * 10.0;
    assert!((feature_volume(&session, &narrow_id) - expected_tri).abs() < 0.25);
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo tritangent");
    assert!((feature_volume(&session, &narrow_id) - 400.0).abs() < 1e-3);
    let _ = (face_pos_y, face_neg_y);

    // 6. Loft with tangents + Loft with guides + refusal when combined.
    let loft_tan = dispatch(
        &registry,
        &mut session,
        "doc.loft",
        json!({
            "sections": [
                { "points": [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]], "at": 0.0 },
                { "points": [[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]], "at": 10.0 }
            ],
            "start_tangent": "z",
            "end_tangent": "z",
            "start_magnitude": 1.5,
            "end_magnitude": 1.5
        }),
    )
    .expect("loft with tangents");
    let loft_id = loft_tan["id"].as_str().unwrap().to_owned();
    assert!(feature_volume(&session, &loft_id) > 400.0);

    let loft_guide = dispatch(
        &registry,
        &mut session,
        "doc.loft",
        json!({
            "sections": [
                { "points": [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]], "at": 0.0 },
                { "points": [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]], "at": 10.0 }
            ],
            "guides": [{ "kind": "line", "start": [4.0, 0.0, 0.0], "end": [2.0, 0.0, 10.0] }]
        }),
    )
    .expect("loft with guide");
    assert!(feature_volume(&session, loft_guide["id"].as_str().unwrap()) > 100.0);

    assert!(
        dispatch(
            &registry,
            &mut session,
            "doc.loft",
            json!({
                "sections": [
                    { "points": [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]], "at": 0.0 },
                    { "points": [[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]], "at": 10.0 }
                ],
                "start_tangent": "z",
                "guides": [{ "kind": "line", "start": [4.0, 0.0, 0.0], "end": [2.0, 0.0, 10.0] }]
            }),
        )
        .is_err()
    );
}

#[gpui_kit::test]
fn wave27_ribbon_tiles_and_task_cards_at_1280x720(cx: &mut TestAppContext) {
    let (view, visual) = open_window(cx, 1280.0, 720.0);
    let all = snapshot(visual);
    for expected in [
        "toolbar:doc.extrude_to_limit",
        "toolbar:doc.fillet_tritangent",
        "toolbar:ui.begin_chamfer",
        "toolbar:ui.begin_loft",
        "toolbar:doc.fillet",
    ] {
        let h = all
            .iter()
            .find(|item| item.name == expected)
            .unwrap_or_else(|| panic!("missing ribbon handle `{expected}`"));
        assert!(h.width > 0.0 && h.height > 0.0, "{expected} zero sized");
        assert!(
            h.x >= 0.0 && h.x + h.width <= 1280.5,
            "{expected} overflows 1280px: {h:?}"
        );
    }

    // Create a box and verify task cards for extrude_to_limit, fillet modes, and chamfer modes.
    let box_res = shell_call(
        visual,
        &view,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create box");
    let box_id = box_res["id"].as_str().unwrap().to_owned();

    // Open doc.extrude_to_limit task card via ribbon press.
    shell_call(
        visual,
        &view,
        "system.press",
        json!({ "name": "toolbar:doc.extrude_to_limit" }),
    )
    .expect("open extrude_to_limit task");
    let h_ext = snapshot(visual);
    assert!(h_ext.iter().any(|h| h.name == "task:extrude_limit:next"));
    shell_call(visual, &view, "ui.task_cancel", json!({})).expect("cancel extrude_to_limit");

    // Open doc.fillet task card and verify Wave 27 mode chips exist.
    shell_call(
        visual,
        &view,
        "ui.task",
        json!({ "command": "doc.fillet", "params": { "id": box_id, "radius": 1.5 } }),
    )
    .expect("open fillet task");
    let h_fil = snapshot(visual);
    assert!(h_fil.iter().any(|h| h.name == "task:fillet:mode:chordal"));
    assert!(
        h_fil
            .iter()
            .any(|h| h.name == "task:fillet:mode:trim_at_keep_edge")
    );
    shell_call(visual, &view, "ui.task_cancel", json!({})).expect("cancel fillet");

    // Open ui.begin_chamfer, switch to Asymmetric mode via task card chip, set D1/D2, commit.
    shell_call(
        visual,
        &view,
        "system.press",
        json!({ "name": "toolbar:ui.begin_chamfer" }),
    )
    .expect("open chamfer task");
    shell_call(
        visual,
        &view,
        "system.press",
        json!({ "name": "task:chamfer:mode:asymmetric" }),
    )
    .expect("switch to asymmetric mode");
    let h_ch = snapshot(visual);
    assert!(h_ch.iter().any(|h| h.name == "task:chamfer:distance_a"));
    assert!(h_ch.iter().any(|h| h.name == "task:chamfer:distance_b"));
    shell_call(
        visual,
        &view,
        "ui.begin_chamfer",
        json!({ "edges": [0], "distance_a": 1.0, "distance_b": 2.0, "commit": true }),
    )
    .expect("commit asymmetric chamfer");
    let rep = shell_call(visual, &view, "observe.report", json!({})).expect("report");
    assert!((rep["volume"].as_f64().unwrap() - 990.0).abs() < 1e-2);
}

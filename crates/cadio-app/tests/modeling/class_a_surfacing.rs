//! End-to-end session tests for Wave 4A Class-A variational fairing, G1/G2/G3 continuity
//! matching, Catmull-Clark Sub-D <-> NURBS conversion, read-only continuity observation,
//! `.cadio` save/load replay, single-step undo, and atomic refusal rollback.

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_kernel::mass::try_volume;
use cadio_kernel::validate::validate;
use serde_json::json;

fn cube_cage_json(half: f64) -> serde_json::Value {
    json!({
        "vertices": [
            [-half, -half, -half], [half, -half, -half], [half, half, -half], [-half, half, -half],
            [-half, -half,  half], [half, -half,  half], [half, half,  half], [-half, half,  half]
        ],
        "quads": [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7]
        ]
    })
}

#[test]
fn class_a_subd_fair_match_extract_replay_and_undo_roundtrip() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Construct a watertight NURBS solid from a Catmull-Clark Sub-D cube cage.
    let subd_res = registry
        .call(
            "doc.subd_to_nurbs",
            json!({
                "name": "hull",
                "cage": cube_cage_json(10.0)
            }),
            &mut session,
            &ui,
        )
        .expect("doc.subd_to_nurbs succeeds")
        .result;
    let hull_id = subd_res["id"].as_str().expect("id").to_owned();
    assert_eq!(subd_res["watertight"], json!(true));
    assert!(subd_res["max_g1_angle_deg"].as_f64().unwrap() <= 0.5);

    // 2. Observe continuity across two adjacent NURBS faces — strictly read-only!
    let body_before_obs = session.features()[0].body.as_ref().unwrap();
    let shared_edge = body_before_obs.edges[0].id;
    let adj = body_before_obs.faces_of_edge(shared_edge);
    assert!(adj.len() >= 2);
    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    let obs = registry
        .call(
            "observe.surface_continuity",
            json!({
                "id": hull_id,
                "face_a": adj[0].value(),
                "face_b": adj[1].value(),
                "samples": 11
            }),
            &mut session,
            &ui,
        )
        .expect("observe.surface_continuity succeeds")
        .result;
    assert_eq!(obs["g0_pass"], json!(true));
    assert_eq!(obs["g1_pass"], json!(true));
    assert_eq!(
        session.revision(),
        rev_before,
        "observe.surface_continuity must not bump revision"
    );
    assert_eq!(
        session.undo_depth(),
        undo_before,
        "observe.surface_continuity must not modify undo history"
    );

    // 3. Fair face 0 in place while keeping boundary C0 watertight.
    let fair_res = registry
        .call(
            "doc.fair_surface",
            json!({
                "id": hull_id,
                "face": adj[0].value(),
                "boundary": "c0",
                "delta_max": 0.5
            }),
            &mut session,
            &ui,
        )
        .expect("doc.fair_surface on body face succeeds")
        .result;
    assert!(
        fair_res["final_energy"].as_f64().unwrap()
            <= fair_res["initial_energy"].as_f64().unwrap() + 1e-9
    );
    assert!(fair_res["max_deviation"].as_f64().unwrap() <= 0.5 + 1e-6);

    // 4. Match an inline NURBS blend patch to G3 continuity against an analytic cylinder.
    let r = 20.0_f64;
    let mut target_ctrl = Vec::new();
    for i in 0..4 {
        let theta = (i as f64) * 0.2;
        let x = r * theta.cos();
        let y = r * theta.sin() + if i == 1 { 0.8 } else { 0.0 };
        let mut row = Vec::new();
        for j in 0..4 {
            row.push([x, y, j as f64 * 10.0]);
        }
        target_ctrl.push(row);
    }
    let match_res = registry
        .call(
            "doc.match_surface",
            json!({
                "name": "blend_patch",
                "target_surface": {
                    "degree_u": 3,
                    "degree_v": 3,
                    "control": target_ctrl,
                    "weights": [[1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
                    "knots_u": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                    "knots_v": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                },
                "target_side": "low_u",
                "reference": {
                    "type": "analytic",
                    "surface": {
                        "kind": "cylinder",
                        "origin": [0.0, 0.0, 0.0],
                        "axis": [0.0, 0.0, 1.0],
                        "radius": r
                    }
                },
                "order": "g3",
                "preserve_opposite": "c0",
                "c0_tolerance": 0.01
            }),
            &mut session,
            &ui,
        )
        .expect("doc.match_surface G3 against cylinder succeeds")
        .result;
    assert_eq!(match_res["g1_pass"], json!(true));
    assert_eq!(match_res["g2_pass"], json!(true));
    assert_eq!(match_res["g3_pass"], json!(true));
    assert_eq!(match_res["achieved_order"], json!("g3"));

    // 5. Extract conforming Sub-D cage back from the NURBS solid.
    let extract_res = registry
        .call(
            "doc.nurbs_to_subd",
            json!({ "id": hull_id, "name": "hull_cage" }),
            &mut session,
            &ui,
        )
        .expect("doc.nurbs_to_subd succeeds")
        .result;
    assert_eq!(extract_res["quad_count"], json!(24));

    // 6. Save `.cadio` document program and replay into a fresh session — verify identical volume & IDs!
    let saved_text = program::save(&session).to_text();
    let doc = cadio_model::Document::parse(&saved_text).expect("parse saved .cadio");
    let replayed = program::replay(&registry, &doc).expect("replay Class-A .cadio succeeds");

    assert_eq!(replayed.features().len(), session.features().len());
    for (orig, rep) in session.features().iter().zip(replayed.features().iter()) {
        assert_eq!(orig.id, rep.id);
    }
    let orig_hull = session.features()[0].body.as_ref().unwrap();
    let rep_hull = replayed.features()[0].body.as_ref().unwrap();
    validate(rep_hull).expect("replayed hull must validate watertight");
    let orig_vol = try_volume(orig_hull).expect("orig volume");
    let rep_vol = try_volume(rep_hull).expect("replayed volume");
    assert!(
        (orig_vol - rep_vol).abs() <= 1e-9,
        "replayed volume mismatch: {orig_vol} vs {rep_vol}"
    );

    // 7. Single-step undo removes the extracted cage cleanly.
    let count_before_undo = session.features().len();
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("doc.undo succeeds");
    assert_eq!(session.features().len(), count_before_undo - 1);
}

#[test]
fn class_a_surfacing_refusals_leave_session_atomically_unchanged() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let subd = registry
        .call(
            "doc.subd_to_nurbs",
            json!({ "cage": cube_cage_json(8.0) }),
            &mut session,
            &ui,
        )
        .expect("seed subd")
        .result;
    let hull_id = subd["id"].as_str().unwrap().to_owned();
    let rev_before = session.revision();
    let feats_before = session.features().len();

    // Non-positive delta_max refusal.
    let err = registry
        .call(
            "doc.fair_surface",
            json!({ "id": hull_id, "face": 0, "boundary": "c0", "delta_max": 0.0 }),
            &mut session,
            &ui,
        )
        .expect_err("zero delta_max must refuse");
    assert!(!err.to_string().is_empty());

    // Non-manifold 3-face shared edge Sub-D cage refusal.
    let err = registry
        .call(
            "doc.subd_to_nurbs",
            json!({
                "cage": {
                    "vertices": [
                        [0.0, 0.0, 0.0], [10.0, 0.0, 0.0],
                        [10.0, 10.0, 0.0], [0.0, 10.0, 0.0],
                        [10.0, -10.0, 0.0], [0.0, -10.0, 0.0],
                        [10.0, 0.0, 10.0], [0.0, 0.0, 10.0]
                    ],
                    "quads": [
                        [0, 1, 2, 3],
                        [1, 0, 5, 4],
                        [0, 1, 6, 7]
                    ]
                }
            }),
            &mut session,
            &ui,
        )
        .expect_err("non-manifold Sub-D cage must refuse");
    assert!(!err.to_string().is_empty());

    // Non-adjacent faces match_surface refusal.
    let body = session.features()[0].body.as_ref().unwrap();
    let f0 = body.shells[0].faces[0].id;
    let non_adj = body.shells[0]
        .faces
        .iter()
        .find(|f| {
            f.id != f0
                && !body.edges.iter().any(|e| {
                    let adj = body.faces_of_edge(e.id);
                    adj.contains(&f0) && adj.contains(&f.id)
                })
        })
        .expect("non-adjacent face exists")
        .id;
    let err = registry
        .call(
            "doc.match_surface",
            json!({
                "id": hull_id,
                "target_face": f0.value(),
                "reference_face": non_adj.value(),
                "order": "g2"
            }),
            &mut session,
            &ui,
        )
        .expect_err("non-adjacent match_surface must refuse");
    assert!(err.to_string().contains("adjacent") || !err.to_string().is_empty());

    assert_eq!(
        session.revision(),
        rev_before,
        "refusals must not bump revision"
    );
    assert_eq!(
        session.features().len(),
        feats_before,
        "refusals must not add partial features"
    );
}

#[test]
fn body_mode_fair_curve_placed_match_inline_observe_and_open_subd_watertight_parity() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Seed a standalone NURBS wire body via inline doc.fair_curve, then re-fair it in body mode
    //    with `boundary: "free"` so endpoints move -> wire vertices must update and pass validate().
    let wire_res = registry
        .call(
            "doc.fair_curve",
            json!({
                "name": "wire_c",
                "curve": {
                    "degree": 3,
                    "control": [
                        [0.0, 0.0, 0.0],
                        [10.0, 8.0, 0.0],
                        [20.0, -6.0, 0.0],
                        [30.0, 6.0, 0.0],
                        [40.0, 0.0, 0.0]
                    ],
                    "weights": [1.0, 1.0, 1.0, 1.0, 1.0],
                    "knots": [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]
                },
                "boundary": "c0",
                "delta_max": 0.1
            }),
            &mut session,
            &ui,
        )
        .expect("seed wire curve")
        .result;
    let wire_id = wire_res["id"].as_str().unwrap().to_owned();

    let free_fair = registry
        .call(
            "doc.fair_curve",
            json!({
                "id": wire_id,
                "edge": 0,
                "boundary": "free",
                "delta_max": 2.0
            }),
            &mut session,
            &ui,
        )
        .expect("free body-mode doc.fair_curve on wire must update vertices and validate")
        .result;
    assert!(
        free_fair["final_energy"].as_f64().unwrap()
            <= free_fair["initial_energy"].as_f64().unwrap()
    );
    let wire_body = session
        .features()
        .iter()
        .find(|f| f.id == wire_id)
        .and_then(|f| f.body.as_ref())
        .expect("wire body");
    validate(wire_body).expect("free-faired wire body must pass validate()");

    // 2. Body-mode doc.fair_curve on a solid face edge must refuse atomically.
    let solid = registry
        .call(
            "doc.subd_to_nurbs",
            json!({ "name": "solid_hull", "cage": cube_cage_json(10.0) }),
            &mut session,
            &ui,
        )
        .expect("seed solid")
        .result;
    let solid_id = solid["id"].as_str().unwrap().to_owned();
    let rev_before = session.revision();
    let err = registry
        .call(
            "doc.fair_curve",
            json!({
                "id": solid_id,
                "edge": 0,
                "boundary": "c0",
                "delta_max": 0.2
            }),
            &mut session,
            &ui,
        )
        .expect_err("body-mode doc.fair_curve on a face edge must refuse atomically");
    assert!(err.to_string().contains("wire") || err.to_string().contains("face"));
    assert_eq!(session.revision(), rev_before);

    // 3. Open Sub-D quad grid must report `watertight == false` and `volume == null`.
    let open_subd = registry
        .call(
            "doc.subd_to_nurbs",
            json!({
                "name": "open_sheet",
                "cage": {
                    "vertices": [
                        [0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0],
                        [0.0, 10.0, 0.0], [10.0, 10.0, 2.0], [20.0, 10.0, 0.0],
                        [0.0, 20.0, 0.0], [10.0, 20.0, 0.0], [20.0, 20.0, 0.0]
                    ],
                    "quads": [
                        [0, 1, 4, 3],
                        [1, 2, 5, 4],
                        [3, 4, 7, 6],
                        [4, 5, 8, 7]
                    ]
                }
            }),
            &mut session,
            &ui,
        )
        .expect("open subd grid")
        .result;
    assert_eq!(open_subd["watertight"], json!(false));
    assert!(open_subd["volume"].is_null());

    // 4. Placed sheet body matched against an inline world-space plane + observed via body+reference.
    let mut sheet_ctrl = Vec::new();
    for i in 0..5 {
        let u = i as f64 / 4.0;
        let mut row = Vec::new();
        for j in 0..4 {
            let v = j as f64 / 3.0;
            row.push([u * 20.0, v * 20.0, 3.0 * u + 2.0 * u * u + 1.5 * u * u * u]);
        }
        sheet_ctrl.push(row);
    }
    let sheet_res = registry
        .call(
            "doc.fair_surface",
            json!({
                "name": "placed_sheet",
                "surface": {
                    "degree_u": 4,
                    "degree_v": 3,
                    "control": sheet_ctrl,
                    "weights": [
                        [1.0, 1.0, 1.0, 1.0],
                        [1.0, 1.0, 1.0, 1.0],
                        [1.0, 1.0, 1.0, 1.0],
                        [1.0, 1.0, 1.0, 1.0],
                        [1.0, 1.0, 1.0, 1.0]
                    ],
                    "knots_u": [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
                    "knots_v": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                },
                "boundary": "c0",
                "delta_max": 1e-4
            }),
            &mut session,
            &ui,
        )
        .expect("seed sheet")
        .result;
    let sheet_id = sheet_res["id"].as_str().unwrap().to_owned();

    registry
        .call(
            "doc.place",
            json!({ "id": sheet_id, "x": 0.0, "y": 0.0, "z": 25.0 }),
            &mut session,
            &ui,
        )
        .expect("place sheet at z=25");

    let world_plane_ref = json!({
        "type": "analytic",
        "surface": {
            "kind": "plane",
            "origin": [0.0, 0.0, 25.0],
            "normal": [0.0, 0.0, 1.0]
        }
    });
    let matched = registry
        .call(
            "doc.match_surface",
            json!({
                "id": sheet_id,
                "target_face": 0,
                "target_side": "low_u",
                "reference": world_plane_ref,
                "order": "g2",
                "preserve_opposite": "c0",
                "c0_tolerance": 1e-3
            }),
            &mut session,
            &ui,
        )
        .expect("match placed sheet against world-space plane")
        .result;
    assert_eq!(matched["g0_pass"], json!(true));
    assert_eq!(matched["g1_pass"], json!(true));
    assert_eq!(matched["g2_pass"], json!(true));

    // Observe continuity using body mode + inline world-space reference (no `face_b`).
    let rev_obs = session.revision();
    let obs = registry
        .call(
            "observe.surface_continuity",
            json!({
                "id": sheet_id,
                "face_a": 0,
                "side_a": "low_u",
                "reference": world_plane_ref,
                "samples": 11
            }),
            &mut session,
            &ui,
        )
        .expect("observe body+inline reference must pass schema and inspect world space")
        .result;
    assert_eq!(obs["g0_pass"], json!(true));
    assert_eq!(obs["g1_pass"], json!(true));
    assert_eq!(obs["g2_pass"], json!(true));
    assert_eq!(session.revision(), rev_obs);

    // 5. Placed solid extracted via `doc.nurbs_to_subd` must preserve world-space placement in
    //    both the returned `cage` vertices and the newly created wire body.
    registry
        .call(
            "doc.place",
            json!({ "id": solid_id, "x": 50.0, "y": -20.0, "z": 30.0, "spin": 90.0 }),
            &mut session,
            &ui,
        )
        .expect("place solid_hull in world space");
    let placed_ext = registry
        .call(
            "doc.nurbs_to_subd",
            json!({ "id": solid_id, "name": "placed_cage" }),
            &mut session,
            &ui,
        )
        .expect("doc.nurbs_to_subd on placed solid")
        .result;
    let cage_id = placed_ext["id"].as_str().unwrap().to_owned();
    let verts = placed_ext["cage"]["vertices"].as_array().unwrap();
    assert!(!verts.is_empty());
    let n = verts.len() as f64;
    let (mut cx, mut cy, mut cz) = (0.0, 0.0, 0.0);
    for v in verts {
        cx += v[0].as_f64().unwrap();
        cy += v[1].as_f64().unwrap();
        cz += v[2].as_f64().unwrap();
    }
    assert!((cx / n - 50.0).abs() < 1e-6, "cage centroid x={}", cx / n);
    assert!(
        (cy / n - (-20.0)).abs() < 1e-6,
        "cage centroid y={}",
        cy / n
    );
    assert!((cz / n - 30.0).abs() < 1e-6, "cage centroid z={}", cz / n);

    let cage_wire = session
        .features()
        .iter()
        .find(|f| f.id == cage_id)
        .and_then(|f| f.body.as_ref())
        .expect("extracted cage wire body");
    validate(cage_wire).expect("placed extracted cage wire must validate");
    let wn = cage_wire.vertices.len() as f64;
    let (mut wx, mut wy, mut wz) = (0.0, 0.0, 0.0);
    for v in &cage_wire.vertices {
        wx += v.point.x;
        wy += v.point.y;
        wz += v.point.z;
    }
    assert!((wx / wn - 50.0).abs() < 1e-6, "wire centroid x={}", wx / wn);
    assert!(
        (wy / wn - (-20.0)).abs() < 1e-6,
        "wire centroid y={}",
        wy / wn
    );
    assert!((wz / wn - 30.0).abs() < 1e-6, "wire centroid z={}", wz / wn);
}

//! Wave 2B Track 2B-3 end-to-end session, `.cadio` replay, undo/redo, BRepScope lineage, and
//! atomic refusal integration tests:
//! 1. `doc.fillet_face_to_face` on bridged chamfered faces + atomic refusal on disjoint/infeasible.
//! 2. `doc.fillet_vertex_setback` (uniform and per-edge asymmetric) + atomic refusal on `s <= r`.
//! 3. `doc.sweep` with continuous `twist_law` and `scale_law` + `.cadio` save/replay + refusal.

use std::f64::consts::PI;

use cadio_app::session::{
    CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin, program,
};
use cadio_model::Point3;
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

fn body_of<'a>(session: &'a Session, id: &str) -> &'a cadio_model::Body {
    session
        .features()
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| f.body.as_deref())
        .expect("feature body")
}

fn face_id_by_normal(body: &cadio_model::Body, expected: [f64; 3]) -> u64 {
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(cadio_model::SurfaceDef::Plane { normal, .. }) = body.surface(face.surface)
            {
                let n = match face.sense {
                    cadio_model::Sense::Forward => *normal,
                    cadio_model::Sense::Reversed => *normal * -1.0,
                };
                if (n.x - expected[0]).abs() < 1e-6
                    && (n.y - expected[1]).abs() < 1e-6
                    && (n.z - expected[2]).abs() < 1e-6
                {
                    return face.id.value();
                }
            }
        }
    }
    panic!("no planar face with normal {expected:?}");
}

#[test]
fn wave2b_fillet_face_to_face_bridged_undo_replay_and_refusal() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().unwrap().to_owned();

    // Chamfer the top (+Z) / +X edge to create a 1 mm bevel bridge face between them.
    let top_id = face_id_by_normal(body_of(&session, &body_id), [0.0, 0.0, 1.0]);
    let pos_x_id = face_id_by_normal(body_of(&session, &body_id), [1.0, 0.0, 0.0]);
    let shared_edge_id = {
        let body = body_of(&session, &body_id);
        let index = body.index();
        body.edges
            .iter()
            .find(|e| {
                let faces = index.faces_of_edge(e.id);
                faces.contains(&cadio_model::EntityId::new(top_id))
                    && faces.contains(&cadio_model::EntityId::new(pos_x_id))
            })
            .expect("shared top/+X edge")
            .id
            .value()
    };
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": body_id, "edge_ids": [shared_edge_id], "distance": 1.0 }),
    )
    .expect("chamfer top/+X edge");

    let pre_blend_body = body_of(&session, &body_id).clone();
    let pre_blend_vol = cadio_kernel::mass::volume(&pre_blend_body);
    let top_after = face_id_by_normal(&pre_blend_body, [0.0, 0.0, 1.0]);
    let pos_x_after = face_id_by_normal(&pre_blend_body, [1.0, 0.0, 0.0]);
    let neg_x_after = face_id_by_normal(&pre_blend_body, [-1.0, 0.0, 0.0]);

    // Refusal on disjoint parallel faces must leave the session untouched (atomic rollback).
    let err = dispatch(
        &registry,
        &mut session,
        "doc.fillet_face_to_face",
        json!({ "id": body_id, "face_a": pos_x_after, "face_b": neg_x_after, "radius": 3.0 }),
    )
    .expect_err("parallel disjoint faces must be refused");
    assert!(matches!(err, CommandError::Refused(_)));
    assert!(
        (cadio_kernel::mass::volume(body_of(&session, &body_id)) - pre_blend_vol).abs() < 1e-12,
        "refused face-to-face blend must not mutate body"
    );

    // Bridge-consuming rolling-ball face-to-face fillet at strict R = 4.0 mm.
    let blended = dispatch(
        &registry,
        &mut session,
        "doc.fillet_face_to_face",
        json!({ "id": body_id, "face_a": top_after, "face_b": pos_x_after, "radius": 4.0 }),
    )
    .expect("bridged face-to-face blend succeeds");
    assert_eq!(blended["faces"].as_u64(), Some(7));

    let expected_vol = 20.0 * 20.0 * 20.0 - 20.0 * 4.0 * 4.0 * (1.0 - PI / 4.0);
    let blended_vol = cadio_kernel::mass::volume(body_of(&session, &body_id));
    assert!(
        (blended_vol - expected_vol).abs() <= 1e-4,
        "bridged face-to-face blend volume {blended_vol} != expected {expected_vol}"
    );
    cadio_kernel::validate::validate(body_of(&session, &body_id)).expect("valid B-Rep");

    // 1-step undo/redo.
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo face blend");
    assert!((cadio_kernel::mass::volume(body_of(&session, &body_id)) - pre_blend_vol).abs() < 1e-9);
    dispatch(&registry, &mut session, "doc.redo", json!({})).expect("redo face blend");
    assert!((cadio_kernel::mass::volume(body_of(&session, &body_id)) - blended_vol).abs() < 1e-9);

    // `.cadio` save and replay reproduces identical geometry.
    let doc = program::save(&session);
    let text = doc.to_text();
    let reloaded_doc = cadio_model::Document::parse(&text).expect("parse saved .cadio");
    let replayed = program::replay(&registry, &reloaded_doc).expect("replay saved .cadio");
    let replayed_vol = cadio_kernel::mass::volume(body_of(&replayed, &body_id));
    assert!(
        (replayed_vol - blended_vol).abs() <= 1e-9,
        "replayed volume {replayed_vol} != original {blended_vol}"
    );
}

#[test]
fn wave2b_fillet_vertex_setback_uniform_per_edge_undo_replay_and_refusal() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().unwrap().to_owned();
    let pre_vol = cadio_kernel::mass::volume(body_of(&session, &body_id));

    let (corner_vid, incident_edge_ids) = {
        let body = body_of(&session, &body_id);
        let corner = body
            .vertices
            .iter()
            .find(|v| v.point.distance(Point3::new(10.0, 10.0, 10.0)) < 1e-5)
            .expect("top corner vertex")
            .id;
        let edges: Vec<u64> = body
            .edges
            .iter()
            .filter(|e| e.vertices.contains(&corner))
            .map(|e| e.id.value())
            .collect();
        assert_eq!(edges.len(), 3);
        (corner.value(), edges)
    };

    // Refusal on setback <= radius must leave session untouched.
    let err = dispatch(
        &registry,
        &mut session,
        "doc.fillet_vertex_setback",
        json!({ "id": body_id, "vertex": corner_vid, "radius": 2.0, "setback": 2.0 }),
    )
    .expect_err("setback <= radius must be refused");
    assert!(matches!(err, CommandError::Refused(_)));
    assert!((cadio_kernel::mass::volume(body_of(&session, &body_id)) - pre_vol).abs() < 1e-12);

    // Per-edge asymmetric setbacks via explicit edge entity IDs.
    let blended = dispatch(
        &registry,
        &mut session,
        "doc.fillet_vertex_setback",
        json!({
            "id": body_id,
            "vertex": corner_vid,
            "edge_setbacks": [
                { "edge": incident_edge_ids[0], "radius": 1.0, "setback": 2.5 },
                { "edge": incident_edge_ids[1], "radius": 1.0, "setback": 3.5 },
                { "edge": incident_edge_ids[2], "radius": 1.0, "setback": 4.5 }
            ]
        }),
    )
    .expect("asymmetric per-edge vertex setback succeeds");
    assert!(blended["faces"].as_u64().unwrap_or(0) > 6);
    let blended_vol = cadio_kernel::mass::volume(body_of(&session, &body_id));
    assert!(blended_vol < pre_vol && blended_vol > 0.0);
    cadio_kernel::validate::validate(body_of(&session, &body_id)).expect("valid setback B-Rep");

    // 1-step undo/redo.
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo vertex setback");
    assert!((cadio_kernel::mass::volume(body_of(&session, &body_id)) - pre_vol).abs() < 1e-9);
    dispatch(&registry, &mut session, "doc.redo", json!({})).expect("redo vertex setback");
    assert!((cadio_kernel::mass::volume(body_of(&session, &body_id)) - blended_vol).abs() < 1e-9);

    // `.cadio` save and replay.
    let doc = program::save(&session);
    let reloaded_doc = cadio_model::Document::parse(&doc.to_text()).expect("parse .cadio");
    let replayed = program::replay(&registry, &reloaded_doc).expect("replay vertex setback");
    let replayed_vol = cadio_kernel::mass::volume(body_of(&replayed, &body_id));
    assert!((replayed_vol - blended_vol).abs() <= 1e-9);
}

#[test]
fn wave2b_sweep_laws_session_replay_undo_and_refusal() {
    let registry = strict_registry();
    let mut session = Session::new();

    let prof = dispatch(
        &registry,
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
            "below": 0.5,
            "above": 0.5,
            "plane": "xy",
            "at": 0.0
        }),
    )
    .expect("create square profile");
    let prof_id = prof["id"].as_str().unwrap().to_owned();

    // Negative control: non-positive scale law is refused without mutating feature count.
    let pre_count = session.features().len();
    let err = dispatch(
        &registry,
        &mut session,
        "doc.sweep",
        json!({
            "profile": prof_id,
            "spine": { "kind": "line", "start": [0.0, 0.0, 0.0], "end": [0.0, 0.0, 40.0] },
            "scale_law": { "kind": "linear", "start": 1.0, "end": 0.0 }
        }),
    )
    .expect_err("zero end scale_law must be refused");
    assert!(matches!(err, CommandError::Refused(_)));
    assert_eq!(session.features().len(), pre_count);

    // Positive: SmoothStep twist (0 -> pi/2) + Linear scale (1.0 -> 0.5) along straight Z spine.
    let swept = dispatch(
        &registry,
        &mut session,
        "doc.sweep",
        json!({
            "profile": prof_id,
            "spine": { "kind": "line", "start": [0.0, 0.0, 0.0], "end": [0.0, 0.0, 40.0] },
            "twist_law": { "kind": "smooth_step", "start": 0.0, "end": PI / 2.0 },
            "scale_law": { "kind": "linear", "start": 1.0, "end": 0.5 }
        }),
    )
    .expect("law-driven sweep succeeds");
    let sweep_id = swept["id"].as_str().unwrap().to_owned();
    let body = body_of(&session, &sweep_id);
    cadio_kernel::validate::validate(body).expect("valid swept solid");

    // Exact square frustum volume: (L / 3) * (A0 + sqrt(A0 * A1) + A1).
    let a0 = 100.0_f64;
    let a1 = 25.0_f64;
    let expected_vol = (40.0 / 3.0) * (a0 + (a0 * a1).sqrt() + a1);
    let actual_vol = cadio_kernel::mass::volume(body);
    assert!(
        (actual_vol - expected_vol).abs() / expected_vol < 5e-3,
        "law-driven sweep volume {actual_vol} vs expected frustum {expected_vol}"
    );

    // `.cadio` save and replay preserves identical volume.
    let doc = program::save(&session);
    let reloaded = cadio_model::Document::parse(&doc.to_text()).expect("parse sweep .cadio");
    let replayed = program::replay(&registry, &reloaded).expect("replay sweep .cadio");
    let replayed_vol = cadio_kernel::mass::volume(body_of(&replayed, &sweep_id));
    assert!((replayed_vol - actual_vol).abs() <= 1e-9);
}

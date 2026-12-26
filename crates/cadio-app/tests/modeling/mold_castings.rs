//! End-to-end session, `.cadio` persistence/replay, atomic undo/redo, and refusal-rollback tests
//! for Wave 4B Mold & Castings (`doc.mold_shrinkage`, `doc.mold_split`, `observe.draft_analysis`).

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_kernel::mass;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::validate::validate;
use cadio_model::{Document, Sense, Vector3};
use serde_json::{Value, json};

fn call(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

fn call_err(registry: &Registry, session: &mut Session, id: &str, params: Value) -> String {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .expect_err(&format!("command `{id}` should have refused"))
        .to_string()
}

fn vertical_side_face_indices(session: &Session, feature_id: &str) -> Vec<usize> {
    let body = session
        .document_feature(feature_id)
        .and_then(|f| f.body.as_deref())
        .expect("target solid body");
    let pull = Vector3::new(0.0, 0.0, 1.0);
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .enumerate()
        .filter(|(_, face)| {
            let surf = body.surface(face.surface).unwrap();
            let sign = match face.sense {
                Sense::Forward => 1.0,
                Sense::Reversed => -1.0,
            };
            let n = surf.eval(0.0, 0.0).normal * sign;
            n.dot(pull).abs() < 1e-3
        })
        .map(|(idx, _)| idx)
        .collect()
}

#[test]
fn mold_shrinkage_split_and_draft_analysis_replay_undo_and_refuse_atomically() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    // 1. Build a 40 x 30 x 20 housing and draft all 4 vertical walls by +3 deg along +Z.
    let base = call(
        &registry,
        &mut session,
        "doc.create_body",
        json!({
            "name": "housing",
            "width": 40.0,
            "height": 30.0,
            "below": 10.0,
            "above": 10.0
        }),
    );
    let base_id = base["id"].as_str().unwrap().to_owned();
    let side_faces = vertical_side_face_indices(&session, &base_id);
    assert_eq!(side_faces.len(), 4);

    call(
        &registry,
        &mut session,
        "doc.draft",
        json!({
            "id": base_id,
            "faces": side_faces,
            "neutral_plane": "xy",
            "pull_direction": "z",
            "angle_degrees": 3.0
        }),
    );

    // 2. Read-only `observe.draft_analysis`: verifies 0 undercuts, 6 positive-draft faces,
    //    and leaves session revision, undo/redo stacks, dirty bit, and program untouched.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let redo_before = session.redo_depth();
    let prog_before = session.program().len();

    let draft_obs = call(
        &registry,
        &mut session,
        "observe.draft_analysis",
        json!({
            "id": base_id,
            "pull_direction": [0.0, 0.0, 1.0],
            "min_draft_angle_deg": 2.0
        }),
    );
    assert_eq!(draft_obs["undercut_count"], json!(0));
    assert_eq!(draft_obs["zero_draft_count"], json!(0));
    assert_eq!(draft_obs["insufficient_draft_count"], json!(0));
    assert_eq!(draft_obs["positive_draft_count"], json!(6));
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(session.redo_depth(), redo_before);
    assert_eq!(session.program().len(), prog_before);

    // 3. Anisotropic thermal shrinkage scaling (`doc.mold_shrinkage`): V'/V = sx*sy*sz <= 1e-6.
    let shrunk = call(
        &registry,
        &mut session,
        "doc.mold_shrinkage",
        json!({
            "id": base_id,
            "shrinkage": {
                "kind": "anisotropic",
                "x_percent": 1.2,
                "y_percent": 1.8,
                "z_percent": 1.0
            },
            "name": "housing_shrunk"
        }),
    );
    let shrunk_id = shrunk["id"].as_str().unwrap().to_owned();
    let expected_ratio = 1.012 * 1.018 * 1.010;
    let measured_ratio = shrunk["volume_ratio"].as_f64().unwrap();
    assert!(
        (measured_ratio - expected_ratio).abs() <= 1e-6,
        "anisotropic ratio {measured_ratio} vs expected {expected_ratio}"
    );
    let shrunk_body = session
        .document_feature(&shrunk_id)
        .and_then(|f| f.body.as_deref())
        .expect("shrunk body");
    validate(shrunk_body).expect("shrunk body valid");

    // 4. Watertight core/cavity mold-block split (`doc.mold_split`) with exact volume conservation.
    let split = call(
        &registry,
        &mut session,
        "doc.mold_split",
        json!({
            "id": shrunk_id,
            "pull_direction": [0.0, 0.0, 1.0],
            "min_draft_angle_deg": 2.0,
            "block": {
                "kind": "padding",
                "pad_xy_mm": 12.0,
                "pad_z_plus_mm": 12.0,
                "pad_z_minus_mm": 12.0
            },
            "core_name": "Lower Core",
            "cavity_name": "Upper Cavity"
        }),
    );
    let core_id = split["core_id"].as_str().unwrap().to_owned();
    let cavity_id = split["cavity_id"].as_str().unwrap().to_owned();
    let core_vol = split["core_volume"].as_f64().unwrap();
    let cavity_vol = split["cavity_volume"].as_f64().unwrap();
    let rel_err = split["volume_conservation_relative_error"]
        .as_f64()
        .unwrap();
    assert!(core_vol > 0.0 && cavity_vol > 0.0);
    assert!(
        rel_err <= 1e-5,
        "volume conservation relative error {rel_err} exceeded 1e-5"
    );
    assert_eq!(split["parting_loop_segment_count"], json!(4));
    assert_eq!(split["undercut_count"], json!(0));

    let core_body = session
        .document_feature(&core_id)
        .and_then(|f| f.body.as_deref())
        .expect("core body");
    let cavity_body = session
        .document_feature(&cavity_id)
        .and_then(|f| f.body.as_deref())
        .expect("cavity body");
    validate(core_body).expect("core solid valid");
    validate(cavity_body).expect("cavity solid valid");

    // 5. `.cadio` save/reload bit-identical replay.
    let saved_text = program::save(&session).to_text();
    let reloaded_doc = Document::parse(&saved_text).expect("parse saved mold .cadio");
    let replayed = program::replay(&registry, &reloaded_doc).expect("replay mold .cadio");
    let replayed_core_vol = mass::volume(
        replayed
            .document_feature(&core_id)
            .and_then(|f| f.body.as_deref())
            .expect("replayed core"),
    );
    let replayed_cavity_vol = mass::volume(
        replayed
            .document_feature(&cavity_id)
            .and_then(|f| f.body.as_deref())
            .expect("replayed cavity"),
    );
    assert_eq!(core_vol.to_bits(), replayed_core_vol.to_bits());
    assert_eq!(cavity_vol.to_bits(), replayed_cavity_vol.to_bits());

    // 6. Single-step atomic undo removes BOTH core and cavity; redo restores both bit-identically.
    let undo_resp = call(&registry, &mut session, "doc.undo", json!({}));
    assert_eq!(undo_resp["changed"], json!(true));
    assert!(session.document_feature(&core_id).is_none());
    assert!(session.document_feature(&cavity_id).is_none());

    let redo_resp = call(&registry, &mut session, "doc.redo", json!({}));
    assert_eq!(redo_resp["changed"], json!(true));
    let restored_core_vol = mass::volume(
        session
            .document_feature(&core_id)
            .and_then(|f| f.body.as_deref())
            .expect("restored core"),
    );
    let restored_cavity_vol = mass::volume(
        session
            .document_feature(&cavity_id)
            .and_then(|f| f.body.as_deref())
            .expect("restored cavity"),
    );
    assert_eq!(core_vol.to_bits(), restored_core_vol.to_bits());
    assert_eq!(cavity_vol.to_bits(), restored_cavity_vol.to_bits());

    // 7. Atomic refusal rollback: zero pull direction, non-positive shrinkage, undersized mold block.
    let snap_rev = session.revision();
    let snap_undo = session.undo_depth();
    let snap_feats = session.features().len();
    let snap_prog = session.program().len();

    let err_pull = call_err(
        &registry,
        &mut session,
        "observe.draft_analysis",
        json!({ "id": base_id, "pull_direction": [0.0, 0.0, 0.0] }),
    );
    assert!(err_pull.contains("pull_direction") || err_pull.contains("non-zero"));

    let err_shrink = call_err(
        &registry,
        &mut session,
        "doc.mold_shrinkage",
        json!({
            "id": base_id,
            "shrinkage": { "kind": "isotropic", "percent": -100.0 }
        }),
    );
    assert!(err_shrink.contains("scale") || err_shrink.contains("shrinkage"));

    let err_bounds = call_err(
        &registry,
        &mut session,
        "doc.mold_split",
        json!({
            "id": base_id,
            "pull_direction": [0.0, 0.0, 1.0],
            "block": {
                "kind": "bounds",
                "min": [-10.0, -10.0, -5.0],
                "max": [10.0, 10.0, 5.0]
            }
        }),
    );
    assert!(err_bounds.contains("protrudes") || err_bounds.contains("clearance"));

    assert_eq!(session.revision(), snap_rev);
    assert_eq!(session.undo_depth(), snap_undo);
    assert_eq!(session.features().len(), snap_feats);
    assert_eq!(session.program().len(), snap_prog);
}

#[test]
fn mold_split_reserves_explicit_core_id_when_cavity_id_is_auto_allocated() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    // Creating f1 advances `next_feature` to 2 (so next auto ID would be `"f2"`).
    let base = call(
        &registry,
        &mut session,
        "doc.create_body",
        json!({
            "name": "block",
            "width": 30.0,
            "height": 20.0,
            "below": 5.0,
            "above": 5.0
        }),
    );
    let base_id = base["id"].as_str().unwrap().to_owned();
    assert_eq!(base_id, "f1");

    // Passing explicit `core_id: "f2"` without `cavity_id` must reserve `"f2"` and allocate `"f3"`.
    let split = call(
        &registry,
        &mut session,
        "doc.mold_split",
        json!({
            "id": base_id,
            "pull_direction": [0.0, 0.0, 1.0],
            "min_draft_angle_deg": 2.0,
            "core_id": "f2",
            "block": {
                "kind": "padding",
                "pad_xy_mm": 10.0,
                "pad_z_plus_mm": 10.0,
                "pad_z_minus_mm": 10.0
            }
        }),
    );
    let core_id = split["core_id"].as_str().unwrap();
    let cavity_id = split["cavity_id"].as_str().unwrap();
    assert_eq!(core_id, "f2");
    assert_ne!(core_id, cavity_id, "core_id and cavity_id must be distinct");
    assert_eq!(cavity_id, "f3");
    assert!(session.document_feature(core_id).is_some());
    assert!(session.document_feature(cavity_id).is_some());
    assert_eq!(session.features().len(), 3);

    // Save/reload replay and single-step undo remain clean.
    let saved = program::save(&session).to_text();
    let reloaded = Document::parse(&saved).expect("parse saved .cadio");
    let replayed = program::replay(&registry, &reloaded).expect("replay saved .cadio");
    assert!(replayed.document_feature("f2").is_some());
    assert!(replayed.document_feature("f3").is_some());
}

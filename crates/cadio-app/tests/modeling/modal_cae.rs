//! End-to-end session & command-registry tests for read-only conceptual modal CAE
//! (`observe.modal_estimate`).

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_kernel::fea::{EARLY_WARNING_DISCLAIMER, euler_bernoulli_cantilever_first_hz};
use cadio_model::{Sense, SurfaceDef};
use serde_json::json;

fn find_neg_x_face_id(session: &Session, body_id: &str) -> u64 {
    let feat = session
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .expect("feature");
    let body = feat.body.as_ref().expect("body");
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { normal, .. }) = body.surfaces.get(face.surface.0) {
                let outward = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                if outward.x < -0.999 {
                    return face.face_id().value();
                }
            }
        }
    }
    panic!("no -X root face found on cantilever beam");
}

#[test]
fn observe_modal_estimate_matches_cantilever_theory_and_preserves_revision() {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 240 x 20 x 6 mm 6061-T6 aluminum rectangular cantilever beam (`plane = "yz"` extrudes
    // `below = 120` + `above = 120` = 240 mm along X, 20 mm width, 6 mm thickness).
    let beam = reg
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 6.0, "below": 120.0, "above": 120.0, "plane": "yz" }),
            &mut session,
            &ui,
        )
        .expect("create cantilever beam");
    let body_id = beam.result["id"].as_str().unwrap().to_owned();
    let root_face = find_neg_x_face_id(&session, &body_id);

    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let dirty_before = session.is_dirty();

    let out = reg
        .call(
            "observe.modal_estimate",
            json!({
                "body_id": body_id,
                "fixed_faces": [root_face],
                "num_modes": 3,
                "material": {
                    "youngs_modulus_mpa": 68900.0,
                    "poisson_ratio": 0.33,
                    "density_kg_m3": 2700.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("observe.modal_estimate");

    // Read-only revision and undo invariance.
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(session.is_dirty(), dirty_before);

    // Mandatory early-warning disclaimer contract.
    assert_eq!(out.result["early_warning_only"], json!(true));
    assert_eq!(out.result["disclaimer"], json!(EARLY_WARNING_DISCLAIMER));

    let modes = out.result["modes"].as_array().expect("modes array");
    assert_eq!(modes.len(), 3);
    let f1 = modes[0]["frequency_hz"].as_f64().unwrap();
    let expected = euler_bernoulli_cantilever_first_hz(240.0, 20.0, 6.0, 68_900.0, 2_700.0);
    let rel_err = (f1 - expected).abs() / expected;
    assert!(
        rel_err <= 0.03,
        "observe.modal_estimate 1st bending {f1:.3} Hz diverged {:.2}% from Euler-Bernoulli {expected:.3} Hz",
        rel_err * 100.0
    );

    // Negative controls: non-positive density and multi-body assembly without `body_id` refuse cleanly.
    let bad_rho = reg
        .call(
            "observe.modal_estimate",
            json!({
                "body_id": body_id,
                "fixed_faces": [root_face],
                "num_modes": 3,
                "material": {
                    "youngs_modulus_mpa": 68900.0,
                    "poisson_ratio": 0.33,
                    "density_kg_m3": -100.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect_err("negative density must refuse");
    assert!(bad_rho.to_string().contains("density"));
    assert_eq!(session.revision(), rev_before);

    // Add a second body so implicit `observe.modal_estimate` without `body_id` refuses multi-body scope.
    reg.call(
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        &mut session,
        &ui,
    )
    .expect("second body");
    let rev_multi = session.revision();
    let multi_err = reg
        .call(
            "observe.modal_estimate",
            json!({ "fixed_faces": [root_face], "num_modes": 2 }),
            &mut session,
            &ui,
        )
        .expect_err("multi-body without body_id must refuse");
    assert!(
        multi_err.to_string().contains("multi-body"),
        "expected multi-body refusal, got: {multi_err}"
    );
    assert_eq!(session.revision(), rev_multi);
}

#[test]
fn inch_document_modal_estimate_matches_mm_cantilever_frequency_and_mass() {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.set_units(cadio_model::Unit::Inch);

    // Exact same physical 240 x 20 x 6 mm 6061-T6 aluminum cantilever authored in inches.
    let beam = reg
        .call(
            "doc.create_body",
            json!({
                "width": 20.0 / 25.4,
                "height": 6.0 / 25.4,
                "below": 120.0 / 25.4,
                "above": 120.0 / 25.4,
                "plane": "yz"
            }),
            &mut session,
            &ui,
        )
        .expect("create inch cantilever beam");
    let body_id = beam.result["id"].as_str().unwrap().to_owned();
    let root_face = find_neg_x_face_id(&session, &body_id);

    let out = reg
        .call(
            "observe.modal_estimate",
            json!({
                "body_id": body_id,
                "fixed_faces": [root_face],
                "num_modes": 3,
                "material": {
                    "youngs_modulus_mpa": 68900.0,
                    "poisson_ratio": 0.33,
                    "density_kg_m3": 2700.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("observe.modal_estimate on inch beam");

    let f1 = out.result["modes"][0]["frequency_hz"].as_f64().unwrap();
    let expected = euler_bernoulli_cantilever_first_hz(240.0, 20.0, 6.0, 68_900.0, 2_700.0);
    let rel_err = (f1 - expected).abs() / expected;
    assert!(
        rel_err <= 0.03,
        "inch cantilever 1st bending {f1:.3} Hz diverged {:.2}% from Euler-Bernoulli {expected:.3} Hz (must not double-scale!)",
        rel_err * 100.0
    );

    let vol_mm3 = out.result["mesh_stats"]["mesh_volume_mm3"]
        .as_f64()
        .unwrap();
    let mass_kg = out.result["mesh_stats"]["total_mass_kg"].as_f64().unwrap();
    let expected_vol = 240.0 * 20.0 * 6.0;
    let expected_mass = expected_vol * 1e-9 * 2700.0;
    assert!(
        (vol_mm3 - expected_vol).abs() / expected_vol < 1e-3,
        "inch cantilever volume {vol_mm3:.2} mm^3 must equal {expected_vol:.2} mm^3"
    );
    assert!(
        (mass_kg - expected_mass).abs() / expected_mass < 1e-3,
        "inch cantilever mass {mass_kg:.6} kg must equal {expected_mass:.6} kg"
    );
}

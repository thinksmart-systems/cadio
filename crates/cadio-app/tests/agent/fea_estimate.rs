//! Headless integration tests for `observe.stress_estimate` over the unified command registry.

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_kernel::EARLY_WARNING_DISCLAIMER;
use serde_json::{Value, json};

fn call_ok(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

fn find_face_by_normal(topology: &Value, expected: [f64; 3]) -> u64 {
    let faces = topology["faces"].as_array().expect("faces array");
    for face in faces {
        if let Some(norm) = face["normal"].as_array()
            && norm.len() == 3
        {
            let dot = norm[0].as_f64().unwrap() * expected[0]
                + norm[1].as_f64().unwrap() * expected[1]
                + norm[2].as_f64().unwrap() * expected[2];
            if dot > 0.99 {
                return face["face_id"].as_u64().expect("face_id");
            }
        }
    }
    panic!("no planar face aligned with {expected:?} in topology: {topology}");
}

#[test]
fn observe_stress_estimate_loaded_bracket_returns_early_warning_and_is_read_only() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    // Build a 60 x 12 x 12 mm bracket with a through bolt hole.
    let created = call_ok(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 60.0, "height": 12.0, "below": 6.0, "above": 6.0 }),
    );
    let body_id = created["id"].as_str().expect("body id").to_owned();
    call_ok(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": body_id, "radius": 3.0 }),
    );

    let topo = call_ok(
        &registry,
        &mut session,
        "observe.topology",
        json!({ "body_id": body_id, "kind": "faces" }),
    );
    let fixed_face = find_face_by_normal(&topo, [-1.0, 0.0, 0.0]);
    let tip_face = find_face_by_normal(&topo, [1.0, 0.0, 0.0]);

    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    let params = json!({
        "body_id": body_id,
        "fixed_faces": [fixed_face],
        "loads": [{ "face_id": tip_face, "force_n": [0.0, 0.0, -500.0] }],
        "material": {
            "youngs_modulus_mpa": 68900.0,
            "poisson_ratio": 0.33,
            "yield_strength_mpa": 276.0
        },
        "target_elements_per_axis": 3,
        "include_field": true
    });

    let first = call_ok(
        &registry,
        &mut session,
        "observe.stress_estimate",
        params.clone(),
    );
    let second = call_ok(&registry, &mut session, "observe.stress_estimate", params);

    assert_eq!(
        session.revision(),
        rev_before,
        "observe.stress_estimate must not mutate document revision"
    );
    assert_eq!(
        session.undo_depth(),
        undo_before,
        "observe.stress_estimate must not push undo entries"
    );

    assert_eq!(first["early_warning_only"], json!(true));
    assert_eq!(first["disclaimer"], json!(EARLY_WARNING_DISCLAIMER));
    assert_eq!(first["body_id"], json!(body_id));
    assert_eq!(first["heatmap_applied"], json!(true));

    let peak_vm = first["peak_von_mises_mpa"].as_f64().expect("peak stress");
    let max_disp = first["max_displacement_mm"].as_f64().expect("max disp");
    let sf = first["safety_factor"].as_f64().expect("safety factor");
    assert!(peak_vm > 0.0 && peak_vm.is_finite(), "peak_vm={peak_vm}");
    assert!(
        max_disp > 0.0 && max_disp.is_finite(),
        "max_disp={max_disp}"
    );
    assert!(sf > 0.0 && sf.is_finite(), "sf={sf}");
    assert!((sf - 276.0 / peak_vm).abs() < 1e-6);
    assert!(
        first["surface_vertices"]
            .as_array()
            .is_some_and(|v| !v.is_empty()),
        "include_field should return surface stress samples"
    );

    // K0 bit-identical JSON across repeated runs.
    assert_eq!(
        first, second,
        "repeated observe.stress_estimate must be deterministic"
    );

    // Transient viewport overlay should be active for this revision with verbatim disclaimer.
    let overlay = session
        .view()
        .active_stress_heatmap(session.revision())
        .expect("stress heatmap overlay active");
    assert!(overlay.early_warning_only);
    assert_eq!(overlay.disclaimer, EARLY_WARNING_DISCLAIMER);
    assert!(!overlay.vertices.is_empty() && !overlay.triangles.is_empty());
}

#[test]
fn observe_stress_estimate_refuses_unconstrained_and_assembly_without_mutating_revision() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    let created = call_ok(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 40.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let topo = call_ok(
        &registry,
        &mut session,
        "observe.topology",
        json!({ "body_id": body_id, "kind": "faces" }),
    );
    let fixed_face = find_face_by_normal(&topo, [-1.0, 0.0, 0.0]);
    let tip_face = find_face_by_normal(&topo, [1.0, 0.0, 0.0]);

    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    // 1. Unconstrained (0 fixed faces) -> named refusal, zero mutation.
    let err = registry
        .call(
            "observe.stress_estimate",
            json!({
                "body_id": body_id,
                "fixed_faces": [],
                "loads": [{ "face_id": tip_face, "force_n": [0.0, 0.0, -100.0] }]
            }),
            &mut session,
            &ui,
        )
        .expect_err("unconstrained input must refuse");
    assert!(
        err.to_string().contains("under-constrained"),
        "expected under-constrained refusal, got: {err}"
    );
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert!(
        session
            .view()
            .active_stress_heatmap(session.revision())
            .is_none()
    );

    // 2. Invalid Poisson ratio -> named refusal, zero mutation.
    let err = registry
        .call(
            "observe.stress_estimate",
            json!({
                "body_id": body_id,
                "fixed_faces": [fixed_face],
                "loads": [{ "face_id": tip_face, "force_n": [0.0, 0.0, -100.0] }],
                "material": {
                    "youngs_modulus_mpa": 200000.0,
                    "poisson_ratio": 0.5,
                    "yield_strength_mpa": 250.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect_err("nu=0.5 must refuse");
    assert!(
        err.to_string().contains("Poisson"),
        "expected Poisson refusal, got: {err}"
    );
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);

    // 3. Multi-body document without body_id -> refuses assembly input explicitly.
    call_ok(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let asm_rev = session.revision();
    let err = registry
        .call(
            "observe.stress_estimate",
            json!({
                "fixed_faces": [fixed_face],
                "loads": [{ "face_id": tip_face, "force_n": [0.0, 0.0, -100.0] }]
            }),
            &mut session,
            &ui,
        )
        .expect_err("multi-body without body_id must refuse");
    assert!(
        err.to_string().contains("multi-body") || err.to_string().contains("assembly"),
        "expected multi-body/assembly refusal, got: {err}"
    );
    assert_eq!(session.revision(), asm_rev);
}

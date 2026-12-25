//! End-to-end session, persistence, undo, sweep, refusal, and GPU overlay tests
//! for Wave 3 Track 3C Constrained 3D Sketch.

use std::f64::consts::PI;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_kernel::validate::validate;
use cadio_model::Document;
use serde_json::{Value, json};

fn call(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    let ui = UiSnapshot::default();
    let outcome = registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"));
    outcome.result
}

fn call_err(registry: &Registry, session: &mut Session, id: &str, params: Value) -> String {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .expect_err(&format!("command `{id}` should have refused"))
        .to_string()
}

fn circle_profile_points_and_arcs(radius: f64) -> (Vec<[f64; 2]>, Vec<Value>) {
    (
        vec![[radius, 0.0], [-radius, 0.0]],
        vec![
            json!({ "after": 0, "through": [0.0, radius] }),
            json!({ "after": 1, "through": [0.0, -radius] }),
        ],
    )
}

#[test]
fn sketch3d_commands_solve_observe_sweep_hollow_tube_and_roundtrip_cadio() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    // Create 3D sketch container.
    let sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "coolant_tube" }),
    );
    let sk_id = sk["id"].as_str().unwrap().to_owned();

    // Build a 3D multi-bend centerline:
    // Run 1 along +X: (0,0,0) -> (80,0,0)
    // Arc 1 in XY turning 90° to +Y: (80,0,0) -> mid(80+20/sqrt(2), 20-20/sqrt(2), 0) -> (100,20,0)
    // Run 2 along +Y: (100,20,0) -> (100,90,0)
    // Arc 2 in YZ turning 90° to +Z: (100,90,0) -> mid(100, 90+20/sqrt(2), 20-20/sqrt(2)) -> (100,110,20)
    // Run 3 along +Z: (100,110,20) -> (100,110,80)
    let r = 20.0_f64;
    let d = r * std::f64::consts::FRAC_1_SQRT_2;

    let e0 = call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [0.0, 0.0, 0.0], "end": [81.0, 1.5, -1.0] }),
    );
    assert_eq!(e0["entity_id"], json!(0));
    let p1 = e0["point_ids"][1].as_u64().unwrap();

    let e1 = call(
        &registry,
        &mut session,
        "sketch3d.add_arc",
        json!({
            "id": sk_id,
            "start_id": p1,
            "mid": [80.0 + d + 0.8, r - d + 0.5, 0.4],
            "end": [101.0, 21.0, -0.5]
        }),
    );
    assert_eq!(e1["entity_id"], json!(1));
    let pm1 = e1["point_ids"][1].as_u64().unwrap();
    let p2 = e1["point_ids"][2].as_u64().unwrap();

    let e2 = call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start_id": p2, "end": [99.0, 88.5, 0.6] }),
    );
    let p3 = e2["point_ids"][1].as_u64().unwrap();

    let e3 = call(
        &registry,
        &mut session,
        "sketch3d.add_arc",
        json!({
            "id": sk_id,
            "start_id": p3,
            "mid": [100.3, 90.0 + d - 0.4, r - d + 0.5],
            "end": [99.5, 110.5, 20.8]
        }),
    );
    let pm2 = e3["point_ids"][1].as_u64().unwrap();
    let p4 = e3["point_ids"][2].as_u64().unwrap();

    let e4 = call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start_id": p4, "end": [100.5, 109.5, 79.0] }),
    );
    let p5 = e4["point_ids"][1].as_u64().unwrap();

    // Constrain with exact 2-row collinearity constraints + distances + tangencies + planes.
    let solved = call(
        &registry,
        &mut session,
        "sketch3d.constrain",
        json!({
            "id": sk_id,
            "constraints": [
                { "kind": "fixed", "point": 0, "target": [0.0, 0.0, 0.0] },
                { "kind": "along_axis", "line": 0, "axis": { "kind": "x" } },
                { "kind": "distance", "a": 0, "b": p1, "value": 80.0 },
                { "kind": "tangent", "a": 0, "b": 1, "at": p1 },
                { "kind": "tangent", "a": 1, "b": 2, "at": p2 },
                { "kind": "distance", "a": p1, "b": pm1, "value": (2.0 * r * r * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).sqrt() },
                { "kind": "distance", "a": pm1, "b": p2, "value": (2.0 * r * r * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).sqrt() },
                { "kind": "along_axis", "line": 2, "axis": { "kind": "y" } },
                { "kind": "distance", "a": p2, "b": p3, "value": 70.0 },
                { "kind": "tangent", "a": 2, "b": 3, "at": p3 },
                { "kind": "tangent", "a": 3, "b": 4, "at": p4 },
                { "kind": "distance", "a": p3, "b": pm2, "value": (2.0 * r * r * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).sqrt() },
                { "kind": "distance", "a": pm2, "b": p4, "value": (2.0 * r * r * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).sqrt() },
                { "kind": "along_axis", "line": 4, "axis": { "kind": "z" } },
                { "kind": "distance", "a": p4, "b": p5, "value": 60.0 }
            ]
        }),
    );
    assert!(
        solved["residual"].as_f64().unwrap() < 1e-8,
        "3D sketch solve residual too large: {solved}"
    );
    assert!(
        solved["redundant_constraints"]
            .as_array()
            .unwrap()
            .is_empty(),
        "exact 2-row collinearity must not trigger false over-constraint: {solved}"
    );

    // Read-only observe.sketch_3d must NOT mutate revision or undo depth.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let obs = call(
        &registry,
        &mut session,
        "observe.sketch_3d",
        json!({ "id": sk_id }),
    );
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(obs["chain_connected"], json!(true));
    let expected_len = 80.0 + 0.5 * PI * r + 70.0 + 0.5 * PI * r + 60.0;
    let obs_len = obs["total_length_mm"].as_f64().unwrap();
    assert!(
        (obs_len - expected_len).abs() < 1e-4,
        "expected centerline length {expected_len}, got {obs_len}"
    );

    // GPU overlay snapshot must contain finite curves, nodes, and constraint glyphs.
    let overlay = session
        .resolve_sketch3d_overlay()
        .expect("active 3D sketch overlay");
    assert_eq!(overlay.curves.len(), 5);
    assert!(!overlay.nodes.is_empty());
    assert!(!overlay.glyphs.is_empty());
    for curve in &overlay.curves {
        for pt in &curve.points {
            assert!(pt.iter().all(|v| v.is_finite()));
        }
    }

    // Sweep hollow tube along the solved 3D sketch spine!
    let (pts, arcs) = circle_profile_points_and_arcs(6.0);
    let prof = call(
        &registry,
        &mut session,
        "doc.create_profile",
        json!({ "points": pts, "arcs": arcs, "below": 0.5, "above": 0.5 }),
    );
    let prof_id = prof["id"].as_str().unwrap().to_owned();

    let tube = call(
        &registry,
        &mut session,
        "doc.sweep",
        json!({
            "profile": prof_id,
            "spine_sketch_3d": sk_id,
            "inner_radius": 4.0,
            "name": "coolant_pipe"
        }),
    );
    let tube_id = tube["id"].as_str().unwrap().to_owned();
    let tube_body = session
        .document_feature(&tube_id)
        .and_then(|f| f.body.as_deref())
        .expect("swept hollow tube body");
    validate(tube_body).expect("hollow tube must be a valid solid");
    let expected_vol = PI * (6.0_f64.powi(2) - 4.0_f64.powi(2)) * expected_len;
    let vol = cadio_kernel::mass::volume(tube_body);
    let area = cadio_kernel::mass::area(tube_body);
    assert!(
        (vol - expected_vol).abs() / expected_vol < 0.02,
        "hollow tube volume {vol} vs expected {expected_vol}"
    );

    // Save to `.cadio`, parse, and replay: verify bit-identical geometry & observation.
    let saved_text = program::save(&session).to_text();
    let parsed = Document::parse(&saved_text).expect("parse saved .cadio");
    let replayed = program::replay(&registry, &parsed).expect("replay .cadio with Sketch3D");
    let rep_body = replayed
        .document_feature(&tube_id)
        .and_then(|f| f.body.as_deref())
        .expect("replayed hollow tube body");
    let rep_vol = cadio_kernel::mass::volume(rep_body);
    let rep_area = cadio_kernel::mass::area(rep_body);
    assert_eq!(
        vol.to_bits(),
        rep_vol.to_bits(),
        "replayed volume must be bit-identical"
    );
    assert_eq!(
        area.to_bits(),
        rep_area.to_bits(),
        "replayed area must be bit-identical"
    );
    assert_eq!(tube_body.face_count(), rep_body.face_count());
    let rep_obs = replayed
        .observe_sketch_3d(Some(&sk_id))
        .expect("observe replayed 3D sketch");
    assert_eq!(
        rep_obs.points.len(),
        obs["points"].as_array().unwrap().len()
    );
    assert_eq!(rep_obs.dof, obs["dof"].as_u64().unwrap() as usize);

    // Undo / redo integrity across sweep and 3D sketch edits.
    assert!(session.undo());
    assert!(session.document_feature(&tube_id).is_none());
    assert!(session.redo());
    assert!(session.document_feature(&tube_id).is_some());
}

#[test]
fn sketch3d_refuses_invalid_inputs_and_disconnected_spines_atomically() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    let sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "broken_path" }),
    );
    let sk_id = sk["id"].as_str().unwrap().to_owned();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [0.0, 0.0, 0.0], "end": [40.0, 0.0, 0.0] }),
    );
    // Disconnected second line.
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [80.0, 0.0, 0.0], "end": [120.0, 0.0, 0.0] }),
    );

    let rev = session.revision();
    let undo = session.undo_depth();

    // 1. Collinear arc refused without mutating state.
    let err = call_err(
        &registry,
        &mut session,
        "sketch3d.add_arc",
        json!({
            "id": sk_id,
            "start": [0.0, 0.0, 0.0],
            "mid": [10.0, 0.0, 0.0],
            "end": [20.0, 0.0, 0.0]
        }),
    );
    assert!(err.contains("collinear"), "unexpected error: {err}");
    assert_eq!(session.revision(), rev);
    assert_eq!(session.undo_depth(), undo);

    // 2. Conflicting constraints refused atomically.
    let err = call_err(
        &registry,
        &mut session,
        "sketch3d.constrain",
        json!({
            "id": sk_id,
            "constraints": [
                { "kind": "fixed", "point": 0, "target": [0.0, 0.0, 0.0] },
                { "kind": "fixed", "point": 0, "target": [25.0, 0.0, 0.0] }
            ]
        }),
    );
    assert!(
        err.contains("inconsistent") || err.contains("conflict"),
        "unexpected conflict error: {err}"
    );
    assert_eq!(session.revision(), rev);
    assert_eq!(session.undo_depth(), undo);

    // 3. Disconnected 3D sketch refused by `doc.sweep` without partial state mutation.
    let (pts, arcs) = circle_profile_points_and_arcs(4.0);
    let prof = call(
        &registry,
        &mut session,
        "doc.create_profile",
        json!({ "points": pts, "arcs": arcs, "below": 0.5, "above": 0.5 }),
    );
    let prof_id = prof["id"].as_str().unwrap().to_owned();
    let rev_before_sweep = session.revision();
    let undo_before_sweep = session.undo_depth();
    let sweep_err = call_err(
        &registry,
        &mut session,
        "doc.sweep",
        json!({ "profile": prof_id, "spine_sketch_3d": sk_id }),
    );
    assert!(
        sweep_err.contains("disconnected") || sweep_err.contains("spine"),
        "unexpected sweep refusal: {sweep_err}"
    );
    assert_eq!(session.revision(), rev_before_sweep);
    assert_eq!(session.undo_depth(), undo_before_sweep);
}

#[test]
fn sketch3d_gpu_overlay_uploads_finite_vertices_when_adapter_present() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();
    let sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "gpu_wire" }),
    );
    let sk_id = sk["id"].as_str().unwrap().to_owned();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [0.0, 0.0, 0.0], "end": [50.0, 0.0, 0.0] }),
    );
    call(
        &registry,
        &mut session,
        "sketch3d.add_spline",
        json!({
            "id": sk_id,
            "start_id": 1,
            "points": [[60.0, 10.0, 5.0], [70.0, 20.0, 15.0], [80.0, 20.0, 30.0]],
            "degree": 3
        }),
    );
    call(
        &registry,
        &mut session,
        "sketch3d.constrain",
        json!({
            "id": sk_id,
            "constraints": [
                { "kind": "fixed", "point": 0, "target": [0.0, 0.0, 0.0] },
                { "kind": "along_axis", "line": 0, "axis": { "kind": "x" } }
            ]
        }),
    );

    let overlay = session.resolve_sketch3d_overlay().expect("overlay");
    if let Some(renderer) = cadio_app::gpu::Renderer::new(160, 120) {
        renderer.set_sketch3d_overlay(Some(&overlay));
        assert!(
            renderer.sketch3d_overlay_vertex_count() > 0,
            "GPU sketch3d overlay must upload non-zero vertices"
        );
        renderer.set_sketch3d_overlay(None);
        assert_eq!(renderer.sketch3d_overlay_vertex_count(), 0);
    }
}

//! End-to-end session, `.cadio` persistence/replay, atomic undo/redo, clash/BOM verification,
//! and refusal-rollback tests for Wave 4B `Sketch3D`-Based Piping & Wire Routing
//! (`doc.create_pipe_route`, `doc.create_wire_harness`, `doc.add_routing_fitting`, `observe.routing_bom`).

use std::f64::consts::FRAC_PI_2;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_kernel::mass;
use cadio_kernel::validate::validate;
use cadio_model::Document;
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

#[test]
fn pipe_route_fittings_wire_harness_bom_clash_replay_undo_and_refusal() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    // 1. Author a 3-leg orthogonal 3D centerline in `Sketch3D`:
    //    (0,0,0) -> (100,0,0) -> (100,100,0) -> (100,100,80).
    let pipe_sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "coolant_path" }),
    );
    let pipe_sk_id = pipe_sk["id"].as_str().unwrap().to_owned();
    let l0 = call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": pipe_sk_id, "start": [0.0, 0.0, 0.0], "end": [100.0, 0.0, 0.0] }),
    );
    let p1 = l0["point_ids"][1].as_u64().unwrap();
    let l1 = call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": pipe_sk_id, "start_id": p1, "end": [100.0, 100.0, 0.0] }),
    );
    let p2 = l1["point_ids"][1].as_u64().unwrap();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": pipe_sk_id, "start_id": p2, "end": [100.0, 100.0, 80.0] }),
    );

    // 2. Create hollow circular pipe spool (`doc.create_pipe_route`) with R = 30 mm auto-fillets.
    let pipe = call(
        &registry,
        &mut session,
        "doc.create_pipe_route",
        json!({
            "sketch_3d": pipe_sk_id,
            "spec": {
                "outer_diameter_mm": 20.0,
                "wall_thickness_mm": 2.0,
                "min_bend_radius_mm": 25.0,
                "bend_radius_mm": 30.0,
                "material_density_g_cm3": 7.85
            },
            "name": "main_coolant_spool"
        }),
    );
    let pipe_id = pipe["id"].as_str().unwrap().to_owned();
    assert_eq!(pipe["bend_count"], json!(2));
    let expected_straight = 70.0 + 40.0 + 50.0;
    let expected_bend = 2.0 * 30.0 * FRAC_PI_2;
    assert!((pipe["straight_length_mm"].as_f64().unwrap() - expected_straight).abs() < 1e-4);
    assert!((pipe["bend_length_mm"].as_f64().unwrap() - expected_bend).abs() < 1e-4);
    assert!(pipe["mass_kg"].as_f64().unwrap() > 0.0);
    let pipe_body = session
        .document_feature(&pipe_id)
        .and_then(|f| f.body.as_deref())
        .expect("pipe body");
    validate(pipe_body).expect("pipe solid valid");
    let orig_pipe_vol = mass::volume(pipe_body);

    // 3. Place Flange, Elbow, and Reducing Tee fittings (`doc.add_routing_fitting`).
    let flange = call(
        &registry,
        &mut session,
        "doc.add_routing_fitting",
        json!({
            "origin": [-10.0, 0.0, 0.0],
            "tangent_in": [1.0, 0.0, 0.0],
            "fitting": {
                "kind": "flange",
                "nominal_size_mm": 20.0,
                "outer_diameter_mm": 70.0,
                "thickness_mm": 10.0,
                "bolt_count": 4,
                "bolt_circle_diameter_mm": 50.0,
                "bolt_hole_diameter_mm": 8.0
            },
            "name": "inlet_flange"
        }),
    );
    let elbow = call(
        &registry,
        &mut session,
        "doc.add_routing_fitting",
        json!({
            "origin": [0.0, 180.0, 0.0],
            "tangent_in": [1.0, 0.0, 0.0],
            "tangent_out": [0.0, 1.0, 0.0],
            "fitting": {
                "kind": "elbow",
                "nominal_size_mm": 20.0,
                "bend_radius_mm": 30.0,
                "angle_deg": 90.0
            },
            "name": "spare_elbow"
        }),
    );
    let tee = call(
        &registry,
        &mut session,
        "doc.add_routing_fitting",
        json!({
            "origin": [180.0, 180.0, 0.0],
            "tangent_in": [1.0, 0.0, 0.0],
            "tangent_out": [0.0, 0.0, 1.0],
            "fitting": {
                "kind": "tee",
                "main_size_mm": 20.0,
                "branch_size_mm": 14.0,
                "run_length_mm": 50.0,
                "branch_length_mm": 25.0
            },
            "name": "branch_tee"
        }),
    );
    for fit_id in [
        flange["id"].as_str().unwrap(),
        elbow["id"].as_str().unwrap(),
        tee["id"].as_str().unwrap(),
    ] {
        let fb = session
            .document_feature(fit_id)
            .and_then(|f| f.body.as_deref())
            .expect("fitting body");
        validate(fb).expect("fitting solid valid");
    }

    // 4. Create a 4-wire harness on a separate `Sketch3D` (`doc.create_wire_harness`).
    let h_sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "harness_path" }),
    );
    let h_sk_id = h_sk["id"].as_str().unwrap().to_owned();
    let hl0 = call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": h_sk_id, "start": [0.0, -70.0, 0.0], "end": [80.0, -70.0, 0.0] }),
    );
    let hp1 = hl0["point_ids"][1].as_u64().unwrap();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": h_sk_id, "start_id": hp1, "end": [80.0, -70.0, 80.0] }),
    );

    let harness = call(
        &registry,
        &mut session,
        "doc.create_wire_harness",
        json!({
            "sketch_3d": h_sk_id,
            "spec": {
                "wires": [
                    { "id": "PWR_P", "outer_diameter_mm": 3.0, "strip_allowance_mm": 15.0 },
                    { "id": "PWR_N", "outer_diameter_mm": 3.0, "strip_allowance_mm": 15.0 },
                    { "id": "CAN_H", "outer_diameter_mm": 1.8, "strip_allowance_mm": 5.0 },
                    { "id": "CAN_L", "outer_diameter_mm": 1.8, "strip_allowance_mm": 5.0 }
                ],
                "jacket_thickness_mm": 1.0,
                "min_bend_radius_mm": 25.0
            },
            "name": "power_bus"
        }),
    );
    let harness_id = harness["id"].as_str().unwrap().to_owned();
    assert_eq!(harness["wire_count"], json!(4));
    let bundle_od = harness["bundle_outer_diameter_mm"].as_f64().unwrap();
    assert!(
        bundle_od > 7.5 && bundle_od < 10.5,
        "unexpected packed bundle OD {bundle_od}"
    );
    let harness_body = session
        .document_feature(&harness_id)
        .and_then(|f| f.body.as_deref())
        .expect("harness body");
    validate(harness_body).expect("harness solid valid");
    let orig_harness_vol = mass::volume(harness_body);

    // 5. Read-only `observe.routing_bom`: clash-free baseline, zero session mutation.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let prog_before = session.program().len();

    let bom = call(&registry, &mut session, "observe.routing_bom", json!({}));
    assert_eq!(bom["passed"], json!(true));
    assert!(bom["clashes"].as_array().unwrap().is_empty());
    assert!(bom["bend_violations"].as_array().unwrap().is_empty());
    assert_eq!(bom["pipes"].as_array().unwrap().len(), 1);
    assert_eq!(bom["fittings"].as_array().unwrap().len(), 3);
    assert_eq!(bom["total_fitting_count"], json!(3));
    let harnesses = bom["harnesses"].as_array().unwrap();
    assert_eq!(harnesses.len(), 1);
    let cut_list = harnesses[0]["wires"].as_array().unwrap();
    assert_eq!(cut_list.len(), 4);
    let h_len = harness["centerline_length_mm"].as_f64().unwrap();
    for row in cut_list {
        let allowance = row["strip_allowance_mm"].as_f64().unwrap();
        let cut_len = row["cut_length_mm"].as_f64().unwrap();
        assert!(
            (cut_len - (h_len + allowance)).abs() < 1e-4,
            "wire cut length {cut_len} != centerline {h_len} + {allowance}"
        );
    }
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(session.program().len(), prog_before);

    // 6. Add an intersecting obstacle plate at x in [25, 55], y in [-15, 15], z in [-15, 15]
    //    and confirm `observe.routing_bom` flags the clash!
    call(
        &registry,
        &mut session,
        "doc.create_profile",
        json!({
            "name": "interference_plate",
            "points": [[25.0, -15.0], [55.0, -15.0], [55.0, 15.0], [25.0, 15.0]],
            "below": 15.0,
            "above": 15.0
        }),
    );

    let clash_bom = call(
        &registry,
        &mut session,
        "observe.routing_bom",
        json!({ "include_scene_obstacles": true }),
    );
    assert_eq!(clash_bom["passed"], json!(false));
    let clashes = clash_bom["clashes"].as_array().unwrap();
    assert!(!clashes.is_empty(), "expected clash against obstacle plate");
    assert!(clashes[0]["overlap_volume_mm3"].as_f64().unwrap() > 100.0);

    // Remove obstacle via 1 undo step so `.cadio` save/reload tests clean routing document.
    call(&registry, &mut session, "doc.undo", json!({}));

    // 7. `.cadio` save/reload bit-identical replay.
    let saved_text = program::save(&session).to_text();
    let reloaded = Document::parse(&saved_text).expect("parse routing .cadio");
    let replayed = program::replay(&registry, &reloaded).expect("replay routing .cadio");
    let replayed_pipe_vol = mass::volume(
        replayed
            .document_feature(&pipe_id)
            .and_then(|f| f.body.as_deref())
            .expect("replayed pipe"),
    );
    let replayed_harness_vol = mass::volume(
        replayed
            .document_feature(&harness_id)
            .and_then(|f| f.body.as_deref())
            .expect("replayed harness"),
    );
    assert_eq!(orig_pipe_vol.to_bits(), replayed_pipe_vol.to_bits());
    assert_eq!(orig_harness_vol.to_bits(), replayed_harness_vol.to_bits());

    // 8. Atomic undo/redo of wire harness.
    let undone = call(&registry, &mut session, "doc.undo", json!({}));
    assert_eq!(undone["changed"], json!(true));
    assert!(session.document_feature(&harness_id).is_none());
    let redone = call(&registry, &mut session, "doc.redo", json!({}));
    assert_eq!(redone["changed"], json!(true));
    assert_eq!(
        orig_harness_vol.to_bits(),
        mass::volume(
            session
                .document_feature(&harness_id)
                .and_then(|f| f.body.as_deref())
                .unwrap()
        )
        .to_bits()
    );

    // 9. Atomic refusal rollback: tight arc violating `min_bend_radius_mm`, unknown sketch, bad fitting.
    let tight_sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "tight_arc" }),
    );
    let tight_sk_id = tight_sk["id"].as_str().unwrap().to_owned();
    // Quarter-circle arc of radius 10 mm in XY.
    let d = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    call(
        &registry,
        &mut session,
        "sketch3d.add_arc",
        json!({
            "id": tight_sk_id,
            "start": [10.0, 0.0, 0.0],
            "mid": [d, d, 0.0],
            "end": [0.0, 10.0, 0.0]
        }),
    );

    let snap_rev = session.revision();
    let snap_undo = session.undo_depth();
    let snap_feats = session.features().len();
    let snap_prog = session.program().len();

    let bend_err = call_err(
        &registry,
        &mut session,
        "doc.create_pipe_route",
        json!({
            "sketch_3d": tight_sk_id,
            "spec": {
                "outer_diameter_mm": 12.0,
                "wall_thickness_mm": 1.5,
                "min_bend_radius_mm": 25.0
            }
        }),
    );
    assert!(
        bend_err.contains("bend") || bend_err.contains("radius"),
        "expected min_bend_radius refusal, got: {bend_err}"
    );

    let unknown_err = call_err(
        &registry,
        &mut session,
        "doc.create_pipe_route",
        json!({
            "sketch_3d": "missing_sketch",
            "spec": {
                "outer_diameter_mm": 20.0,
                "wall_thickness_mm": 2.0,
                "min_bend_radius_mm": 25.0
            }
        }),
    );
    assert!(unknown_err.contains("unknown"));

    let bad_harness_err = call_err(
        &registry,
        &mut session,
        "doc.create_wire_harness",
        json!({
            "sketch_3d": h_sk_id,
            "spec": {
                "wires": [],
                "min_bend_radius_mm": 25.0
            }
        }),
    );
    assert!(bad_harness_err.contains("wire"));

    assert_eq!(session.revision(), snap_rev);
    assert_eq!(session.undo_depth(), snap_undo);
    assert_eq!(session.features().len(), snap_feats);
    assert_eq!(session.program().len(), snap_prog);
}

#[test]
fn routing_fitting_on_sketch3d_honors_tangent_out_override_without_tangent_in() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    let sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "straight_run" }),
    );
    let sk_id = sk["id"].as_str().unwrap().to_owned();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [0.0, 0.0, 0.0], "end": [100.0, 0.0, 0.0] }),
    );

    // Place a Tee on the straight +X sketch line with ONLY `tangent_out: [0, 0, 1]` (+Z branch).
    let tee_z = call(
        &registry,
        &mut session,
        "doc.add_routing_fitting",
        json!({
            "sketch_3d": sk_id,
            "point_id": 0,
            "tangent_out": [0.0, 0.0, 1.0],
            "fitting": {
                "kind": "tee",
                "main_size_mm": 20.0,
                "branch_size_mm": 14.0,
                "run_length_mm": 50.0,
                "branch_length_mm": 35.0
            }
        }),
    );
    // Place a second Tee with ONLY `tangent_out: [0, 1, 0]` (+Y branch).
    let tee_y = call(
        &registry,
        &mut session,
        "doc.add_routing_fitting",
        json!({
            "sketch_3d": sk_id,
            "point_id": 0,
            "tangent_out": [0.0, 1.0, 0.0],
            "fitting": {
                "kind": "tee",
                "main_size_mm": 20.0,
                "branch_size_mm": 14.0,
                "run_length_mm": 50.0,
                "branch_length_mm": 35.0
            }
        }),
    );

    let max_yz = |id: &str| -> (f64, f64) {
        let b = session
            .document_feature(id)
            .and_then(|f| f.body.as_deref())
            .expect("tee body");
        validate(b).expect("valid tee");
        let max_y = b
            .vertices
            .iter()
            .map(|v| v.point.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let max_z = b
            .vertices
            .iter()
            .map(|v| v.point.z)
            .fold(f64::NEG_INFINITY, f64::max);
        (max_y, max_z)
    };
    let (zy, zz) = max_yz(tee_z["id"].as_str().unwrap());
    let (yy, yz) = max_yz(tee_y["id"].as_str().unwrap());
    assert!(
        zz > 30.0 && zy < 12.0,
        "tangent_out=[0,0,1] should extend along +Z (got max_y={zy}, max_z={zz})"
    );
    assert!(
        yy > 30.0 && yz < 12.0,
        "tangent_out=[0,1,0] should extend along +Y (got max_y={yy}, max_z={yz})"
    );
}

#[test]
fn observe_routing_bom_uses_snapshotted_centerline_after_sketch3d_edits_and_replay() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();

    // 1. Create a 100 mm straight Sketch3D centerline.
    let sk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "evolving_run" }),
    );
    let sk_id = sk["id"].as_str().unwrap().to_owned();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [0.0, 0.0, 0.0], "end": [100.0, 0.0, 0.0] }),
    );

    // 2. Build a 100 mm pipe route (with steel density 7.85 g/cm3) and 100 mm wire harness on sk1.
    let p1 = call(
        &registry,
        &mut session,
        "doc.create_pipe_route",
        json!({
            "sketch_3d": sk_id,
            "spec": {
                "outer_diameter_mm": 20.0,
                "wall_thickness_mm": 2.0,
                "min_bend_radius_mm": 25.0,
                "material_density_g_cm3": 7.85
            }
        }),
    );
    let p1_id = p1["id"].as_str().unwrap().to_owned();
    let p1_expected_mass = p1["mass_kg"].as_f64().unwrap();

    // Build a second Sketch3D offset in Y for a non-clashing harness.
    let hsk = call(
        &registry,
        &mut session,
        "doc.create_sketch_3d",
        json!({ "name": "evolving_harness" }),
    );
    let hsk_id = hsk["id"].as_str().unwrap().to_owned();
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": hsk_id, "start": [0.0, 80.0, 0.0], "end": [100.0, 80.0, 0.0] }),
    );
    let h1 = call(
        &registry,
        &mut session,
        "doc.create_wire_harness",
        json!({
            "sketch_3d": hsk_id,
            "spec": {
                "wires": [{ "id": "W1", "outer_diameter_mm": 4.0, "strip_allowance_mm": 10.0 }],
                "jacket_thickness_mm": 1.0,
                "min_bend_radius_mm": 20.0
            }
        }),
    );
    let h1_id = h1["id"].as_str().unwrap().to_owned();

    // 3. Extend BOTH sketches by another 100 mm AFTER creating p1 and h1 (live sketches are now 200 mm!).
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": sk_id, "start": [100.0, 0.0, 0.0], "end": [200.0, 0.0, 0.0] }),
    );
    call(
        &registry,
        &mut session,
        "sketch3d.add_line",
        json!({ "id": hsk_id, "start": [100.0, 80.0, 0.0], "end": [200.0, 80.0, 0.0] }),
    );

    // 4. observe.routing_bom MUST still report 100 mm for p1 and h1 (matching their built 100 mm solids!).
    let bom_after_edit = call(&registry, &mut session, "observe.routing_bom", json!({}));
    assert_eq!(bom_after_edit["passed"], json!(true));
    assert!(
        (bom_after_edit["total_pipe_length_mm"].as_f64().unwrap() - 100.0).abs() <= 1e-4,
        "pipe BOM drifted after sketch edit: {bom_after_edit}"
    );
    assert_eq!(bom_after_edit["pipes"][0]["route_id"], json!(p1_id));
    assert!(
        (bom_after_edit["pipes"][0]["total_length_mm"]
            .as_f64()
            .unwrap()
            - 100.0)
            .abs()
            <= 1e-4
    );
    assert!(
        (bom_after_edit["pipes"][0]["mass_kg"].as_f64().unwrap() - p1_expected_mass).abs() <= 1e-6
    );
    assert_eq!(bom_after_edit["harnesses"][0]["harness_id"], json!(h1_id));
    assert!(
        (bom_after_edit["harnesses"][0]["centerline_length_mm"]
            .as_f64()
            .unwrap()
            - 100.0)
            .abs()
            <= 1e-4,
        "harness BOM drifted after sketch edit: {bom_after_edit}"
    );

    // 5. Save and replay into a fresh Session: p1 and h1 must STILL report 100 mm after replay!
    let saved_text = program::save(&session).to_text();
    let parsed = Document::parse(&saved_text).expect("parse .cadio document");
    let mut replayed =
        program::replay(&registry, &parsed).expect("replay edited-sketch routing document");
    let bom_replayed = call(&registry, &mut replayed, "observe.routing_bom", json!({}));
    assert_eq!(bom_replayed["passed"], json!(true));
    assert!(
        (bom_replayed["pipes"][0]["total_length_mm"]
            .as_f64()
            .unwrap()
            - 100.0)
            .abs()
            <= 1e-4,
        "pipe BOM drifted after replay: {bom_replayed}"
    );
    assert!(
        (bom_replayed["harnesses"][0]["centerline_length_mm"]
            .as_f64()
            .unwrap()
            - 100.0)
            .abs()
            <= 1e-4,
        "harness BOM drifted after replay: {bom_replayed}"
    );

    // 6. Create a second pipe p2 on the now-200 mm sketch, verify p1=100 mm & p2=200 mm, then undo p2.
    let p2 = call(
        &registry,
        &mut session,
        "doc.create_pipe_route",
        json!({
            "sketch_3d": sk_id,
            "spec": {
                "outer_diameter_mm": 16.0,
                "wall_thickness_mm": 2.0,
                "min_bend_radius_mm": 25.0
            }
        }),
    );
    let p2_id = p2["id"].as_str().unwrap().to_owned();
    let bom_both = call(
        &registry,
        &mut session,
        "observe.routing_bom",
        json!({ "route_ids": [p1_id, p2_id] }),
    );
    assert_eq!(bom_both["pipes"].as_array().unwrap().len(), 2);
    assert!((bom_both["pipes"][0]["total_length_mm"].as_f64().unwrap() - 100.0).abs() <= 1e-4);
    assert!((bom_both["pipes"][1]["total_length_mm"].as_f64().unwrap() - 200.0).abs() <= 1e-4);

    let undone = call(&registry, &mut session, "doc.undo", json!({}));
    assert_eq!(undone["changed"], json!(true));
    let bom_after_undo = call(&registry, &mut session, "observe.routing_bom", json!({}));
    assert_eq!(bom_after_undo["pipes"].as_array().unwrap().len(), 1);
    assert!(
        (bom_after_undo["pipes"][0]["total_length_mm"]
            .as_f64()
            .unwrap()
            - 100.0)
            .abs()
            <= 1e-4
    );
}

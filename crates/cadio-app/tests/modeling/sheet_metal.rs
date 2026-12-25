//! End-to-end session, `.cadio` persistence/replay, atomic undo/redo, read-only bend-table
//! observation, layered flat-pattern DXF export, and refusal tests for Wave 2A Track 2A-2
//! Sheet Metal MVP.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use cadio_app::agent::{Host, Request};
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_exchange::dxf::{DxfEntity, read_dxf_str};
use cadio_kernel::mass::volume;
use cadio_kernel::sheet_metal::{bend_allowance, bend_deduction, outside_setback};
use cadio_model::Document;
use serde_json::json;

use crate::support::TempDirGuard;

#[test]
fn sheet_metal_l_bracket_and_z_bracket_save_reload_undo_observe_and_export_dxf() {
    let tmp = TempDirGuard::new("sheet_metal_e2e");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Create 100 x 50 x 2 mm base flange (R_i = 3 mm, K = 0.40) and bend 90 deg Up L = 40 mm.
    let base = registry
        .call(
            "doc.sheet_base_flange",
            json!({
                "width_mm": 100.0,
                "height_mm": 50.0,
                "thickness_mm": 2.0,
                "k_factor": 0.40,
                "inside_radius_mm": 3.0,
                "name": "l_bracket"
            }),
            &mut session,
            &ui,
        )
        .expect("create base flange");
    let id = base.result["id"].as_str().expect("feature id").to_owned();
    assert_eq!(base.result["faces"], json!(6));

    let bent = registry
        .call(
            "doc.sheet_edge_flange",
            json!({
                "id": id,
                "bend_id": "up_wing",
                "edge": "pos_x",
                "angle_deg": 90.0,
                "length_mm": 40.0,
                "direction": "up"
            }),
            &mut session,
            &ui,
        )
        .expect("add 90-deg upward edge flange");
    let expected_l_vol = 13_000.0 + 200.0 * PI;
    let bent_vol = bent.result["volume"].as_f64().expect("volume");
    assert!(
        (bent_vol - expected_l_vol).abs() <= 1e-2,
        "L-bracket volume {bent_vol} != exact {expected_l_vol}"
    );

    // 2. Verify read-only `observe.sheet_metal` matches closed-form OSSB / BA / BD and leaves
    //    revision, undo depth, and dirty flags untouched.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let dirty_before = session.is_dirty();
    let report = registry
        .call(
            "observe.sheet_metal",
            json!({ "id": id }),
            &mut session,
            &ui,
        )
        .expect("observe L-bracket sheet metal")
        .result;
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(session.is_dirty(), dirty_before);

    let expected_ossb = outside_setback(90.0, 3.0, 2.0);
    let expected_ba = bend_allowance(90.0, 3.0, 2.0, 0.40);
    let expected_bd = bend_deduction(90.0, 3.0, 2.0, 0.40);
    let expected_flat_len = 100.0 + 40.0 - expected_bd;
    assert_eq!(report["bend_count"], json!(1));
    assert!(
        (report["flat_width_mm"].as_f64().unwrap() - expected_flat_len).abs() <= 1e-6,
        "unfolded width mismatch: {report}"
    );
    let bend0 = &report["bends"][0];
    assert_eq!(bend0["bend_id"], json!("up_wing"));
    assert_eq!(bend0["direction"], json!("up"));
    assert!((bend0["outside_setback_mm"].as_f64().unwrap() - expected_ossb).abs() <= 1e-9);
    assert!((bend0["bend_allowance_mm"].as_f64().unwrap() - expected_ba).abs() <= 1e-9);
    assert!((bend0["bend_deduction_mm"].as_f64().unwrap() - expected_bd).abs() <= 1e-9);

    // 3. Add a second Down bend on `neg_x` to make a Z-bracket and apply Rectangular corner relief.
    registry
        .call(
            "doc.sheet_edge_flange",
            json!({
                "id": id,
                "bend_id": "down_wing",
                "edge": "neg_x",
                "angle_deg": 90.0,
                "length_mm": 35.0,
                "direction": "down"
            }),
            &mut session,
            &ui,
        )
        .expect("add downward edge flange");
    registry
        .call(
            "doc.sheet_corner_relief",
            json!({
                "id": id,
                "kind": "rectangular",
                "width_mm": 2.0,
                "depth_mm": 4.0
            }),
            &mut session,
            &ui,
        )
        .expect("apply rectangular corner relief");

    let z_report = registry
        .call(
            "observe.sheet_metal",
            json!({ "id": id }),
            &mut session,
            &ui,
        )
        .expect("observe Z-bracket")
        .result;
    assert_eq!(z_report["bend_count"], json!(2));
    assert_eq!(z_report["relief_count"], json!(4));
    let expected_z_len = 100.0 + 40.0 + 35.0 - 2.0 * expected_bd;
    assert!(
        (z_report["flat_width_mm"].as_f64().unwrap() - expected_z_len).abs() <= 1e-6,
        "Z-bracket flat span mismatch: {z_report}"
    );

    // 4. Save `.cadio`, reload/replay into a clean session, and verify bit-identical solid & bend table.
    let saved_text = program::save(&session).to_text();
    let parsed_doc = Document::parse(&saved_text).expect("parse saved .cadio");
    let replayed = program::replay(&registry, &parsed_doc).expect("replay sheet metal .cadio");
    let orig_body = session
        .document_feature(&id)
        .and_then(|f| f.body.as_deref())
        .expect("orig body");
    let rep_body = replayed
        .document_feature(&id)
        .and_then(|f| f.body.as_deref())
        .expect("replayed body");
    assert_eq!(
        orig_body.shells[0].faces.len(),
        rep_body.shells[0].faces.len()
    );
    assert!((volume(orig_body) - volume(rep_body)).abs() <= 1e-9);
    let replayed_report = replayed
        .observe_sheet_metal(Some(&id))
        .expect("observe replayed sheet metal");
    assert_eq!(replayed_report.bends.len(), 2);
    assert!((replayed_report.flat_width_mm - expected_z_len).abs() <= 1e-6);

    // 5. Export flat pattern DXF R12 and verify all 5 layers, 7-bit ASCII, AC1009, and exact span.
    let dxf_path = tmp.path("z_bracket_flat.dxf");
    let exported = registry
        .call(
            "doc.export_flat_pattern_dxf",
            json!({ "id": id, "path": dxf_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export Z-bracket flat pattern DXF")
        .result;
    assert_eq!(exported["bend_count"], json!(2));
    assert_eq!(exported["relief_count"], json!(4));
    let dxf_text = std::fs::read_to_string(&dxf_path).expect("read exported dxf");
    assert!(dxf_text.is_ascii());
    assert!(dxf_text.contains("AC1009"));
    let parsed_dxf = read_dxf_str(&dxf_text).expect("parse exported DXF R12");
    let entity_layers: BTreeSet<&str> = parsed_dxf.entities.iter().map(|e| e.layer()).collect();
    for required in ["OUTER_CUT", "RELIEF_CUT", "BEND_UP", "BEND_DOWN"] {
        assert!(
            entity_layers.contains(required),
            "missing DXF layer `{required}` in {entity_layers:?}"
        );
    }
    assert!(dxf_text.contains("DIMENSIONS"));

    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for e in &parsed_dxf.entities {
        if e.layer() == "OUTER_CUT"
            && let DxfEntity::Line { start, end, .. } = *e
        {
            min_x = min_x.min(start[0]).min(end[0]);
            max_x = max_x.max(start[0]).max(end[0]);
        }
    }
    assert!(
        ((max_x - min_x) - expected_z_len).abs() <= 1e-3,
        "DXF outer span {} != expected {expected_z_len}",
        max_x - min_x
    );

    // 6. Atomic undo / redo reverses corner relief -> down bend -> up bend cleanly.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo relief");
    let after_undo_relief = session
        .observe_sheet_metal(Some(&id))
        .expect("observe after undo relief");
    assert_eq!(after_undo_relief.relief_count, 0);

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo down wing");
    let after_undo_down = session
        .observe_sheet_metal(Some(&id))
        .expect("observe after undo down wing");
    assert_eq!(after_undo_down.bend_count, 1);

    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo down wing");
    let after_redo = session
        .observe_sheet_metal(Some(&id))
        .expect("observe after redo");
    assert_eq!(after_redo.bend_count, 2);
}

#[test]
fn non_sheet_and_non_developable_bodies_and_out_of_scope_paths_refuse_without_partial_dxf() {
    let tmp = TempDirGuard::new("sheet_metal_refusal");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Torus (doubly curved non-developable) must refuse observe.sheet_metal & DXF export with
    //    exact diagnostic and zero partial file written.
    let torus = registry
        .call(
            "doc.torus",
            json!({ "major_radius": 20.0, "minor_radius": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("create torus");
    let tid = torus.result["id"].as_str().unwrap().to_owned();
    let bad_path = tmp.path("torus_flat.dxf");
    let obs_err = registry
        .call(
            "observe.sheet_metal",
            json!({ "id": tid }),
            &mut session,
            &ui,
        )
        .expect_err("torus must refuse observe.sheet_metal");
    assert!(
        obs_err.to_string().contains("non-developable") && obs_err.to_string().contains("toroidal"),
        "unexpected torus refusal: {obs_err}"
    );
    let exp_err = registry
        .call(
            "doc.export_flat_pattern_dxf",
            json!({ "id": tid, "path": bad_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect_err("torus must refuse flat-pattern DXF export");
    assert!(exp_err.to_string().contains("non-developable"));
    assert!(
        !bad_path.exists(),
        "refused DXF export must not leave a partial file on disk"
    );

    // 2. Host channel allow_paths enforcement on `doc.export_flat_pattern_dxf`.
    let mut host = Host::new();
    let created = host.call(Request {
        id: "doc.sheet_base_flange".to_owned(),
        params: json!({
            "width_mm": 80.0,
            "height_mm": 40.0,
            "thickness_mm": 2.0
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(created.ok, "{created:?}");
    let escaped = tmp.path("escaped.dxf");
    let denied = host.call(Request {
        id: "doc.export_flat_pattern_dxf".to_owned(),
        params: json!({ "path": escaped.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!denied.ok, "unscoped path must be refused by policy");
    assert!(
        !escaped.exists(),
        "denied path export must write zero files"
    );
}

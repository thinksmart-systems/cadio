//! End-to-end session tests for Wave 4 Track 4C Semantic MBD/PMI:
//! `doc.add_datum_feature`, `doc.add_fcf`, read-only `observe.pmi_validate`,
//! atomic undo/redo, `.cadio` save/replay, SVG/PDF/DXF sheet PMI projection,
//! STEP AP242 PMI round-trip, and negative-control refusals.

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_exchange::{LAYER_GDT, read_step_with_semantic_pmi};
use cadio_model::{
    Body, MaterialCondition, PmiStandard, SemanticGdtKind, Sense, SurfaceDef, Vector3,
};
use serde_json::json;

use crate::support::TempDirGuard;

fn find_planar_face(body: &Body, dir: Vector3) -> u64 {
    let unit = dir.normalized().unwrap();
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| {
            let Some(SurfaceDef::Plane { normal, .. }) = body.surface(f.surface) else {
                return false;
            };
            let n = if f.sense == Sense::Reversed {
                *normal * -1.0
            } else {
                *normal
            };
            n.normalized().is_some_and(|v| v.dot(unit) > 0.999)
        })
        .map(|f| f.id.value())
        .expect("planar face")
}

fn find_cylindrical_face(body: &Body) -> u64 {
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .map(|f| f.id.value())
        .expect("cylindrical face")
}

#[test]
fn semantic_mbd_pmi_session_undo_replay_sheet_export_and_step_ap242_roundtrip() {
    let tmp = TempDirGuard::new("wave4c_mbd_pmi");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Build a 40x30x10 mm plate with a centered R=5 mm through hole.
    let box_out = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("create plate");
    let plate_id = box_out.result["id"].as_str().unwrap().to_owned();
    let hole_out = registry
        .call(
            "doc.cut_hole",
            json!({ "id": plate_id, "radius": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("cut bore");
    let body_id = hole_out.result["id"].as_str().unwrap().to_owned();
    let body = session
        .document_feature(&body_id)
        .and_then(|f| f.body.as_ref())
        .expect("live holed body")
        .clone();

    let bot_face = find_planar_face(&body, Vector3::new(0.0, 0.0, -1.0));
    let top_face = find_planar_face(&body, Vector3::new(0.0, 0.0, 1.0));
    let bore_face = find_cylindrical_face(&body);

    // 2. Attach semantic datums A (plane) and B (axis).
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": body_id,
                "face_id": bot_face,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("add datum A");
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_b",
                "label": "B",
                "body_id": body_id,
                "face_id": bore_face,
                "datum_kind": "axis"
            }),
            &mut session,
            &ui,
        )
        .expect("add datum B");

    // 3. Attach FCFs across ISO 1101, ASME Y14.5, and GB/T 1182.
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_flat",
                "standard": "iso1101",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.05,
                "body_id": body_id,
                "face_id": bot_face
            }),
            &mut session,
            &ui,
        )
        .expect("add flatness FCF");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_para",
                "standard": "iso1101",
                "characteristic": { "kind": "parallelism" },
                "tolerance_mm": 0.04,
                "datum_frame": [{ "label": "A" }],
                "body_id": body_id,
                "face_id": top_face
            }),
            &mut session,
            &ui,
        )
        .expect("add parallelism FCF");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_pos",
                "standard": "asme_y14_5",
                "characteristic": { "kind": "position" },
                "diameter_zone": true,
                "tolerance_mm": 0.12,
                "material_condition": "mmc",
                "datum_frame": [{ "label": "A" }, { "label": "B", "modifier": "mmc" }],
                "body_id": body_id,
                "face_id": bore_face
            }),
            &mut session,
            &ui,
        )
        .expect("add position FCF");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_runout",
                "standard": "gb_t_1182",
                "characteristic": { "kind": "runout", "total": true },
                "tolerance_mm": 0.03,
                "datum_frame": [{ "label": "B" }],
                "body_id": body_id,
                "face_id": bore_face
            }),
            &mut session,
            &ui,
        )
        .expect("add runout FCF");

    // 4. Read-only observe.pmi_validate must pass with zero revision/undo mutation.
    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
    );
    let obs = registry
        .call("observe.pmi_validate", json!({}), &mut session, &ui)
        .expect("observe.pmi_validate");
    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
    );
    assert_eq!(
        before, after,
        "observe.pmi_validate must be strictly read-only"
    );
    assert_eq!(obs.result["valid"], json!(true));
    assert_eq!(obs.result["datums"].as_array().unwrap().len(), 2);
    assert_eq!(obs.result["frames"].as_array().unwrap().len(), 4);

    // 5. Atomic undo / redo removes and restores the last FCF cleanly.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo fcf_runout");
    assert_eq!(session.pmi_model().frames.len(), 3);
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo fcf_runout");
    assert_eq!(session.pmi_model().frames.len(), 4);

    // 6. Export STEP AP242 and verify semantic PMI round-trips back from the exported file.
    let step_path = tmp.path("plate_ap242_pmi.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_path.display().to_string(), "id": body_id }),
            &mut session,
            &ui,
        )
        .expect("export STEP AP242 with PMI");
    let (_, _, pmi_back) = read_step_with_semantic_pmi(&step_path).expect("read STEP AP242 PMI");
    assert_eq!(pmi_back.datums.len(), 2);
    assert_eq!(pmi_back.frames.len(), 4);
    let pos_back = pmi_back
        .frames
        .iter()
        .find(|f| f.id == "fcf_pos")
        .expect("fcf_pos in STEP");
    assert_eq!(pos_back.standard, PmiStandard::AsmeY14_5);
    assert_eq!(pos_back.characteristic, SemanticGdtKind::Position);
    assert!(pos_back.diameter_zone);
    assert_eq!(pos_back.material_condition, MaterialCondition::Mmc);
    assert_eq!(pos_back.datum_frame.len(), 2);

    // 7. Create a production drawing sheet and verify SVG, PDF, and DXF include projected PMI.
    registry
        .call(
            "doc.create_drawing_sheet",
            json!({ "name": "mbd_sheet", "size": "a4" }),
            &mut session,
            &ui,
        )
        .expect("create sheet");
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "mbd_sheet",
                "view": "front",
                "kind": "orthographic",
                "direction": "front",
                "origin_mm": [100.0, 100.0],
                "scale": 1.0
            }),
            &mut session,
            &ui,
        )
        .expect("add front view");

    let svg_path = tmp.path("mbd_sheet.svg");
    let pdf_path = tmp.path("mbd_sheet.pdf");
    let dxf_path = tmp.path("mbd_sheet.dxf");
    for path in [&svg_path, &pdf_path, &dxf_path] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": "mbd_sheet", "path": path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export drawing sheet with PMI");
    }
    let svg_text = std::fs::read_to_string(&svg_path).unwrap();
    assert!(
        svg_text.contains("id=\"pmi-gdt\""),
        "SVG must render pmi-gdt layer"
    );
    assert!(svg_text.contains("0.12"));
    let pdf_bytes = std::fs::read(&pdf_path).unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF-1.4\n"));
    let dxf_text = std::fs::read_to_string(&dxf_path).unwrap();
    assert!(dxf_text.is_ascii());
    assert!(dxf_text.contains(&format!("8\n{LAYER_GDT}\n")));

    // 8. Save .cadio and replay in a fresh session -> all datums & FCFs preserved.
    let doc_path = tmp.path("mbd_pmi.cadio");
    registry
        .call(
            "doc.save",
            json!({ "path": doc_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("save .cadio");
    let mut replayed = Session::new();
    registry
        .call(
            "doc.open",
            json!({ "path": doc_path.display().to_string() }),
            &mut replayed,
            &ui,
        )
        .expect("open .cadio");
    assert_eq!(replayed.pmi_model().datums.len(), 2);
    assert_eq!(replayed.pmi_model().frames.len(), 4);
    let obs_replayed = registry
        .call("observe.pmi_validate", json!({}), &mut replayed, &ui)
        .expect("validate replayed PMI");
    assert_eq!(obs_replayed.result["valid"], json!(true));
}

#[test]
fn semantic_mbd_pmi_refuses_invalid_payloads_with_zero_mutation_and_reports_semantic_violations() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let box_out = registry
        .call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("create box");
    let body_id = box_out.result["id"].as_str().unwrap().to_owned();
    let body = session
        .document_feature(&body_id)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let top_face = find_planar_face(&body, Vector3::new(0.0, 0.0, 1.0));

    // Invalid tolerance_mm must fail with zero revision / undo mutation.
    let before = (session.revision(), session.undo_depth());
    let err = registry
        .call(
            "doc.add_fcf",
            json!({
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.0,
                "body_id": body_id,
                "face_id": top_face
            }),
            &mut session,
            &ui,
        )
        .expect_err("zero tolerance must refuse");
    assert!(!err.to_string().is_empty());
    assert_eq!((session.revision(), session.undo_depth()), before);

    // Attach semantically illegal FCF (cylindricity on a planar face) and verify observe.pmi_validate catches it.
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "bad_cyl_on_plane",
                "characteristic": { "kind": "cylindricity" },
                "tolerance_mm": 0.05,
                "body_id": body_id,
                "face_id": top_face
            }),
            &mut session,
            &ui,
        )
        .expect("record FCF for live B-Rep audit");
    let report = registry
        .call("observe.pmi_validate", json!({}), &mut session, &ui)
        .expect("validate PMI");
    assert_eq!(report.result["valid"], json!(false));
    let violations = report.result["violations"].as_array().unwrap();
    assert!(violations.iter().any(|v| {
        v["entity_id"] == json!("bad_cyl_on_plane")
            && v["kind"] == json!("incompatible_target_geometry")
    }));
}

//! End-to-end session tests for Wave 4 Track 4C Semantic MBD/PMI:
//! `doc.add_datum_feature`, `doc.add_fcf`, read-only `observe.pmi_validate`,
//! atomic undo/redo, `.cadio` save/replay, SVG/PDF/DXF sheet PMI projection,
//! STEP AP242 PMI round-trip, and negative-control refusals.

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_design::prelude::*;
use cadio_design::{Manifest, emit};
use cadio_exchange::{LAYER_GDT, read_step_with_semantic_pmi};
use cadio_model::{
    Body, MaterialCondition, PmiStandard, SemanticGdtKind, Sense, SurfaceDef, Unit, Vector3,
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

#[test]
fn pmi_refuses_unknown_anchors_upfront_with_zero_mutation() {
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
    let before = (session.revision(), session.undo_depth());

    // 1. Unknown face_id on doc.add_datum_feature must be refused atomically.
    let err = registry
        .call(
            "doc.add_datum_feature",
            json!({
                "label": "A",
                "body_id": body_id,
                "face_id": 999_999,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect_err("unknown face_id must refuse upfront");
    assert!(err.to_string().contains("anchor"), "unexpected err: {err}");
    assert_eq!((session.revision(), session.undo_depth()), before);

    // 2. Unknown anchor_id on doc.add_datum_feature must be refused atomically.
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "label": "A",
                "body_id": body_id,
                "anchor_id": "nonexistent_named_anchor",
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect_err("unknown anchor_id must refuse upfront");
    assert_eq!((session.revision(), session.undo_depth()), before);

    // 3. Unknown face_id on doc.add_fcf must be refused atomically.
    registry
        .call(
            "doc.add_fcf",
            json!({
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.05,
                "body_id": body_id,
                "face_id": 999_999
            }),
            &mut session,
            &ui,
        )
        .expect_err("unknown FCF face_id must refuse upfront");
    assert_eq!((session.revision(), session.undo_depth()), before);

    // 4. Selector that resolves to zero faces (cylinder on a plain box) must refuse atomically.
    registry
        .call(
            "doc.add_fcf",
            json!({
                "characteristic": { "kind": "cylindricity" },
                "tolerance_mm": 0.05,
                "body_id": body_id,
                "selector": { "kind": "surface_kind", "surface": "cylinder" }
            }),
            &mut session,
            &ui,
        )
        .expect_err("empty selector match must refuse upfront");
    assert_eq!((session.revision(), session.undo_depth()), before);
    assert!(session.pmi_model().is_empty());
}

#[test]
fn pmi_honors_feature_placement_and_filters_single_part_step_export() {
    let tmp = TempDirGuard::new("wave4c_pmi_placement_and_step_filter");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let body_a = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("create body A")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_b = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("create body B")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Tilt body_b by 15 degrees about X and translate it in X.
    registry
        .call(
            "doc.place",
            json!({ "id": body_b, "x": 100.0, "y": 0.0, "z": 0.0, "tilt": 15.0 }),
            &mut session,
            &ui,
        )
        .expect("place body B with 15-degree tilt");

    let raw_a = session
        .document_feature(&body_a)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let raw_b = session
        .document_feature(&body_b)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let a_bot = find_planar_face(&raw_a, Vector3::new(0.0, 0.0, -1.0));
    let b_bot = find_planar_face(&raw_b, Vector3::new(0.0, 0.0, -1.0));
    let b_top = find_planar_face(&raw_b, Vector3::new(0.0, 0.0, 1.0));

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": body_a,
                "face_id": a_bot,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("datum A on body_a");
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_b",
                "label": "B",
                "body_id": body_b,
                "face_id": b_bot,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("datum B on body_b");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_a_flat",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.05,
                "body_id": body_a,
                "face_id": a_bot
            }),
            &mut session,
            &ui,
        )
        .expect("flatness on body_a");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_b_para_to_a",
                "characteristic": { "kind": "parallelism" },
                "tolerance_mm": 0.05,
                "datum_frame": [{ "label": "A" }],
                "body_id": body_b,
                "face_id": b_top
            }),
            &mut session,
            &ui,
        )
        .expect("parallelism on tilted body_b referencing datum A on body_a");

    // 1. Live observe.pmi_validate must evaluate body_b using its 15-degree placement,
    //    detecting real parallelism deviation > 1.0 mm (out_of_tolerance).
    let report = registry
        .call("observe.pmi_validate", json!({}), &mut session, &ui)
        .expect("observe.pmi_validate");
    assert_eq!(report.result["valid"], json!(false));
    let b_eval = report.result["frames"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["frame_id"] == json!("fcf_b_para_to_a"))
        .expect("fcf_b_para_to_a evaluation");
    assert_eq!(b_eval["status"], json!("out_of_tolerance"));
    let dev = b_eval["measured_deviation_mm"].as_f64().unwrap();
    assert!(
        dev > 1.0,
        "15-degree tilted face must report real parallelism deviation > 1.0mm, got {dev}"
    );

    // 2. Single-part STEP export of body_a must NOT leak body_b's FCF or unrelated datum_b.
    let step_a = tmp.path("only_body_a.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_a.display().to_string(), "id": body_a }),
            &mut session,
            &ui,
        )
        .expect("export body_a STEP");
    let (_, _, pmi_a) = read_step_with_semantic_pmi(&step_a).expect("read body_a STEP PMI");
    assert_eq!(
        pmi_a
            .frames
            .iter()
            .map(|f| f.id.as_str())
            .collect::<Vec<_>>(),
        vec!["fcf_a_flat"]
    );
    assert_eq!(
        pmi_a
            .datums
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        vec!["datum_a"]
    );

    // 3. Single-part STEP export of body_b keeps fcf_b_para_to_a, datum_b, and referenced datum_a,
    //    while excluding body_a's fcf_a_flat.
    let step_b = tmp.path("only_body_b.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_b.display().to_string(), "id": body_b }),
            &mut session,
            &ui,
        )
        .expect("export body_b STEP");
    let (_, _, pmi_b) = read_step_with_semantic_pmi(&step_b).expect("read body_b STEP PMI");
    assert_eq!(
        pmi_b
            .frames
            .iter()
            .map(|f| f.id.as_str())
            .collect::<Vec<_>>(),
        vec!["fcf_b_para_to_a"]
    );
    assert_eq!(pmi_b.datums.len(), 2);
}

#[test]
fn pmi_dsl_replay_preserves_custom_ids_and_auto_ids_never_collide() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    // 1. Lower a cadio-design Part with custom datum & FCF IDs and replay into a live Session.
    let part = Part::new("bracket")
        .box_("plate", 40.0.mm(), 30.0.mm(), 5.0.mm(), 5.0.mm())
        .datum_feature(
            "custom_datum_a",
            Datum::plane('A').on_faces("plate", faces().bottom()),
        )
        .feature_control_frame(
            "custom_top_flat",
            Fcf::flatness(0.05.mm()).on_faces("plate", faces().top()),
        );
    let manifest = Manifest::parse("[project]\nname = \"bracket\"\nunits = \"mm\"\n").unwrap();
    let doc = emit(&[part], &manifest);
    let replayed = program::replay(&registry, &doc).expect("replay DSL PMI document");
    assert_eq!(
        replayed
            .pmi_model()
            .datums
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        vec!["bracket/custom_datum_a"]
    );
    assert_eq!(
        replayed
            .pmi_model()
            .frames
            .iter()
            .map(|f| f.id.as_str())
            .collect::<Vec<_>>(),
        vec!["bracket/custom_top_flat"]
    );

    // 2. Auto-generated FCF IDs must skip over pre-existing explicit `fcf_2` without collision.
    let mut session = Session::new();
    let body_id = registry
        .call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("create box")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body = session
        .document_feature(&body_id)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let top_face = find_planar_face(&body, Vector3::new(0.0, 0.0, 1.0));

    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_2",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.05,
                "body_id": body_id,
                "face_id": top_face
            }),
            &mut session,
            &ui,
        )
        .expect("explicit fcf_2");
    let auto_1 = registry
        .call(
            "doc.add_fcf",
            json!({
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.06,
                "body_id": body_id,
                "face_id": top_face
            }),
            &mut session,
            &ui,
        )
        .expect("first auto FCF");
    let auto_2 = registry
        .call(
            "doc.add_fcf",
            json!({
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.07,
                "body_id": body_id,
                "face_id": top_face
            }),
            &mut session,
            &ui,
        )
        .expect("second auto FCF");
    assert_eq!(auto_1.result["id"], json!("fcf_1"));
    assert_eq!(auto_2.result["id"], json!("fcf_3"));
    assert_eq!(session.pmi_model().frames.len(), 3);
}

#[test]
fn pmi_validate_converts_inch_document_geometry_to_millimetres() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.set_units(Unit::Inch);

    // Two 1.0 x 1.0 x 0.5 inch blocks; body_b is tilted by 0.5 degrees about X.
    // Across the 1.0 in top face, projected Z spread is 1.0 * sin(0.5 deg) ~= 0.008727 in.
    // In document units 0.008727 < 0.05, but in millimetres it is 0.008727 * 25.4 ~= 0.22166 mm,
    // which MUST fail a 0.05 mm parallelism tolerance.
    let body_a = registry
        .call(
            "doc.create_body",
            json!({ "width": 1.0, "height": 1.0, "below": 0.25, "above": 0.25 }),
            &mut session,
            &ui,
        )
        .expect("create inch body_a")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_b = registry
        .call(
            "doc.create_body",
            json!({ "width": 1.0, "height": 1.0, "below": 0.25, "above": 0.25 }),
            &mut session,
            &ui,
        )
        .expect("create inch body_b")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": body_b, "x": 3.0, "y": 0.0, "z": 0.0, "tilt": 0.5 }),
            &mut session,
            &ui,
        )
        .expect("tilt inch body_b by 0.5 degrees");

    let raw_a = session
        .document_feature(&body_a)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let raw_b = session
        .document_feature(&body_b)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let a_bot = find_planar_face(&raw_a, Vector3::new(0.0, 0.0, -1.0));
    let b_top = find_planar_face(&raw_b, Vector3::new(0.0, 0.0, 1.0));

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": body_a,
                "face_id": a_bot,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("datum A");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_inch_para",
                "characteristic": { "kind": "parallelism" },
                "tolerance_mm": 0.05,
                "datum_frame": [{ "label": "A" }],
                "body_id": body_b,
                "face_id": b_top
            }),
            &mut session,
            &ui,
        )
        .expect("parallelism FCF on inch body");

    let report = registry
        .call("observe.pmi_validate", json!({}), &mut session, &ui)
        .expect("validate inch PMI");
    assert_eq!(report.result["valid"], json!(false));
    let eval = report.result["frames"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["frame_id"] == json!("fcf_inch_para"))
        .expect("fcf_inch_para eval");
    assert_eq!(eval["status"], json!("out_of_tolerance"));
    let expected_mm = 1.0_f64 * 0.5_f64.to_radians().sin() * 25.4;
    let measured_mm = eval["measured_deviation_mm"].as_f64().unwrap();
    assert!(
        (measured_mm - expected_mm).abs() < 1e-3,
        "inch deviation must be scaled to mm (~{expected_mm:.5} mm), got {measured_mm:.5} mm"
    );
}

#[test]
fn sheet_pmi_projection_excludes_hidden_bodies_and_keeps_alignment() {
    let tmp = TempDirGuard::new("wave4c_pmi_hidden_body_sheet");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let body_vis = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("visible body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let vis_raw = session
        .document_feature(&body_vis)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let vis_bot = find_planar_face(&vis_raw, Vector3::new(0.0, 0.0, -1.0));

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_vis",
                "label": "A",
                "body_id": body_vis,
                "face_id": vis_bot,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("visible datum A");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_vis_flat",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.05,
                "body_id": body_vis,
                "face_id": vis_bot
            }),
            &mut session,
            &ui,
        )
        .expect("visible flatness FCF");

    registry
        .call(
            "doc.create_drawing_sheet",
            json!({ "name": "vis_sheet", "size": "a4" }),
            &mut session,
            &ui,
        )
        .expect("create sheet");
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "vis_sheet",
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

    // Baseline export with only body_vis in the document.
    let svg_baseline_path = tmp.path("baseline.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "vis_sheet", "path": svg_baseline_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export baseline sheet");
    let svg_baseline = std::fs::read_to_string(&svg_baseline_path).unwrap();
    assert!(svg_baseline.contains("0.05"));

    // Add a distant second body with its own datum & distinct FCF (0.77 mm), then hide it!
    let body_hidden = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("second body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": body_hidden, "x": -150.0, "y": 0.0, "z": -80.0 }),
            &mut session,
            &ui,
        )
        .expect("place distant second body");
    let hid_raw = session
        .document_feature(&body_hidden)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let hid_bot = find_planar_face(&hid_raw, Vector3::new(0.0, 0.0, -1.0));
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_hid",
                "label": "Z",
                "body_id": body_hidden,
                "face_id": hid_bot,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("hidden datum Z");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_hid_flat",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.77,
                "body_id": body_hidden,
                "face_id": hid_bot
            }),
            &mut session,
            &ui,
        )
        .expect("hidden FCF 0.77");
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": body_hidden, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide second body");

    // 1. Sheet export with hidden second body must match the single-body baseline byte-for-byte
    //    (zero hidden PMI annotations and zero view-offset skew!).
    let svg_with_hidden_path = tmp.path("with_hidden.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "vis_sheet", "path": svg_with_hidden_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export sheet with hidden body");
    let svg_with_hidden = std::fs::read_to_string(&svg_with_hidden_path).unwrap();
    assert!(
        !svg_with_hidden.contains("0.77"),
        "hidden body FCF must not appear on exported sheet"
    );
    assert_eq!(
        svg_with_hidden, svg_baseline,
        "hidden body must not skew visible PMI sheet alignment or emit annotations"
    );

    // 2. observe.pmi_validate still validates all non-suppressed active bodies (including hidden).
    let obs = registry
        .call("observe.pmi_validate", json!({}), &mut session, &ui)
        .expect("observe.pmi_validate");
    assert_eq!(obs.result["valid"], json!(true));
    assert_eq!(obs.result["frames"].as_array().unwrap().len(), 2);
}

#[test]
fn detail_view_pmi_inherits_parent_top_projection_and_clips_to_crop() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Two distinct bodies separated in Y (visible as distinct Y positions in Top view,
    // whereas they would overlap in Front view!).
    let body_near = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("near body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_far = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("far body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": body_far, "x": 0.0, "y": 60.0, "z": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("place far body at y=+60");

    let near_raw = session
        .document_feature(&body_near)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let far_raw = session
        .document_feature(&body_far)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let near_top = find_planar_face(&near_raw, Vector3::new(0.0, 0.0, 1.0));
    let far_top = find_planar_face(&far_raw, Vector3::new(0.0, 0.0, 1.0));

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_near",
                "label": "A",
                "body_id": body_near,
                "face_id": near_top,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("datum_near");
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_far",
                "label": "B",
                "body_id": body_far,
                "face_id": far_top,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("datum_far");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_near",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.04,
                "body_id": body_near,
                "face_id": near_top
            }),
            &mut session,
            &ui,
        )
        .expect("fcf_near");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_far",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.09,
                "body_id": body_far,
                "face_id": far_top
            }),
            &mut session,
            &ui,
        )
        .expect("fcf_far");

    registry
        .call(
            "doc.create_drawing_sheet",
            json!({ "name": "detail_sheet", "size": "a4" }),
            &mut session,
            &ui,
        )
        .expect("create sheet");
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "detail_sheet",
                "view": "top_parent",
                "kind": "orthographic",
                "direction": "top",
                "origin_mm": [20.0, 20.0],
                "scale": 1.0
            }),
            &mut session,
            &ui,
        )
        .expect("add top parent view");
    // Detail view crops ONLY around body_far (y = +60 in Top view), excluding body_near (y = 0)!
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "detail_sheet",
                "view": "detail_far",
                "kind": "detail",
                "parent": "top_parent",
                "crop_center_mm": [0.0, 60.0],
                "crop_radius_mm": 15.0,
                "origin_mm": [150.0, 60.0],
                "scale": 2.0
            }),
            &mut session,
            &ui,
        )
        .expect("add detail view of top parent");

    let resolved = session
        .resolve_drawing_sheet("detail_sheet", false)
        .expect("resolve detail sheet");
    let projected = session.projected_pmi_for_resolved_sheet("detail_sheet", &resolved.sheet);
    let detail_pmi = projected
        .iter()
        .find(|v| v.view_name == "detail_far")
        .expect("detail_far must receive projected PMI from Top parent");
    let datum_ids: Vec<&str> = detail_pmi
        .datums
        .iter()
        .map(|d| d.datum_id.as_str())
        .collect();
    assert_eq!(
        datum_ids,
        vec!["datum_far"],
        "detail view must inherit Top projection and clip out-of-crop datum_near"
    );
    let frame_ids: Vec<&str> = detail_pmi
        .frames
        .iter()
        .map(|f| f.frame_id.as_str())
        .collect();
    assert_eq!(
        frame_ids,
        vec!["fcf_far"],
        "detail view must inherit Top projection and clip out-of-crop fcf_near"
    );

    // Anchors must land strictly inside the detail view's resolved sheet footprint, and
    // datum flags + FCF callout boxes must stay cleanly placed around the detail view on sheet.
    let detail_view_bounds = resolved
        .sheet
        .views
        .iter()
        .find(|v| v.name == "detail_far")
        .expect("detail_far view")
        .bounds_mm;
    let anchor = detail_pmi.frames[0].anchor_2d;
    assert!(
        anchor[0] >= detail_view_bounds.0[0] - 1.0
            && anchor[0] <= detail_view_bounds.1[0] + 1.0
            && anchor[1] >= detail_view_bounds.0[1] - 1.0
            && anchor[1] <= detail_view_bounds.1[1] + 1.0,
        "detail PMI anchor {anchor:?} must align inside detail view bounds {detail_view_bounds:?}"
    );
    let datum_anchor = detail_pmi.datums[0].anchor_2d;
    assert!(
        datum_anchor[0] >= detail_view_bounds.0[0] - 1.0
            && datum_anchor[0] <= detail_view_bounds.1[0] + 1.0
            && datum_anchor[1] >= detail_view_bounds.0[1] - 1.0
            && datum_anchor[1] <= detail_view_bounds.1[1] + 1.0,
        "detail datum anchor {datum_anchor:?} must align inside detail view bounds {detail_view_bounds:?}"
    );
    let [sheet_w, sheet_h] = resolved.sheet.size_mm;
    let datum_pos = detail_pmi.datums[0].flag_pos_2d;
    assert!(
        datum_pos[0] > 0.0
            && datum_pos[0] < sheet_w
            && datum_pos[1] > 0.0
            && datum_pos[1] < sheet_h,
        "detail datum flag {datum_pos:?} must stay on sheet ({sheet_w}x{sheet_h})"
    );
    let fcf_origin = detail_pmi.frames[0].box_origin_2d;
    assert!(
        fcf_origin[0] > detail_view_bounds.1[0]
            && fcf_origin[0] + detail_pmi.frames[0].width_mm < sheet_w
            && fcf_origin[1] > 0.0
            && fcf_origin[1] < sheet_h,
        "detail FCF box {fcf_origin:?} must stay beside detail view on sheet ({sheet_w}x{sheet_h})"
    );
}

#[test]
fn broken_orthographic_view_remaps_pmi_anchors_across_break_gap() {
    let tmp = TempDirGuard::new("mbd_pmi_broken_view");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Long 180 mm beam (x in [-90, +90]) with two end bosses at x = -80 and x = +80.
    let _beam = registry
        .call(
            "doc.create_body",
            json!({ "width": 180.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("beam");
    let body_left = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("left boss")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": body_left, "x": -80.0, "y": 0.0, "z": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("place left boss");
    let body_right = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("right boss")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": body_right, "x": 80.0, "y": 0.0, "z": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("place right boss");

    let left_raw = session
        .document_feature(&body_left)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let right_raw = session
        .document_feature(&body_right)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let left_top = find_planar_face(&left_raw, Vector3::new(0.0, 0.0, 1.0));
    let right_top = find_planar_face(&right_raw, Vector3::new(0.0, 0.0, 1.0));

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_right",
                "label": "A",
                "body_id": body_right,
                "face_id": right_top,
                "datum_kind": "plane"
            }),
            &mut session,
            &ui,
        )
        .expect("datum on right boss");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_left",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.03,
                "body_id": body_left,
                "face_id": left_top
            }),
            &mut session,
            &ui,
        )
        .expect("fcf on left boss");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_right",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.06,
                "body_id": body_right,
                "face_id": right_top
            }),
            &mut session,
            &ui,
        )
        .expect("fcf on right boss");

    registry
        .call(
            "doc.create_drawing_sheet",
            json!({ "name": "broken_sheet", "size": "a4" }),
            &mut session,
            &ui,
        )
        .expect("create sheet");
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "broken_sheet",
                "view": "front",
                "kind": "orthographic",
                "direction": "front",
                "origin_mm": [20.0, 40.0],
                "scale": 1.0
            }),
            &mut session,
            &ui,
        )
        .expect("add front view");
    // Remove x in [-40, +40] with 8 mm gap => shortening = 72 mm; shortened width = 108 mm.
    registry
        .call(
            "doc.add_drawing_break",
            json!({
                "sheet": "broken_sheet",
                "view": "front",
                "orientation": "horizontal",
                "start_mm": -40.0,
                "end_mm": 40.0,
                "gap_mm": 8.0,
                "style": "zigzag"
            }),
            &mut session,
            &ui,
        )
        .expect("add horizontal break");

    let resolved = session
        .resolve_drawing_sheet("broken_sheet", false)
        .expect("resolve broken sheet");
    let front_bounds = resolved
        .sheet
        .views
        .iter()
        .find(|v| v.name == "front")
        .expect("front view")
        .bounds_mm;
    assert!(
        ((front_bounds.1[0] - front_bounds.0[0]) - 108.0).abs() <= 1e-3,
        "broken view width must shorten to 108 mm, got {front_bounds:?}"
    );

    let projected = session.projected_pmi_for_resolved_sheet("broken_sheet", &resolved.sheet);
    let front_pmi = projected
        .iter()
        .find(|v| v.view_name == "front")
        .expect("front PMI");
    let fcf_left = front_pmi
        .frames
        .iter()
        .find(|f| f.frame_id == "fcf_left")
        .expect("fcf_left");
    let fcf_right = front_pmi
        .frames
        .iter()
        .find(|f| f.frame_id == "fcf_right")
        .expect("fcf_right");
    let datum_right = front_pmi
        .datums
        .iter()
        .find(|d| d.datum_id == "datum_right")
        .expect("datum_right");

    // Left boss center x = -80 -> sheet x = 20 + (-80 - -90) = 30.0 mm.
    assert!(
        (fcf_left.anchor_2d[0] - 30.0).abs() <= 1e-3,
        "left anchor x must stay at 30.0 mm, got {:?}",
        fcf_left.anchor_2d
    );
    // Right boss center x = +80 -> shortened x = 80 - 72 = +8 -> sheet x = 20 + (8 - -90) = 118.0 mm
    // (unshortened would wrongly sit at 190.0 mm, 62 mm past the broken view right edge 128.0 mm!).
    assert!(
        (fcf_right.anchor_2d[0] - 118.0).abs() <= 1e-3,
        "right FCF anchor must shift across break to 118.0 mm, got {:?}",
        fcf_right.anchor_2d
    );
    assert!(
        (datum_right.anchor_2d[0] - 118.0).abs() <= 1e-3,
        "right datum anchor must shift across break to 118.0 mm, got {:?}",
        datum_right.anchor_2d
    );
    assert!(
        fcf_right.anchor_2d[0] >= front_bounds.0[0] && fcf_right.anchor_2d[0] <= front_bounds.1[0],
        "right FCF anchor {:?} must lie inside shortened view bounds {front_bounds:?}",
        fcf_right.anchor_2d
    );

    // End-to-end SVG export succeeds with both broken-view FCF values rendered.
    let svg_path = tmp.path("broken_pmi.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "broken_sheet", "path": svg_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export broken sheet");
    let svg = std::fs::read_to_string(&svg_path).unwrap();
    assert!(svg.contains("0.03") && svg.contains("0.06"));
}

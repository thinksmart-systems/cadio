//! End-to-end session STEP AP242 semantic PMI round-trip tests (`doc.export_step` ->
//! `doc.import_step` -> `observe.pmi_validate`, atomic undo/redo, `.cadio` save/open replay,
//! and cross-body single-part export external-datum isolation).

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_model::{Body, Sense, SurfaceDef, Vector3};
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
fn doc_export_step_and_import_step_restores_semantic_pmi_with_undo_and_replay() {
    let tmp = TempDirGuard::new("mbd_pmi_step_import_roundtrip");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut src = Session::new();

    // Build a holed plate in source session and author datums + FCFs.
    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 50.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut src,
            &ui,
        )
        .expect("plate")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let holed = registry
        .call(
            "doc.cut_hole",
            json!({ "id": plate, "radius": 5.0 }),
            &mut src,
            &ui,
        )
        .expect("cut bore")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let body = src
        .document_feature(&holed)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let bot = find_planar_face(&body, Vector3::new(0.0, 0.0, -1.0));
    let top = find_planar_face(&body, Vector3::new(0.0, 0.0, 1.0));
    let bore = find_cylindrical_face(&body);

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": holed,
                "face_id": bot,
                "datum_kind": "plane"
            }),
            &mut src,
            &ui,
        )
        .expect("datum A");
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_b",
                "label": "B",
                "body_id": holed,
                "face_id": bore,
                "datum_kind": "axis"
            }),
            &mut src,
            &ui,
        )
        .expect("datum B");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_flat",
                "characteristic": { "kind": "flatness" },
                "tolerance_mm": 0.05,
                "body_id": holed,
                "face_id": bot
            }),
            &mut src,
            &ui,
        )
        .expect("flatness");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_para",
                "characteristic": { "kind": "parallelism" },
                "tolerance_mm": 0.05,
                "datum_frame": [{ "label": "A" }],
                "body_id": holed,
                "face_id": top
            }),
            &mut src,
            &ui,
        )
        .expect("parallelism");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_pos",
                "standard": "asme_y14_5",
                "characteristic": { "kind": "position" },
                "diameter_zone": true,
                "tolerance_mm": 0.08,
                "material_condition": "mmc",
                "datum_frame": [
                    { "label": "A" },
                    { "label": "B", "modifier": "mmc" }
                ],
                "body_id": holed,
                "face_id": bore
            }),
            &mut src,
            &ui,
        )
        .expect("position");

    let step_path = tmp.path("holed_pmi.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_path.display().to_string(), "id": holed }),
            &mut src,
            &ui,
        )
        .expect("export STEP with semantic PMI");

    // 1. Real user workflow: import STEP into a fresh session via `doc.import_step`.
    let mut dst = Session::new();
    let imported_id = registry
        .call(
            "doc.import_step",
            json!({ "path": step_path.display().to_string() }),
            &mut dst,
            &ui,
        )
        .expect("doc.import_step")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(dst.pmi_model().datums.len(), 2);
    assert_eq!(dst.pmi_model().frames.len(), 3);
    assert!(
        dst.pmi_model()
            .datums
            .iter()
            .all(|d| d.anchor.body_id == imported_id),
        "all imported datums must rebind to the newly created feature ID"
    );
    assert!(
        dst.pmi_model()
            .frames
            .iter()
            .all(|f| f.target.body_id == imported_id),
        "all imported FCFs must rebind to the newly created feature ID"
    );

    let assert_imported_statuses = |result: &serde_json::Value| {
        let frames = result["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 3);
        for frame in frames {
            if frame["frame_id"] == json!("fcf_pos") {
                assert_eq!(frame["status"], json!("unsupported"), "frame: {frame}");
                assert!(frame["measured_deviation_mm"].is_null());
                assert_eq!(
                    frame["violations"][0]["kind"],
                    json!("unsupported_evaluation")
                );
            } else {
                assert_eq!(frame["status"], json!("valid"), "frame: {frame}");
            }
        }
    };
    let obs = registry
        .call("observe.pmi_validate", json!({}), &mut dst, &ui)
        .expect("observe.pmi_validate after doc.import_step");
    assert_imported_statuses(&obs.result);

    // 2. Atomic undo/redo removes and restores both the imported body and its semantic PMI.
    registry
        .call("doc.undo", json!({}), &mut dst, &ui)
        .expect("undo doc.import_step");
    assert!(dst.pmi_model().is_empty(), "undo must remove imported PMI");
    assert!(dst.computed_features().is_empty());

    registry
        .call("doc.redo", json!({}), &mut dst, &ui)
        .expect("redo doc.import_step");
    assert_eq!(dst.pmi_model().datums.len(), 2);
    assert_eq!(dst.pmi_model().frames.len(), 3);
    let obs_redo = registry
        .call("observe.pmi_validate", json!({}), &mut dst, &ui)
        .expect("observe.pmi_validate after redo");
    assert_imported_statuses(&obs_redo.result);

    // 3. `.cadio` save/replay restores the imported STEP body AND all semantic PMI cleanly.
    let cadio_path = tmp.path("imported_pmi.cadio");
    registry
        .call(
            "doc.save",
            json!({ "path": cadio_path.display().to_string() }),
            &mut dst,
            &ui,
        )
        .expect("save .cadio");
    let saved_text = std::fs::read_to_string(&cadio_path).unwrap();
    let parsed = cadio_model::Document::parse(&saved_text).expect("parse .cadio");
    let mut replayed = program::replay(&registry, &parsed).expect("replay .cadio");
    assert_eq!(replayed.pmi_model().datums.len(), 2);
    assert_eq!(replayed.pmi_model().frames.len(), 3);
    let obs_replay = registry
        .call("observe.pmi_validate", json!({}), &mut replayed, &ui)
        .expect("observe.pmi_validate after replay");
    assert_imported_statuses(&obs_replay.result);
}

#[test]
fn cross_body_single_part_step_export_preserves_external_datum_anchor_on_import() {
    let tmp = TempDirGuard::new("mbd_pmi_cross_body_import");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut src = Session::new();

    let body_a = registry
        .call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "below": 4.0, "above": 4.0 }),
            &mut src,
            &ui,
        )
        .expect("body_a")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body_b = registry
        .call(
            "doc.create_body",
            json!({ "width": 25.0, "height": 25.0, "below": 5.0, "above": 5.0 }),
            &mut src,
            &ui,
        )
        .expect("body_b")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let a_raw = src
        .document_feature(&body_a)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let b_raw = src
        .document_feature(&body_b)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let a_bot = find_planar_face(&a_raw, Vector3::new(0.0, 0.0, -1.0));
    let b_top = find_planar_face(&b_raw, Vector3::new(0.0, 0.0, 1.0));
    let b_bot = find_planar_face(&b_raw, Vector3::new(0.0, 0.0, -1.0));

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
            &mut src,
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
            &mut src,
            &ui,
        )
        .expect("datum B on body_b");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_b_para_a",
                "characteristic": { "kind": "parallelism" },
                "tolerance_mm": 0.05,
                "datum_frame": [{ "label": "A" }],
                "body_id": body_b,
                "face_id": b_top
            }),
            &mut src,
            &ui,
        )
        .expect("fcf on body_b referencing external datum A on body_a");

    let step_b = tmp.path("only_body_b.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_b.display().to_string(), "id": body_b }),
            &mut src,
            &ui,
        )
        .expect("export body_b");

    // Import into a fresh session: body_b's local datum B and FCF rebind to the imported feature,
    // while external datum A preserves body_a and its original face ID (never bound to body_b!).
    let mut dst = Session::new();
    let imported_id = registry
        .call(
            "doc.import_step",
            json!({ "path": step_b.display().to_string() }),
            &mut dst,
            &ui,
        )
        .expect("import body_b")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let datum_a = dst
        .pmi_model()
        .datums
        .iter()
        .find(|d| d.id == "datum_a")
        .expect("external datum_a preserved");
    let datum_b = dst
        .pmi_model()
        .datums
        .iter()
        .find(|d| d.id == "datum_b")
        .expect("local datum_b preserved");
    let fcf_b = dst
        .pmi_model()
        .frames
        .iter()
        .find(|f| f.id == "fcf_b_para_a")
        .expect("local fcf_b_para_a preserved");

    assert_eq!(datum_b.anchor.body_id, imported_id);
    assert_eq!(fcf_b.target.body_id, imported_id);
    assert_ne!(
        datum_a.anchor.body_id, imported_id,
        "external datum_a must never bind onto the newly imported body_b feature"
    );
    assert_eq!(
        datum_a.anchor.body_id,
        format!("external:{body_a}"),
        "external datum_a colliding with fresh session feature ID must be disambiguated"
    );
    assert_eq!(
        datum_a.anchor.face_id,
        Some(a_bot),
        "external datum_a must preserve its original face_id, not bind to body_b's topology"
    );

    // In the fresh single-body session (without body_a), observe.pmi_validate honestly flags
    // datum_a as dangling rather than falsely resolving it onto body_b!
    let obs = registry
        .call("observe.pmi_validate", json!({}), &mut dst, &ui)
        .expect("observe.pmi_validate");
    assert_eq!(obs.result["valid"], json!(false));
    let d_a_eval = obs.result["datums"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["datum_id"] == json!("datum_a"))
        .expect("datum_a evaluation");
    assert_eq!(d_a_eval["valid"], json!(false));
    assert!(
        d_a_eval["violations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["kind"] == json!("dangling_anchor")),
        "external datum_a in single-body session must report dangling_anchor: {d_a_eval}"
    );

    // Also import into a NON-EMPTY destination session that already owns an unrelated body with
    // the exact same feature ID (`body_a`) and planar face ID (`a_bot`). The imported feature gets
    // a different ID (`imported_id_2 != body_a`), yet external `datum_a` must stay isolated in
    // `external:<body_a>` and report `dangling_anchor` instead of binding to destination `body_a`!
    let mut dst_nonempty = Session::new();
    let preexisting_id = registry
        .call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "below": 4.0, "above": 4.0 }),
            &mut dst_nonempty,
            &ui,
        )
        .expect("preexisting unrelated body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(preexisting_id, body_a);

    let imported_id_2 = registry
        .call(
            "doc.import_step",
            json!({ "path": step_b.display().to_string() }),
            &mut dst_nonempty,
            &ui,
        )
        .expect("import body_b into nonempty session")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(imported_id_2, body_a);

    let datum_a_2 = dst_nonempty
        .pmi_model()
        .datums
        .iter()
        .find(|d| d.id == "datum_a")
        .expect("external datum_a in nonempty session");
    let datum_b_2 = dst_nonempty
        .pmi_model()
        .datums
        .iter()
        .find(|d| d.id == "datum_b")
        .expect("local datum_b in nonempty session");
    let fcf_b_2 = dst_nonempty
        .pmi_model()
        .frames
        .iter()
        .find(|f| f.id == "fcf_b_para_a")
        .expect("local fcf_b_para_a in nonempty session");
    assert_eq!(datum_b_2.anchor.body_id, imported_id_2);
    assert_eq!(fcf_b_2.target.body_id, imported_id_2);
    assert_eq!(
        datum_a_2.anchor.body_id,
        format!("external:{body_a}"),
        "external datum_a must remain isolated from unrelated pre-existing body_a in destination"
    );

    let obs_2 = registry
        .call("observe.pmi_validate", json!({}), &mut dst_nonempty, &ui)
        .expect("observe.pmi_validate in nonempty session");
    assert_eq!(obs_2.result["valid"], json!(false));
    let d_a_eval_2 = obs_2.result["datums"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["datum_id"] == json!("datum_a"))
        .expect("datum_a evaluation in nonempty session");
    assert_eq!(d_a_eval_2["valid"], json!(false));
    assert!(
        d_a_eval_2["violations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["kind"] == json!("dangling_anchor")),
        "external datum_a must report dangling_anchor even when destination has unrelated {body_a}: {d_a_eval_2}"
    );
}

#[test]
fn assembly_step_export_refuses_silently_dropping_semantic_pmi() {
    let tmp = TempDirGuard::new("mbd_pmi_assembly_export_refusal");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let body_a = registry
        .call(
            "doc.create_body",
            json!({ "width": 30.0, "height": 20.0, "below": 4.0, "above": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("body_a")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let _body_b = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 20.0, "below": 4.0, "above": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("body_b");
    let a_raw = session
        .document_feature(&body_a)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let a_bot = find_planar_face(&a_raw, Vector3::new(0.0, 0.0, -1.0));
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

    // Multi-part STEP export without `id` must refuse rather than silently dropping PMI.
    let asm_path = tmp.path("assembly_with_pmi.step");
    let err = registry
        .call(
            "doc.export_step",
            json!({ "path": asm_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect_err("assembly STEP export with semantic PMI must refuse explicitly");
    let msg = err.to_string();
    assert!(
        msg.contains("PMI") && msg.contains("id"),
        "refusal should name semantic PMI and direct caller to pass `id`: {msg}"
    );
    assert!(
        !asm_path.exists(),
        "refused assembly STEP export must not create an output file on disk"
    );

    // Passing `id` for the single annotated part succeeds and preserves semantic PMI.
    let single_path = tmp.path("single_part_with_pmi.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": single_path.display().to_string(), "id": body_a }),
            &mut session,
            &ui,
        )
        .expect("single-part STEP export with explicit `id` succeeds");
    assert!(single_path.exists());
}

#[test]
fn importing_same_annotated_step_twice_remaps_datum_labels_and_refuses_when_exhausted() {
    let tmp = TempDirGuard::new("mbd_pmi_duplicate_step_import");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut src = Session::new();

    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 50.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
            &mut src,
            &ui,
        )
        .expect("plate")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let holed = registry
        .call(
            "doc.cut_hole",
            json!({ "id": plate, "radius": 5.0 }),
            &mut src,
            &ui,
        )
        .expect("holed plate")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body = src
        .document_feature(&holed)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let bot = find_planar_face(&body, Vector3::new(0.0, 0.0, -1.0));
    let top = find_planar_face(&body, Vector3::new(0.0, 0.0, 1.0));
    let bore = find_cylindrical_face(&body);

    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": holed,
                "face_id": bot,
                "datum_kind": "plane"
            }),
            &mut src,
            &ui,
        )
        .expect("datum A");
    registry
        .call(
            "doc.add_datum_feature",
            json!({
                "id": "datum_b",
                "label": "B",
                "body_id": holed,
                "face_id": bore,
                "datum_kind": "axis"
            }),
            &mut src,
            &ui,
        )
        .expect("datum B");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_para",
                "characteristic": { "kind": "parallelism" },
                "tolerance_mm": 0.05,
                "datum_frame": [{ "label": "A" }],
                "body_id": holed,
                "face_id": top
            }),
            &mut src,
            &ui,
        )
        .expect("parallelism");
    registry
        .call(
            "doc.add_fcf",
            json!({
                "id": "fcf_pos",
                "standard": "asme_y14_5",
                "characteristic": { "kind": "position" },
                "diameter_zone": true,
                "tolerance_mm": 0.08,
                "datum_frame": [{ "label": "A" }, { "label": "B" }],
                "body_id": holed,
                "face_id": bore
            }),
            &mut src,
            &ui,
        )
        .expect("position");

    let step_path = tmp.path("holed_annotated.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_path.display().to_string(), "id": holed }),
            &mut src,
            &ui,
        )
        .expect("export annotated STEP");

    // 1. Import the same annotated STEP file TWICE into one session and shift part_2 by +80 mm.
    let mut dst = Session::new();
    let part_1 = registry
        .call(
            "doc.import_step",
            json!({ "path": step_path.display().to_string() }),
            &mut dst,
            &ui,
        )
        .expect("first import")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let part_2 = registry
        .call(
            "doc.import_step",
            json!({ "path": step_path.display().to_string() }),
            &mut dst,
            &ui,
        )
        .expect("second import remaps colliding datum labels")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": part_2, "x": 80.0, "y": 0.0, "z": 0.0 }),
            &mut dst,
            &ui,
        )
        .expect("shift second imported part");

    let labels: Vec<char> = dst.pmi_model().datums.iter().map(|d| d.label).collect();
    assert_eq!(labels, vec!['A', 'B', 'C', 'D']);

    // Verify part_2's Position FCF references its own remapped datums C|D (not part_1's A|B).
    let part_2_pos = dst
        .pmi_model()
        .frames
        .iter()
        .find(|f| f.target.body_id == part_2 && f.id.starts_with("fcf_pos"))
        .expect("part_2 position FCF");
    let part_2_refs: Vec<char> = part_2_pos.datum_frame.iter().map(|r| r.label).collect();
    assert_eq!(part_2_refs, vec!['C', 'D']);
    assert_ne!(part_1, part_2);

    // Live validation passes on BOTH shifted parts (if part_2 referenced part_1's B axis 80 mm
    // away, Position deviation would be ~160 mm out of tolerance!).
    let obs = registry
        .call("observe.pmi_validate", json!({}), &mut dst, &ui)
        .expect("observe.pmi_validate on both imported parts");
    assert_eq!(obs.result["valid"], json!(true), "report: {}", obs.result);
    assert_eq!(obs.result["frames"].as_array().unwrap().len(), 4);
    for frame in obs.result["frames"].as_array().unwrap() {
        assert_eq!(frame["status"], json!("valid"), "frame: {frame}");
    }

    // 2. When all 26 datum letters (A..=Z) are exhausted, importing another annotated STEP part
    //    must refuse cleanly BEFORE checkpoint/push_feature with zero document mutation.
    let mut full = Session::new();
    let base = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            &mut full,
            &ui,
        )
        .expect("base body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let base_body = full
        .document_feature(&base)
        .and_then(|f| f.body.as_ref())
        .unwrap()
        .clone();
    let base_bot = find_planar_face(&base_body, Vector3::new(0.0, 0.0, -1.0));
    for letter in 'A'..='Z' {
        registry
            .call(
                "doc.add_datum_feature",
                json!({
                    "id": format!("d_{letter}"),
                    "label": letter.to_string(),
                    "body_id": base,
                    "face_id": base_bot,
                    "datum_kind": "plane"
                }),
                &mut full,
                &ui,
            )
            .expect("fill datum letter");
    }
    let features_before = full.computed_features().len();
    let rev_before = full.revision();
    let pmi_before = full.pmi_model().clone();

    let exhausted_err = registry
        .call(
            "doc.import_step",
            json!({ "path": step_path.display().to_string() }),
            &mut full,
            &ui,
        )
        .expect_err("exhausted datum letters must refuse STEP PMI import");
    assert!(
        exhausted_err.to_string().contains("26 datum letters"),
        "unexpected exhaustion error: {exhausted_err}"
    );
    assert_eq!(full.computed_features().len(), features_before);
    assert_eq!(full.revision(), rev_before);
    assert_eq!(full.pmi_model(), &pmi_before);
}

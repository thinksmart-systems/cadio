//! Track 2A-3 modeling & document-program integration tests:
//! - Assembly BOM balloon synchronization with `observe.bom` across assembly edits and SVG/PDF/DXF
//! - Orthographic break view persistence across `.cadio` save/reload + true unshortened dimension
//! - Atomic refusals on invalid/overlapping/non-orthographic breaks and missing balloon targets
//! - Atomic undo/redo for `doc.add_drawing_break` and `doc.add_drawing_balloons`

use cadio_app::session::{CommandError, Session, program};
use cadio_exchange::{DxfEntity, LAYER_CALLOUT, LAYER_DIMENSIONS, read_dxf_str};
use cadio_model::CurveDef;
use serde_json::json;

use crate::support::{TempDirGuard, call_session, strict_registry};

fn pdf_stream(bytes: &[u8]) -> String {
    let marker = b"stream\n";
    let start = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("stream present")
        + marker.len();
    let end = bytes[start..]
        .windows(b"endstream".len())
        .position(|w| w == b"endstream")
        .expect("stream end");
    String::from_utf8(bytes[start..start + end].to_vec()).expect("ASCII content stream")
}

fn long_x_edge_id(session: &Session, feature_id: &str, expected_len: f64) -> u64 {
    let feature = session
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .expect("feature present");
    let body = feature.body.as_ref().expect("feature body");
    body.edges
        .iter()
        .find_map(|edge| {
            let CurveDef::Line {
                direction, length, ..
            } = body.curve(edge.curve)?
            else {
                return None;
            };
            (((direction.x * *length).abs() - expected_len).abs() <= 1e-3)
                .then_some(edge.id.value())
        })
        .expect("long straight edge along X")
}

#[test]
fn assembly_bom_balloons_stay_synchronized_with_observe_bom_across_edits_and_exports() {
    let registry = strict_registry();
    let mut session = Session::new();
    let tmp = TempDirGuard::new("bom-sync");

    // Define 4 component definitions in order: def0 (initially unused), def1, def2, def3.
    let def0 = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "flange", "width": 16.0, "height": 16.0, "below": 4.0, "above": 4.0 }),
    )
    .expect("def0")["id"]
        .as_str()
        .expect("def0 id")
        .to_owned();
    let def1 = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "housing", "width": 24.0, "height": 18.0, "below": 6.0, "above": 6.0 }),
    )
    .expect("def1")["id"]
        .as_str()
        .expect("def1 id")
        .to_owned();
    let def2 = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "shaft", "width": 18.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("def2")["id"]
        .as_str()
        .expect("def2 id")
        .to_owned();
    let def3 = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "cap", "width": 14.0, "height": 14.0, "below": 4.0, "above": 4.0 }),
    )
    .expect("def3")["id"]
        .as_str()
        .expect("def3 id")
        .to_owned();

    for def in [&def0, &def1, &def2, &def3] {
        call_session(
            &registry,
            &mut session,
            "doc.set_hidden",
            json!({ "id": def, "hidden": true }),
        )
        .expect("hide definition");
    }

    // Place occurrences of def1, def2, def3 so observe.bom yields: def1=#1, def2=#2, def3=#3.
    let occ1 = call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": def1, "x": 0.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ1")["id"]
        .as_str()
        .expect("occ1 id")
        .to_owned();
    let occ2 = call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": def2, "x": 40.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ2")["id"]
        .as_str()
        .expect("occ2 id")
        .to_owned();
    let occ3 = call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": def3, "x": 75.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ3")["id"]
        .as_str()
        .expect("occ3 id")
        .to_owned();

    let bom_before = session.bom();
    assert_eq!(bom_before.len(), 3);
    assert_eq!(bom_before[0].definition, def1);
    assert_eq!(bom_before[1].definition, def2);
    assert_eq!(bom_before[2].definition, def3);

    call_session(
        &registry,
        &mut session,
        "doc.create_drawing_sheet",
        json!({ "name": "asm_sheet", "size": "a3" }),
    )
    .expect("create sheet");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_view",
        json!({
            "sheet": "asm_sheet",
            "view": "front",
            "kind": "orthographic",
            "direction": "front",
            "origin_mm": [50.0, 90.0],
        }),
    )
    .expect("add view");

    let added = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_balloons",
        json!({
            "sheet": "asm_sheet",
            "view": "front",
            "occurrences": [&occ1, &occ2, &occ3],
        }),
    )
    .expect("add BOM balloons");
    let balloons = added["balloons"].as_array().expect("balloons array");
    assert_eq!(balloons.len(), 3);
    assert_eq!(balloons[0]["item_number"], json!(1));
    assert_eq!(balloons[1]["item_number"], json!(2));
    assert_eq!(balloons[2]["item_number"], json!(3));

    // Export initial SVG, PDF, DXF and check item numbers 1, 2, 3.
    let svg1 = tmp.path("asm_before.svg");
    let pdf1 = tmp.path("asm_before.pdf");
    let dxf1 = tmp.path("asm_before.dxf");
    for path in [&svg1, &pdf1, &dxf1] {
        call_session(
            &registry,
            &mut session,
            "doc.export_drawing_sheet",
            json!({ "sheet": "asm_sheet", "path": path.display().to_string() }),
        )
        .expect("export before edit");
    }
    let svg_before = std::fs::read_to_string(&svg1).expect("read svg1");
    let pdf_before = pdf_stream(&std::fs::read(&pdf1).expect("read pdf1"));
    let dxf_before =
        read_dxf_str(&std::fs::read_to_string(&dxf1).expect("read dxf1")).expect("parse dxf1");
    for n in ["1", "2", "3"] {
        assert!(
            svg_before.contains(&format!(">{n}</text>")),
            "svg1 missing {n}"
        );
        assert!(
            pdf_before.contains(&format!("({n}) Tj")),
            "pdf1 missing {n}"
        );
        assert!(
            dxf_before
                .entities
                .iter()
                .any(|e| matches!(e, DxfEntity::Text { text, .. } if text == n)),
            "dxf1 missing {n}"
        );
    }

    // Add a 4th occurrence referencing def0 (defined before def1), shifting canonical observe.bom
    // order so def0=#1, def1=#2, def2=#3, def3=#4!
    call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": def0, "x": -35.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ0 shifting BOM order");

    let bom_after = session.bom();
    assert_eq!(bom_after.len(), 4);
    assert_eq!(bom_after[0].definition, def0);
    assert_eq!(bom_after[1].definition, def1);
    assert_eq!(bom_after[2].definition, def2);
    assert_eq!(bom_after[3].definition, def3);

    // Zero manual balloon edits: re-resolving and re-exporting automatically shifts 1,2,3 -> 2,3,4!
    let resolved_after = session
        .resolve_drawing_sheet("asm_sheet", false)
        .expect("re-resolve sheet");
    let item_numbers: Vec<u32> = resolved_after.sheet.views[0]
        .annotations
        .iter()
        .filter_map(|ann| match ann.geometry {
            cadio_model::drawing::AnnotationGeometry::BomBalloon { item_number, .. } => {
                Some(item_number)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        item_numbers,
        vec![2, 3, 4],
        "balloons synchronize dynamically with observe.bom"
    );

    let svg2 = tmp.path("asm_after.svg");
    let pdf2 = tmp.path("asm_after.pdf");
    let dxf2 = tmp.path("asm_after.dxf");
    for path in [&svg2, &pdf2, &dxf2] {
        call_session(
            &registry,
            &mut session,
            "doc.export_drawing_sheet",
            json!({ "sheet": "asm_sheet", "path": path.display().to_string() }),
        )
        .expect("export after edit");
    }
    let svg_after = std::fs::read_to_string(&svg2).expect("read svg2");
    let pdf_after = pdf_stream(&std::fs::read(&pdf2).expect("read pdf2"));
    let dxf_after =
        read_dxf_str(&std::fs::read_to_string(&dxf2).expect("read dxf2")).expect("parse dxf2");
    for n in ["2", "3", "4"] {
        assert!(
            svg_after.contains(&format!(">{n}</text>")),
            "svg2 missing {n}"
        );
        assert!(pdf_after.contains(&format!("({n}) Tj")), "pdf2 missing {n}");
        assert!(
            dxf_after
                .entities
                .iter()
                .any(|e| matches!(e, DxfEntity::Text { text, .. } if text == n)),
            "dxf2 missing {n}"
        );
    }
    assert!(
        !svg_after.contains(">1</text>"),
        "shifted balloons no longer show stale item 1"
    );
    assert!(!pdf_after.contains("(1) Tj"));
    assert!(
        !dxf_after
            .entities
            .iter()
            .any(|e| matches!(e, DxfEntity::Text { layer, text, .. } if layer == LAYER_DIMENSIONS && text == "1"))
    );
}

#[test]
fn orthographic_break_view_persists_across_cadio_save_reload_and_preserves_true_dimension() {
    let registry = strict_registry();
    let mut session = Session::new();
    let tmp = TempDirGuard::new("break-replay");

    // 180.0 mm long beam along X (x in [-90, 90], y in [-10, 10], z in [-10, 10]).
    let beam = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({
            "name": "beam",
            "width": 180.0,
            "height": 20.0,
            "below": 10.0,
            "above": 10.0,
        }),
    )
    .expect("create 180mm beam")["id"]
        .as_str()
        .expect("beam id")
        .to_owned();
    let long_edge = long_x_edge_id(&session, &beam, 180.0);

    call_session(
        &registry,
        &mut session,
        "doc.create_drawing_sheet",
        json!({ "name": "beam_sheet", "size": "a3" }),
    )
    .expect("sheet");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_view",
        json!({
            "sheet": "beam_sheet",
            "view": "front",
            "kind": "orthographic",
            "direction": "front",
            "origin_mm": [140.0, 90.0],
        }),
    )
    .expect("front view");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_annotation",
        json!({
            "sheet": "beam_sheet",
            "view": "front",
            "kind": "linear",
            "body": beam,
            "entity_id": long_edge,
            "start_mm": [-90.0, 10.0],
            "end_mm": [90.0, 10.0],
            "offset_mm": [0.0, 24.0],
        }),
    )
    .expect("overall length dimension");

    let br = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_break",
        json!({
            "sheet": "beam_sheet",
            "view": "front",
            "orientation": "horizontal",
            "start_mm": -50.0,
            "end_mm": 50.0,
            "gap_mm": 8.0,
            "style": "zigzag",
        }),
    )
    .expect("attach break");
    assert_eq!(br["break_count"], json!(1));
    assert!(
        (br["shortened_width_mm"].as_f64().unwrap() - 88.0).abs() <= 1e-3,
        "shortened width must be 88.0 mm: {br}"
    );

    // Undo / redo check on doc.add_drawing_break.
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo break");
    assert!(
        session.drawing_sheet("beam_sheet").unwrap().views["front"]
            .breaks()
            .is_empty()
    );
    call_session(&registry, &mut session, "doc.redo", json!({})).expect("redo break");
    assert_eq!(
        session.drawing_sheet("beam_sheet").unwrap().views["front"]
            .breaks()
            .len(),
        1
    );

    // Save to `.cadio` text and replay into a brand-new Session.
    let saved_text = program::save(&session).to_text();
    assert!(
        saved_text.contains("doc.add_drawing_break"),
        "saved .cadio persists break command"
    );
    let doc = cadio_model::Document::parse(&saved_text).expect("parse .cadio");
    let mut replayed = program::replay(&registry, &doc).expect("replay .cadio");
    assert_eq!(
        replayed.drawing_sheet("beam_sheet"),
        session.drawing_sheet("beam_sheet"),
        "replayed sheet matches live sheet bit-for-bit"
    );

    // Export SVG, Vector PDF, and DXF from the replayed session and verify parity.
    let svg_path = tmp.path("beam.svg");
    let pdf_path = tmp.path("beam.pdf");
    let dxf_path = tmp.path("beam.dxf");
    for path in [&svg_path, &pdf_path, &dxf_path] {
        call_session(
            &registry,
            &mut replayed,
            "doc.export_drawing_sheet",
            json!({ "sheet": "beam_sheet", "path": path.display().to_string() }),
        )
        .expect("export replayed sheet");
    }

    let svg = std::fs::read_to_string(&svg_path).expect("svg");
    assert!(
        svg.contains("<g id=\"callout\""),
        "SVG includes break strokes"
    );
    assert!(svg.contains(">180.00<"), "SVG displays true 180.00 length");
    assert!(!svg.contains(">88.00<"));

    let pdf = pdf_stream(&std::fs::read(&pdf_path).expect("pdf"));
    assert!(
        pdf.contains("(180.00) Tj"),
        "PDF displays true 180.00 length"
    );
    assert!(!pdf.contains("(88.00) Tj"));

    let dxf = read_dxf_str(&std::fs::read_to_string(&dxf_path).expect("dxf")).expect("parse dxf");
    assert!(
        dxf.entities
            .iter()
            .any(|e| matches!(e, DxfEntity::Line { layer, .. } if layer == LAYER_CALLOUT)),
        "DXF includes CALLOUT break strokes"
    );
    assert!(
        dxf.entities
            .iter()
            .any(|e| matches!(e, DxfEntity::Text { text, .. } if text == "180.00")),
        "DXF displays true 180.00 length"
    );
    assert!(
        !dxf.entities
            .iter()
            .any(|e| matches!(e, DxfEntity::Text { text, .. } if text == "88.00"))
    );
}

#[test]
fn invalid_breaks_and_dangling_balloon_targets_refuse_atomically_without_mutating_sheet() {
    let registry = strict_registry();
    let mut session = Session::new();

    let body = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 100.0, "height": 20.0, "below": 10.0, "above": 10.0 }),
    )
    .expect("body")["id"]
        .as_str()
        .expect("body id")
        .to_owned();
    call_session(
        &registry,
        &mut session,
        "doc.create_drawing_sheet",
        json!({ "name": "s1", "size": "a4" }),
    )
    .expect("sheet");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_view",
        json!({ "sheet": "s1", "view": "front", "kind": "orthographic", "direction": "front" }),
    )
    .expect("front");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_view",
        json!({ "sheet": "s1", "view": "iso", "kind": "isometric" }),
    )
    .expect("iso");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_break",
        json!({
            "sheet": "s1",
            "view": "front",
            "orientation": "horizontal",
            "start_mm": -20.0,
            "end_mm": 20.0,
            "gap_mm": 4.0,
            "style": "zigzag",
        }),
    )
    .expect("valid first break");

    let rev_before = session.revision();
    let sheet_before = session.drawing_sheet("s1").unwrap().clone();

    // 1. Overlapping break interval refuses.
    let overlap = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_break",
        json!({
            "sheet": "s1",
            "view": "front",
            "orientation": "horizontal",
            "start_mm": 10.0,
            "end_mm": 35.0,
            "gap_mm": 4.0,
        }),
    )
    .expect_err("overlapping break must refuse");
    assert!(matches!(overlap, CommandError::Refused(ref m) if m.contains("front")));

    // 2. Out-of-range / over-spanning break refuses.
    let out_of_range = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_break",
        json!({
            "sheet": "s1",
            "view": "front",
            "orientation": "horizontal",
            "start_mm": 30.0,
            "end_mm": 60.0,
            "gap_mm": 4.0,
        }),
    )
    .expect_err("out-of-range break must refuse");
    assert!(matches!(out_of_range, CommandError::Refused(ref m) if m.contains("front")));

    // 3. Break on isometric view refuses.
    let iso_break = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_break",
        json!({
            "sheet": "s1",
            "view": "iso",
            "orientation": "horizontal",
            "start_mm": -10.0,
            "end_mm": 10.0,
            "gap_mm": 4.0,
        }),
    )
    .expect_err("isometric break must refuse");
    assert!(matches!(iso_break, CommandError::Refused(ref m) if m.contains("iso")));

    // 4. BOM balloon targeting nonexistent occurrence refuses.
    let missing_occ = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_balloons",
        json!({
            "sheet": "s1",
            "view": "front",
            "occurrences": ["ghost_occ"],
        }),
    )
    .expect_err("nonexistent occurrence must refuse");
    assert!(matches!(missing_occ, CommandError::Refused(ref m) if m.contains("ghost_occ")));

    // Sheet and revision must be completely unchanged by every refusal.
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.drawing_sheet("s1").unwrap(), &sheet_before);

    // 5. Deleted occurrence refuses when targeted later.
    call_session(
        &registry,
        &mut session,
        "doc.delete_feature",
        json!({ "id": body }),
    )
    .expect("delete body");
    let rev_deleted = session.revision();
    let deleted_occ = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_balloons",
        json!({
            "sheet": "s1",
            "view": "front",
            "occurrences": [body],
        }),
    )
    .expect_err("deleted occurrence must refuse");
    assert!(matches!(deleted_occ, CommandError::Refused(ref m) if m.contains(&body)));
    assert_eq!(session.revision(), rev_deleted);
}

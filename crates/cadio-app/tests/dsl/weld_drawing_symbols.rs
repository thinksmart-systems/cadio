use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_design::prelude::*;
use cadio_model::{WeldCallout, WeldKind, WeldStandard};
use serde_json::json;

fn replay_weldment(weldment: &Weldment) -> (Registry, Session, UiSnapshot) {
    let doc = weldment.to_document();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let session = program::replay(&registry, &doc).expect("replay weldment document");
    (registry, session, ui)
}

#[test]
fn weld_callouts_render_in_exported_svg_and_pdf_drawings() {
    let w = Weldment::build("weld_drawing_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        let left = w.member("left", &sq, [0.0, 0.0, 0.0], [0.0, 160.0, 0.0]);
        w.trim(&front, &left, JointKind::Miter);

        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 5.0,
            pitch_mm: Some(50.0),
            length_mm: Some(25.0),
            all_around: false,
            field_weld: true,
            target_bodies: vec![front.id().to_owned(), left.id().to_owned()],
            anchor_edge: Some("miter_fl".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::Iso2553,
            kind: WeldKind::Groove,
            size_mm: 3.5,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![front.id().to_owned()],
            anchor_edge: None,
        });
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let tmp = std::env::temp_dir();
    let pid = std::process::id();
    let direct_svg_path = tmp.join(format!("cadio-weld-direct-{pid}.svg"));
    let direct_pdf_path = tmp.join(format!("cadio-weld-direct-{pid}.pdf"));
    let sheet_svg_path = tmp.join(format!("cadio-weld-sheet-{pid}.svg"));
    let sheet_pdf_path = tmp.join(format!("cadio-weld-sheet-{pid}.pdf"));

    // 1. Direct doc.export_svg (4-view sheet) & doc.export_pdf
    registry
        .call(
            "doc.export_svg",
            json!({
                "path": direct_svg_path.display().to_string(),
                "sheet": true,
            }),
            &mut session,
            &ui,
        )
        .expect("doc.export_svg");
    registry
        .call(
            "doc.export_pdf",
            json!({
                "path": direct_pdf_path.display().to_string(),
            }),
            &mut session,
            &ui,
        )
        .expect("doc.export_pdf");

    let direct_svg = std::fs::read_to_string(&direct_svg_path).expect("read direct svg");
    assert!(direct_svg.contains("<g id=\"weld-symbols\""));
    assert!(direct_svg.contains("AWS A2.4 (miter_fl)"));
    assert!(direct_svg.contains("ISO 2553"));
    assert!(direct_svg.contains(">5</text>"));
    assert!(direct_svg.contains(">25-50</text>"));
    assert!(direct_svg.contains(">3.5</text>"));
    assert!(direct_svg.contains("stroke-dasharray"));

    let direct_pdf = std::fs::read(&direct_pdf_path).expect("read direct pdf");
    assert!(direct_pdf.starts_with(b"%PDF-1.4"));
    let direct_pdf_text = String::from_utf8_lossy(&direct_pdf);
    assert!(direct_pdf_text.contains("%%EOF"));
    assert!(direct_pdf_text.contains("(AWS A2.4 \\(miter_fl\\)) Tj"));
    assert!(direct_pdf_text.contains("(ISO 2553) Tj"));
    assert!(direct_pdf_text.contains("(25-50) Tj"));
    assert!(direct_pdf_text.contains("(3.5) Tj"));

    // 2. Production resolved drawing sheet export (doc.export_drawing_sheet -> SVG & PDF)
    registry
        .call(
            "doc.create_drawing_sheet",
            json!({"name": "weld_sheet", "size": "a3"}),
            &mut session,
            &ui,
        )
        .expect("create_drawing_sheet");
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "weld_sheet",
                "view": "front",
                "kind": "orthographic",
                "direction": "front",
                "origin_mm": [30.0, 40.0],
            }),
            &mut session,
            &ui,
        )
        .expect("add_drawing_view");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({
                "sheet": "weld_sheet",
                "path": sheet_svg_path.display().to_string(),
            }),
            &mut session,
            &ui,
        )
        .expect("export_drawing_sheet svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({
                "sheet": "weld_sheet",
                "path": sheet_pdf_path.display().to_string(),
            }),
            &mut session,
            &ui,
        )
        .expect("export_drawing_sheet pdf");

    let sheet_svg = std::fs::read_to_string(&sheet_svg_path).expect("read sheet svg");
    assert!(sheet_svg.contains("<g id=\"weld-symbols\""));
    assert!(sheet_svg.contains("AWS A2.4 (miter_fl)"));
    assert!(sheet_svg.contains("ISO 2553"));
    assert!(sheet_svg.contains(">25-50</text>"));

    let sheet_pdf = std::fs::read(&sheet_pdf_path).expect("read sheet pdf");
    assert!(sheet_pdf.starts_with(b"%PDF-1.4"));
    let sheet_pdf_text = String::from_utf8_lossy(&sheet_pdf);
    assert!(sheet_pdf_text.contains("(AWS A2.4 \\(miter_fl\\)) Tj"));
    assert!(sheet_pdf_text.contains("(ISO 2553) Tj"));
    assert!(sheet_pdf_text.contains("(25-50) Tj"));

    let _ = std::fs::remove_file(&direct_svg_path);
    let _ = std::fs::remove_file(&direct_pdf_path);
    let _ = std::fs::remove_file(&sheet_svg_path);
    let _ = std::fs::remove_file(&sheet_pdf_path);
}

#[test]
fn top_view_weld_anchors_use_actual_view_projection_and_unrelated_body_export_omits_welds() {
    let w = Weldment::build("top_view_and_filter_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        let rear = w.member("rear", &sq, [0.0, 200.0, 0.0], [200.0, 200.0, 0.0]);
        let extra = w.member("extra", &sq, [300.0, 0.0, 0.0], [300.0, 100.0, 0.0]);

        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: false,
            target_bodies: vec![front.id().to_owned()],
            anchor_edge: Some("front_seam".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::Iso2553,
            kind: WeldKind::Butt,
            size_mm: 6.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: false,
            target_bodies: vec![rear.id().to_owned()],
            anchor_edge: Some("rear_seam".to_owned()),
        });
        let _ = extra;
    });

    let (registry, mut session, ui) = replay_weldment(&w);

    // 1. P2-1: Top view distinguishes front (Y=0) vs rear (Y=200) at distinct sheet Y coordinates
    registry
        .call(
            "doc.create_drawing_sheet",
            json!({"name": "top_sheet", "size": "a3", "scale": 0.5}),
            &mut session,
            &ui,
        )
        .expect("create_drawing_sheet");
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "top_sheet",
                "view": "top",
                "kind": "orthographic",
                "direction": "top",
                "origin_mm": [30.0, 40.0],
                "scale": 0.5,
            }),
            &mut session,
            &ui,
        )
        .expect("add_drawing_view");
    let resolved = session
        .resolve_drawing_sheet("top_sheet", false)
        .expect("resolve_drawing_sheet");
    let placed = session.placed_weld_symbols_for_resolved_sheet("top_sheet", &resolved.sheet);
    assert_eq!(placed.len(), 2);
    let dy = (placed[1].anchor[1] - placed[0].anchor[1]).abs();
    assert!(
        (dy - 100.0).abs() < 1.0,
        "top view (scale 0.5) must separate Y=0 and Y=200 joints by ~100 mm on sheet, got dy={dy} ({placed:?})"
    );

    // 2. P2-2: Exporting an unrelated body omits other bodies' weld callouts
    let extra_id = session
        .features()
        .iter()
        .find(|f| f.name == "extra")
        .map(|f| f.id.clone())
        .expect("extra feature");
    let hlr_json = registry
        .call(
            "observe.hlr_projection",
            json!({ "id": extra_id }),
            &mut session,
            &ui,
        )
        .expect("observe.hlr_projection for unrelated body");
    let svg = hlr_json.result["svg"].as_str().expect("svg string");
    assert!(
        !svg.contains("weld-symbols") && !svg.contains("front_seam") && !svg.contains("rear_seam"),
        "exporting unrelated body must omit other bodies' weld callouts: {svg}"
    );
}

#[test]
fn many_stacked_weld_callouts_allocate_distinct_non_overlapping_positions() {
    let w = Weldment::build("many_welds_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        for i in 0..8 {
            w.weld_callout(WeldCallout {
                standard: if i % 2 == 0 {
                    WeldStandard::AwsA24
                } else {
                    WeldStandard::Iso2553
                },
                kind: WeldKind::Fillet,
                size_mm: 3.0 + (i as f64) * 0.5,
                pitch_mm: None,
                length_mm: None,
                all_around: false,
                field_weld: false,
                target_bodies: vec![front.id().to_owned()],
                anchor_edge: Some(format!("w_{i}")),
            });
        }
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    registry
        .call(
            "doc.create_drawing_sheet",
            json!({"name": "low_sheet", "size": "a4"}),
            &mut session,
            &ui,
        )
        .expect("create_drawing_sheet");
    // Short/low primary view near bottom of A4 sheet to force column wrapping
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "low_sheet",
                "view": "front",
                "kind": "orthographic",
                "direction": "front",
                "origin_mm": [20.0, 12.0],
                "scale": 0.25,
            }),
            &mut session,
            &ui,
        )
        .expect("add_drawing_view");

    let resolved = session
        .resolve_drawing_sheet("low_sheet", false)
        .expect("resolve_drawing_sheet");
    let placed = session.placed_weld_symbols_for_resolved_sheet("low_sheet", &resolved.sheet);
    assert_eq!(placed.len(), 8);

    for i in 0..placed.len() {
        for j in (i + 1)..placed.len() {
            let dx = (placed[i].ref_origin[0] - placed[j].ref_origin[0]).abs();
            let dy = (placed[i].ref_origin[1] - placed[j].ref_origin[1]).abs();
            assert!(
                dx >= 50.0 || dy >= 13.5,
                "weld symbols {i} and {j} overlap: {:?} vs {:?}",
                placed[i].ref_origin,
                placed[j].ref_origin
            );
        }
    }
}

#[test]
fn wrapped_weld_columns_stay_within_sheet_bounds_when_view_is_near_right_edge() {
    let w = Weldment::build("right_edge_wrap_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        for i in 0..8 {
            w.weld_callout(WeldCallout {
                standard: WeldStandard::AwsA24,
                kind: WeldKind::Fillet,
                size_mm: 3.0 + (i as f64) * 0.5,
                pitch_mm: None,
                length_mm: None,
                all_around: false,
                field_weld: false,
                target_bodies: vec![front.id().to_owned()],
                anchor_edge: Some(format!("edge_{i}")),
            });
        }
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    registry
        .call(
            "doc.create_drawing_sheet",
            json!({"name": "right_sheet", "size": "a4"}),
            &mut session,
            &ui,
        )
        .expect("create_drawing_sheet");
    // Place view near right edge (297 mm A4 width) and low on sheet to force column wrapping.
    registry
        .call(
            "doc.add_drawing_view",
            json!({
                "sheet": "right_sheet",
                "view": "front",
                "kind": "orthographic",
                "direction": "front",
                "origin_mm": [210.0, 12.0],
                "scale": 0.25,
            }),
            &mut session,
            &ui,
        )
        .expect("add_drawing_view");

    let resolved = session
        .resolve_drawing_sheet("right_sheet", false)
        .expect("resolve_drawing_sheet");
    let placed = session.placed_weld_symbols_for_resolved_sheet("right_sheet", &resolved.sheet);
    assert_eq!(placed.len(), 8);

    let [sheet_w, _] = resolved.sheet.size_mm;
    for (idx, ws) in placed.iter().enumerate() {
        assert!(
            ws.ref_origin[0] >= 12.0 && ws.ref_origin[0] <= sheet_w - 12.0 - 48.0,
            "wrapped weld symbol {idx} exceeded sheet width bounds: ref_origin={:?}, sheet_w={sheet_w}",
            ws.ref_origin
        );
    }
    for i in 0..placed.len() {
        for j in (i + 1)..placed.len() {
            let dx = (placed[i].ref_origin[0] - placed[j].ref_origin[0]).abs();
            let dy = (placed[i].ref_origin[1] - placed[j].ref_origin[1]).abs();
            assert!(
                dx >= 50.0 || dy >= 13.5,
                "wrapped weld symbols {i} and {j} overlap: {:?} vs {:?}",
                placed[i].ref_origin,
                placed[j].ref_origin
            );
        }
    }
}

#[test]
fn explicitly_exporting_hidden_body_preserves_its_weld_callouts() {
    let w = Weldment::build("hidden_export_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        w.weld_callout(WeldCallout {
            standard: WeldStandard::Iso2553,
            kind: WeldKind::Fillet,
            size_mm: 5.5,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![front.id().to_owned()],
            anchor_edge: Some("hidden_seam".to_owned()),
        });
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let front_id = session
        .features()
        .iter()
        .find(|f| f.name == "front")
        .map(|f| f.id.clone())
        .expect("front feature");

    registry
        .call(
            "doc.set_hidden",
            json!({ "id": front_id, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("doc.set_hidden");

    let hlr_json = registry
        .call(
            "observe.hlr_projection",
            json!({ "id": front_id }),
            &mut session,
            &ui,
        )
        .expect("observe.hlr_projection for explicit hidden body");
    let svg = hlr_json.result["svg"].as_str().expect("svg string");
    assert!(
        svg.contains("<g id=\"weld-symbols\"") && svg.contains("ISO 2553 (hidden_seam)"),
        "explicitly exporting a hidden body must preserve its weld callouts: {svg}"
    );
}

#[test]
fn projection_weld_layout_splits_upper_and_lower_bands_without_leader_crossings() {
    let w = Weldment::build("band_layout_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let left = w.member("left", &sq, [0.0, 0.0, 0.0], [0.0, 0.0, 220.0]);
        let right = w.member("right", &sq, [400.0, 0.0, 0.0], [400.0, 0.0, 220.0]);
        let bottom = w.member("bottom", &sq, [0.0, 0.0, 0.0], [400.0, 0.0, 0.0]);
        let top = w.member("top", &sq, [0.0, 0.0, 200.0], [400.0, 0.0, 200.0]);
        let mid_post = w.member("mid_post", &sq, [180.0, 0.0, 0.0], [180.0, 0.0, 80.0]);

        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: false,
            target_bodies: vec![left.id().to_owned(), bottom.id().to_owned()],
            anchor_edge: Some("lower_left".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: false,
            target_bodies: vec![mid_post.id().to_owned(), bottom.id().to_owned()],
            anchor_edge: Some("lower_mid".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: false,
            target_bodies: vec![right.id().to_owned(), bottom.id().to_owned()],
            anchor_edge: Some("lower_right".to_owned()),
        });
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 3.0,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![left.id().to_owned(), top.id().to_owned()],
            anchor_edge: Some("upper_left".to_owned()),
        });
    });

    let (_registry, session, _ui) = replay_weldment(&w);
    let scene = session.drawing_scene();
    let scene_refs: Vec<(&str, &cadio_model::Body)> = scene
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    let proj = cadio_kernel::hlr::project_scene(
        &scene_refs,
        cadio_kernel::hlr::ProjectionView::Front,
        cadio_model::Tolerance::default(),
    );
    let placed = session.placed_weld_symbols_for_projection(&proj, None);
    assert_eq!(placed.len(), 4);

    let find = |tag: &str| {
        placed
            .iter()
            .find(|ws| ws.callout.anchor_edge.as_deref() == Some(tag))
            .unwrap_or_else(|| panic!("missing weld callout {tag}"))
    };
    let lower_left = find("lower_left");
    let lower_mid = find("lower_mid");
    let lower_right = find("lower_right");
    let upper_left = find("upper_left");

    // Upper anchor sits above the view; all lower anchors clear below the auto bottom dimension.
    assert!(
        upper_left.ref_origin[1] > proj.bounds_max[1],
        "upper joint should be placed above view bounds: {upper_left:?}, bounds_max={:?}",
        proj.bounds_max
    );
    let span = proj.bounds_size()[0].max(proj.bounds_size()[1]);
    let dim_line_y = proj.bounds_min[1] - span * 0.15;
    for ws in [lower_left, lower_mid, lower_right] {
        assert!(
            ws.ref_origin[1] < dim_line_y,
            "lower joint {:?} should clear below auto bottom dimension y={dim_line_y}, got {:?}",
            ws.callout.anchor_edge,
            ws.ref_origin
        );
    }

    // With extend_right == true, rightmost lower anchor sits closest to the view edge and
    // progressively further-left anchors step downward so leaders never cross sibling tails.
    assert!(
        lower_right.anchor[0] > lower_mid.anchor[0] && lower_mid.anchor[0] > lower_left.anchor[0],
        "expected lower anchors ordered left-to-right"
    );
    assert!(
        lower_right.ref_origin[1] > lower_mid.ref_origin[1]
            && lower_mid.ref_origin[1] > lower_left.ref_origin[1],
        "rightmost lower joint must occupy highest row to avoid leader-tail crossing: right={:?}, mid={:?}, left={:?}",
        lower_right.ref_origin,
        lower_mid.ref_origin,
        lower_left.ref_origin
    );
}

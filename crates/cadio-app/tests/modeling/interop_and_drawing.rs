//! End-to-end STEP interoperability, B-Rep healing, secondary modeling, 3D re-export,
//! and tolerance / GD&T annotated engineering drawing tests (`SVG`, `PDF`, `DXF`, and desktop UI).

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
use std::f64::consts::PI;
use std::path::Path;

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{CommandError, Placement, Session, body_is_closed};
use cadio_exchange::dxf::{
    DxfEntity, LAYER_DIMENSIONS, LAYER_GDT, dxf_engineering_drawing_annotated_text, read_dxf_str,
    write_dxf_engineering_drawing_annotated,
};
use cadio_exchange::pdf::{PdfError, pdf_drawing_annotated_bytes, write_pdf_drawing_annotated};
use cadio_exchange::step::{read_step_with_report, step_text};
use cadio_exchange::svg::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, svg_engineering_drawing_annotated,
    write_svg_engineering_drawing_annotated,
};
use cadio_exchange::threemf::read_3mf;
use cadio_kernel::hlr::{
    DrawingDimension, EngineeringDrawing, ProjectionView, SectionPlane, build_engineering_drawing,
};
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{Body, Profile, Tolerance, Unit};
use serde_json::json;

use super::support::{TempDirGuard, call_session, strict_registry};

/// Write a independent 6-face STEP box (40 x 30 x 10) with an unshared split edge and
/// a 0.004 mm micro-gap seam so `doc.import_step` diagnoses open boundaries and `doc.heal`
/// repairs it back to a closed manifold solid.
fn write_dirty_micro_gap_box_step(path: &Path) {
    let box_ = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let text = step_text(&box_, Unit::Millimetre).expect("step text");
    let edge_line = text
        .lines()
        .find(|l| l.contains("=EDGE_CURVE("))
        .expect("edge curve")
        .to_owned();
    let orig_edge_id = edge_line.split('=').next().unwrap().trim().to_owned();
    let inner = edge_line
        .split('(')
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let parts: Vec<&str> = inner.split(',').collect();
    let v1_ref = parts[1].trim();
    let v2_ref = parts[2].trim();
    let c_ref = parts[3].trim();

    let find_line = |id: &str| -> String {
        text.lines()
            .find(|l| l.starts_with(&format!("{id}=")))
            .expect("line")
            .to_owned()
    };
    let vp1_line = find_line(v1_ref);
    let vp2_line = find_line(v2_ref);
    let cp1_ref = vp1_line
        .split('#')
        .nth(2)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let cp2_ref = vp2_line
        .split('#')
        .nth(2)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let cp1_line = find_line(&format!("#{cp1_ref}"));
    let cp2_line = find_line(&format!("#{cp2_ref}"));

    fn perturb_cp(line: &str, new_id: u64, dz: f64) -> String {
        let coords = line.split(",(").nth(1).unwrap().split("))").next().unwrap();
        let nums: Vec<f64> = coords
            .split(',')
            .map(|s| s.trim().parse().unwrap())
            .collect();
        format!(
            "#{new_id}=CARTESIAN_POINT('',({},{},{}));",
            nums[0],
            nums[1],
            nums[2] + dz
        )
    }

    let max_id: u64 = text
        .lines()
        .filter_map(|l| l.strip_prefix('#')?.split('=').next()?.trim().parse().ok())
        .max()
        .unwrap_or(1000);
    let cp1_dup = max_id + 1;
    let cp2_dup = max_id + 2;
    let vp1_dup = max_id + 3;
    let vp2_dup = max_id + 4;
    let edge_dup = max_id + 5;
    let line_dup = max_id + 6;
    let c_line = find_line(c_ref);
    let extra = if c_line.contains("=LINE(") {
        let c_vec = c_line.split('#').nth(3).unwrap().split(')').next().unwrap();
        format!(
            "{}\n{}\n#{vp1_dup}=VERTEX_POINT('',#{cp1_dup});\n#{vp2_dup}=VERTEX_POINT('',#{cp2_dup});\n#{line_dup}=LINE('',#{cp1_dup},#{c_vec});\n#{edge_dup}=EDGE_CURVE('',#{vp1_dup},#{vp2_dup},#{line_dup},.T.);",
            perturb_cp(&cp1_line, cp1_dup, 0.004),
            perturb_cp(&cp2_line, cp2_dup, 0.004),
        )
    } else {
        format!(
            "{}\n{}\n#{vp1_dup}=VERTEX_POINT('',#{cp1_dup});\n#{vp2_dup}=VERTEX_POINT('',#{cp2_dup});\n#{edge_dup}=EDGE_CURVE('',#{vp1_dup},#{vp2_dup},{c_ref},.T.);",
            perturb_cp(&cp1_line, cp1_dup, 0.004),
            perturb_cp(&cp2_line, cp2_dup, 0.004),
        )
    };

    let mut replaced = false;
    let mut out_lines = Vec::new();
    for line in text.lines() {
        if !replaced
            && line.contains("=ORIENTED_EDGE(")
            && line.contains(&format!("{orig_edge_id},"))
        {
            out_lines.push(line.replacen(&format!("{orig_edge_id},"), &format!("#{edge_dup},"), 1));
            replaced = true;
        } else {
            out_lines.push(line.to_owned());
        }
        if line == edge_line {
            out_lines.push(extra.clone());
        }
    }
    assert!(replaced);
    std::fs::write(path, out_lines.join("\n") + "\n").expect("write dirty step");
}

#[test]
fn step_import_keeps_a_solid_with_unsupported_attributes_but_refuses_unsupported_edge_geometry() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("step-dependencies");
    let path = tmp.path("part.step");
    let body = extrude(
        &Profile::rectangle(40.0, 24.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .unwrap();
    let step = step_text(&body, Unit::Millimetre).unwrap();
    let edge = step
        .lines()
        .find(|line| line.contains("=EDGE_CURVE("))
        .unwrap();
    let curve = edge.split('#').nth(3).unwrap().split(',').next().unwrap();
    let extra = "#9000=NAME_ATTRIBUTE('operator''s note #9001',#9001);\n\
                 #9001=TEXT_LITERAL('spare label');\n\
                 #9002=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));\n";
    let representation = step
        .lines()
        .find(|line| line.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION("))
        .unwrap();
    let generic = representation
        .replace("ADVANCED_BREP_SHAPE_REPRESENTATION", "SHAPE_REPRESENTATION")
        .replacen(",(", ",(#9001,", 1);
    let decorated = step
        .replace(representation, &generic)
        .replace("ENDSEC;\nEND-ISO", &format!("{extra}ENDSEC;\nEND-ISO"));
    std::fs::write(&path, &decorated).unwrap();

    let mut session = Session::new();
    let report = call_session(
        &registry,
        &mut session,
        "doc.import_step",
        json!({"path":path}),
    )
    .expect("optional attributes do not prevent delivery of the solid");
    assert_eq!(report["faces"], 6);
    assert!((report["volume"].as_f64().unwrap() - 9600.0).abs() < 1e-8);
    assert_eq!(report["closed"], true);
    assert!(report["warnings"].to_string().contains("NAME_ATTRIBUTE"));

    let damaged = decorated.replace(&format!("#{curve},"), "#9001,");
    std::fs::write(&path, damaged).unwrap();
    let mut empty = Session::new();
    let error = call_session(
        &registry,
        &mut empty,
        "doc.import_step",
        json!({"path":path}),
    )
    .expect_err("unsupported geometry referred to by a solid must be refused");
    assert!(error.to_string().contains("TEXT_LITERAL"));
    assert!(empty.features().is_empty());
}

#[test]
fn step_import_refuses_unsupported_geometry_alongside_a_supported_solid() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("step-mixed-solids");
    let path = tmp.path("mixed.step");
    let body = extrude(
        &Profile::rectangle(40.0, 24.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .unwrap();
    let step = step_text(&body, Unit::Millimetre).unwrap();
    let shell = step
        .lines()
        .find(|line| line.contains("=CLOSED_SHELL("))
        .unwrap()
        .split('=')
        .next()
        .unwrap();
    let rep = step
        .lines()
        .find(|line| line.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION("))
        .unwrap();
    let mixed = rep
        .replace("ADVANCED_BREP_SHAPE_REPRESENTATION", "SHAPE_REPRESENTATION")
        .replacen(",(", ",(#9001,", 1);
    let step = step.replace(rep, &mixed).replace(
        "ENDSEC;\nEND-ISO",
        &format!("#9001=FACETED_BREP('also part of the shape',{shell});\nENDSEC;\nEND-ISO"),
    );
    std::fs::write(&path, step).unwrap();

    let mut session = Session::new();
    let error = call_session(
        &registry,
        &mut session,
        "doc.import_step",
        json!({"path":path}),
    )
    .expect_err("import must not return only part of the shape");
    assert!(error.to_string().contains("FACETED_BREP"), "{error}");
    assert!(session.features().is_empty());
}

#[test]
fn dirty_step_import_heal_secondary_edit_and_step_stl_3mf_reexport() {
    let tmp = TempDirGuard::new("e2e-heal");
    let dirty_path = tmp.path("dirty_plate.step");
    write_dirty_micro_gap_box_step(&dirty_path);

    let registry = strict_registry();
    let mut session = Session::new();

    // 1. Stage 3 diagnostic-only doc.import_step
    let imported = call_session(
        &registry,
        &mut session,
        "doc.import_step",
        json!({ "path": dirty_path.display().to_string() }),
    )
    .expect("import dirty STEP");
    assert_eq!(imported["closed"], json!(false));
    assert!(imported["open_edges"].as_u64().unwrap() >= 2);
    let body_id = imported["id"].as_str().unwrap().to_owned();

    // 2. Explicit doc.heal repairs seam & promotes closed sheet -> closed solid
    let healed = call_session(
        &registry,
        &mut session,
        cadio_model::commands::HEAL,
        json!({ "id": body_id, "sew_tolerance": 0.02 }),
    )
    .expect("heal dirty STEP");
    assert_eq!(healed["closed_after"], json!(true));
    assert!(healed["sewn_edges"].as_u64().unwrap() >= 1);
    let healed_body = session
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .and_then(|f| f.body.as_deref())
        .expect("healed body");
    assert!(body_is_closed(healed_body));
    let healed_vol = mass::volume(healed_body);
    assert!((healed_vol - 12000.0).abs() < 2.0);

    // 3. Secondary fillet edit directly on the healed imported body
    let vertical_edge_idx = healed_body
        .edges
        .iter()
        .position(|e| {
            let p0 = healed_body.vertex(e.vertices[0]).unwrap().point;
            let p1 = healed_body.vertex(e.vertices[1]).unwrap().point;
            (p0.x - p1.x).abs() < 1e-4 && (p0.y - p1.y).abs() < 1e-4
        })
        .expect("vertical edge index");
    let filleted = call_session(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({ "id": body_id, "edges": [vertical_edge_idx], "radius": 2.0 }),
    )
    .expect("fillet healed body");
    let filleted_vol = filleted["volume"].as_f64().unwrap();
    assert!(filleted_vol < healed_vol);

    // Undo fillet so we also exercise a through-bore boolean hole removal on the healed body.
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo fillet");
    let tool = call_session(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 5.0, "height": 16.0 }),
    )
    .expect("hole tool cylinder");
    let tool_id = tool["id"].as_str().unwrap().to_owned();
    session
        .place_feature(&tool_id, Placement::at(0.0, 0.0, 0.0))
        .expect("center bore cylinder");
    let holed = call_session(
        &registry,
        &mut session,
        cadio_model::commands::BOOLEAN,
        json!({ "a": body_id, "b": tool_id, "operation": "difference" }),
    )
    .expect("cut bore through healed body");
    let holed_id = holed["id"].as_str().unwrap().to_owned();
    let holed_vol = holed["volume"].as_f64().unwrap();
    let expected_holed = 12000.0 - PI * 25.0 * 10.0;
    assert!(
        (holed_vol - expected_holed).abs() < 2.0,
        "holed_vol={holed_vol} vs expected={expected_holed}"
    );

    // 4. Re-export valid STEP, STL, and 3MF
    let out_step = tmp.path("healed_bored.step");
    let out_stl = tmp.path("healed_bored.stl");
    let out_3mf = tmp.path("healed_bored.3mf");

    call_session(
        &registry,
        &mut session,
        "doc.export_step",
        json!({ "id": holed_id, "path": out_step.display().to_string() }),
    )
    .expect("export step");
    let (step_back, step_rep) = read_step_with_report(&out_step).expect("reimport step");
    assert!(step_rep.diagnostic.closed);
    assert_eq!(step_rep.diagnostic.open_edges, 0);
    assert!((mass::volume(&step_back) - holed_vol).abs() < 1e-4);

    call_session(
        &registry,
        &mut session,
        "doc.export_stl",
        json!({ "id": holed_id, "path": out_stl.display().to_string(), "binary": true }),
    )
    .expect("export stl");
    assert!(std::fs::metadata(&out_stl).unwrap().len() > 84);

    call_session(
        &registry,
        &mut session,
        "doc.export_3mf",
        json!({ "id": holed_id, "path": out_3mf.display().to_string() }),
    )
    .expect("export 3mf");
    let mf_model = read_3mf(&out_3mf).expect("read exported 3mf");
    assert!(!mf_model.objects.is_empty());
    assert!(!mf_model.objects[0].triangles.is_empty());
}

fn validate_pdf_stream_ascii(bytes: &[u8]) -> String {
    assert!(bytes.starts_with(b"%PDF-1.4\n"));
    let text = String::from_utf8_lossy(bytes);
    assert!(text.contains("xref\n"));
    assert!(text.ends_with("%%EOF\n"));
    let stream_marker = b"stream\n";
    let start = bytes
        .windows(stream_marker.len())
        .position(|w| w == stream_marker)
        .expect("stream")
        + stream_marker.len();
    let end = bytes[start..]
        .windows(b"\nendstream".len())
        .position(|w| w == b"\nendstream")
        .expect("endstream")
        + start;
    let stream_bytes = &bytes[start..end];
    assert!(
        stream_bytes.iter().all(|b| b.is_ascii()),
        "PDF content stream must remain pure 7-bit ASCII/WinAnsi"
    );
    String::from_utf8(stream_bytes.to_vec()).expect("ASCII stream")
}

fn build_session_drawing(session: &Session) -> EngineeringDrawing {
    let placed: Vec<(String, std::borrow::Cow<'_, Body>)> = session
        .computed_features()
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden)
        .filter_map(|feature| {
            let body = feature.body.as_ref()?;
            Some((feature.id.clone(), feature.placement.apply_body(body)))
        })
        .collect();
    let refs: Vec<(&str, &Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    build_engineering_drawing(
        &refs,
        session.title_block(),
        Some((SectionPlane::xz(0.0), ProjectionView::Front)),
        Tolerance::default(),
    )
}

#[test]
fn tolerance_and_gdt_annotated_drawing_exports_svg_pdf_and_dxf() {
    let tmp = TempDirGuard::new("drawing-gdt");
    let registry = strict_registry();
    let mut session = Session::new();

    let plate = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 50.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("plate");
    let plate_id = plate["id"].as_str().unwrap().to_owned();
    call_session(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": plate_id, "radius": 6.0 }),
    )
    .expect("bore");
    call_session(
        &registry,
        &mut session,
        "doc.set_title_block",
        json!({
            "title": "Precision Bearing Plate",
            "part_number": "PBP-104",
            "author": "Cadio",
            "revision": "B"
        }),
    )
    .expect("title block");

    let drawing = build_session_drawing(&session);
    let mut overlay = DrawingGdtOverlay::default();
    overlay
        .top
        .dimension_tolerances
        .push((0, DimensionalTolerance::Symmetric(0.05)));
    overlay.top.toleranced_dimensions.push(TolerancedDimension {
        dimension: DrawingDimension::Diameter {
            center: [0.0, 0.0],
            radius: 6.0,
            leader_angle: 0.65,
            value: 12.0,
            label: "Ø12.00".to_owned(),
        },
        tolerance: Some(DimensionalTolerance::Bilateral {
            upper: 0.02,
            lower: 0.01,
        }),
    });
    overlay
        .top
        .feature_control_frames
        .push(FeatureControlFrame {
            characteristic: GdtCharacteristic::Concentricity,
            diameter_zone: true,
            tolerance: 0.02,
            datums: vec!["A".to_owned(), "B".to_owned()],
            anchor: [6.0, 0.0],
            frame_pos: [18.0, 10.0],
        });
    overlay
        .front
        .feature_control_frames
        .push(FeatureControlFrame {
            characteristic: GdtCharacteristic::Flatness,
            diameter_zone: false,
            tolerance: 0.03,
            datums: vec![],
            anchor: [0.0, -5.0],
            frame_pos: [14.0, -12.0],
        });
    overlay
        .right
        .feature_control_frames
        .push(FeatureControlFrame {
            characteristic: GdtCharacteristic::Perpendicularity,
            diameter_zone: false,
            tolerance: 0.05,
            datums: vec!["A".to_owned()],
            anchor: [15.0, 0.0],
            frame_pos: [22.0, 6.0],
        });
    overlay.top.datums.push(DatumSymbol {
        label: "A".to_owned(),
        anchor: [-25.0, 0.0],
        tag_pos: [-34.0, 0.0],
    });
    overlay.top.datums.push(DatumSymbol {
        label: "B".to_owned(),
        anchor: [0.0, -15.0],
        tag_pos: [0.0, -24.0],
    });

    // 1. SVG export
    let svg_path = tmp.path("annotated.svg");
    write_svg_engineering_drawing_annotated(&drawing, &overlay, Unit::Millimetre, &svg_path)
        .expect("write annotated svg");
    let svg = svg_engineering_drawing_annotated(&drawing, &overlay, Unit::Millimetre);
    assert!(svg.contains("<g id=\"gdt\""));
    assert!(svg.contains("±0.05"), "symmetric tolerance missing in SVG");
    assert!(
        svg.contains("+0.02/-0.01"),
        "bilateral tolerance missing in SVG"
    );
    assert!(
        svg.contains("Ø12.00 +0.02/-0.01"),
        "toleranced diameter missing in SVG"
    );
    assert!(svg.contains("▱"), "flatness symbol missing in SVG");
    assert!(svg.contains("⊥"), "perpendicularity symbol missing in SVG");
    assert!(svg.contains("◎"), "concentricity symbol missing in SVG");
    assert!(svg.contains("Ø0.02"), "GD&T Ø0.02 zone missing in SVG");
    assert!(svg.contains(">A<") && svg.contains(">B<"));

    // 2. Vector PDF export
    let pdf_path = tmp.path("annotated.pdf");
    write_pdf_drawing_annotated(&drawing, &overlay, Unit::Millimetre, &pdf_path)
        .expect("write annotated pdf");
    let pdf_bytes =
        pdf_drawing_annotated_bytes(&drawing, &overlay, Unit::Millimetre).expect("pdf bytes");
    let pdf_bytes_again =
        pdf_drawing_annotated_bytes(&drawing, &overlay, Unit::Millimetre).expect("deterministic");
    assert_eq!(pdf_bytes, pdf_bytes_again);
    let stream = validate_pdf_stream_ascii(&pdf_bytes);
    assert!(
        stream.contains("\\2610.05"),
        "WinAnsi ±0.05 missing in PDF:\n{stream}"
    );
    assert!(
        stream.contains("+0.02/-0.01"),
        "bilateral tolerance missing in PDF"
    );
    assert!(
        stream.contains("\\33012.00 +0.02/-0.01"),
        "WinAnsi Ø12.00 missing in PDF"
    );
    assert!(stream.contains("\\3300.02"), "WinAnsi Ø0.02 missing in PDF");
    assert!(stream.contains("(A) Tj") && stream.contains("(B) Tj"));
    assert!(
        stream.lines().filter(|l| l.ends_with(" c")).count() >= 8,
        "concentricity GD&T circles & bore should emit Bezier curves"
    );

    // Invalid tolerance rejected cleanly.
    let mut bad_overlay = overlay.clone();
    bad_overlay.top.feature_control_frames[0].tolerance = -0.01;
    assert!(matches!(
        pdf_drawing_annotated_bytes(&drawing, &bad_overlay, Unit::Millimetre),
        Err(PdfError::InvalidInput(_))
    ));

    // 3. DXF export
    let dxf_path = tmp.path("annotated.dxf");
    write_dxf_engineering_drawing_annotated(&drawing, &overlay, Unit::Millimetre, &dxf_path)
        .expect("write annotated dxf");
    let dxf = dxf_engineering_drawing_annotated_text(&drawing, &overlay, Unit::Millimetre);
    assert!(
        dxf.is_ascii(),
        "DXF AC1009 output must stay pure 7-bit ASCII"
    );
    let parsed = read_dxf_str(&dxf).expect("parse annotated dxf");
    assert!(parsed.layers.iter().any(|l| l.name == LAYER_DIMENSIONS));
    assert!(parsed.layers.iter().any(|l| l.name == LAYER_GDT));
    let texts: Vec<&str> = parsed
        .entities
        .iter()
        .filter_map(|e| match e {
            DxfEntity::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t.contains("+/-0.05")));
    assert!(texts.iter().any(|t| t.contains("%%c12.00 +0.02/-0.01")));
    assert!(texts.contains(&"%%c0.02"));
    assert!(texts.contains(&"A") && texts.contains(&"B"));
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn open_shell_window(width: f32, height: f32, scale: f32, dark: bool) -> (State, Mounted) {
    let mut ui = Mounted::sized(Workbench::new(), width, height);
    if !dark {
        ui.call("ui.toggle_theme", serde_json::json!({})).unwrap();
    }
    let _ = scale;
    (ui.state.clone(), ui)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn desktop_drawing_view_renders_with_title_block_and_section_in_dark_and_light_themes() {
    for dark in [true, false] {
        let (handle, mut visual) = open_shell_window(1280.0, 720.0, 1.0, dark);
        let view_state = {
            let shell = &mut *handle.borrow_mut();
            let plate = shell
                .call(
                    cadio_model::commands::CREATE_BODY,
                    json!({ "width": 40.0, "height": 25.0, "below": 4.0, "above": 4.0 }),
                )
                .expect("body");
            let plate_id = plate.result["id"].as_str().unwrap().to_owned();
            shell
                .call("doc.cut_hole", json!({ "id": plate_id, "radius": 4.0 }))
                .expect("hole");
            shell
                .call(
                    "doc.set_title_block",
                    json!({
                        "title": "Bearing Housing",
                        "part_number": "BH-202",
                        "author": "Cadio",
                        "revision": "A"
                    }),
                )
                .expect("title block");
            shell
                .call(
                    "ui.drawing_view",
                    json!({ "open": true, "include_section": true }),
                )
                .expect("open drawing view")
                .result
        };
        assert_eq!(view_state["open"], json!(true));
        assert_eq!(view_state["include_section"], json!(true));
        assert_eq!(view_state["view_count"], json!(5));
        visual.frame();

        let all = visual.handles();
        let view = find_handle(&all, "drawing:view");
        let canvas = find_handle(&all, "drawing:canvas");
        assert!(view.width > 400.0 && view.height > 300.0);
        assert!(canvas.width > 400.0 && canvas.height > 300.0);
    }
}

#[test]
fn drawing_diameter_requires_a_circular_edge_without_changing_the_sheet_on_refusal() {
    let registry = strict_registry();
    let mut session = Session::new();
    let plate = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width": 24.0, "height": 16.0, "below": 2.0, "above": 2.0}),
    )
    .expect("plate")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call_session(
        &registry,
        &mut session,
        "doc.create_drawing_sheet",
        json!({"name":"sheet","size":"a4"}),
    )
    .expect("sheet");
    call_session(
        &registry,
        &mut session,
        "doc.add_drawing_view",
        json!({"sheet":"sheet","view":"aux","kind":"auxiliary","view_direction_mm":[1.0,2.0,3.0]}),
    )
    .expect("oblique view");
    let diameter = json!({"sheet":"sheet","view":"aux","body":plate,"kind":"diameter"});
    let revision = session.revision();
    let undo_depth = session.undo_depth();
    let before = session.drawing_sheet("sheet").unwrap().clone();
    let body = session.features()[0].body.as_ref().unwrap();
    let edge_id = body.edges[0].id.value(); // All edges of this rectangular plate are straight.
    let mut explicit = diameter.clone();
    explicit["entity_id"] = json!(edge_id);
    for request in [explicit, diameter.clone()] {
        let err = call_session(
            &registry,
            &mut session,
            "doc.add_drawing_annotation",
            request,
        )
        .expect_err("a straight edge has no diameter");
        assert!(
            matches!(err, CommandError::Refused(ref why) if why.contains("circular")),
            "{err}"
        );
        assert_eq!(session.revision(), revision);
        assert_eq!(session.undo_depth(), undo_depth);
        assert_eq!(session.drawing_sheet("sheet").unwrap(), &before);
    }

    call_session(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({"id":plate,"radius":4.0}),
    )
    .expect("bore of diameter eight");
    let stated = call_session(
        &registry,
        &mut session,
        "doc.add_drawing_annotation",
        diameter,
    )
    .expect("the bore supplies a circular rim");
    assert_eq!(
        stated["value_mm"],
        json!(8.0),
        "the model diameter stays true in an oblique view"
    );

    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":plate,"params":{"radius":6.0}}),
    )
    .expect("widen the bore");
    let sheet = session
        .resolve_drawing_sheet("sheet", false)
        .expect("resolved sheet");
    assert!(matches!(
        sheet.sheet.views[0].annotations[0].geometry,
        cadio_model::drawing::AnnotationGeometry::Diameter { value_mm: 12.0, .. }
    ));
    let tmp = TempDirGuard::new("diameter");
    let path = tmp.path("sheet.svg");
    call_session(
        &registry,
        &mut session,
        "doc.export_drawing_sheet",
        json!({"sheet":"sheet","path":path}),
    )
    .expect("export the resized sheet");
    let svg = std::fs::read_to_string(path).expect("exported SVG");
    assert!(svg.contains("Ø12.00"), "missing resized bore diameter");
}

#[test]
fn saved_drawing_reopens_with_its_views_and_live_dimensions() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("drawing-reopen");
    let saved = tmp.path("drawing.cadio");
    let baseline = tmp.path("before.svg");
    let reopened = tmp.path("after.svg");
    let edited = tmp.path("edited.svg");
    let mut session = Session::new();
    let export = |session: &mut Session, path: &std::path::Path| {
        call_session(
            &registry,
            session,
            "doc.export_drawing_sheet",
            json!({"sheet":"fabrication","path":path}),
        )
    };
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":40,"height":24,"below":5,"above":5}),
        ),
        ("doc.cut_hole", json!({"id":"f1","radius":4})),
        (
            "doc.create_drawing_sheet",
            json!({"name":"fabrication","size":"a3","scale":1.25}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"fabrication","view":"top","kind":"orthographic","direction":"top","origin_mm":[20,40]}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"fabrication","view":"aux","kind":"auxiliary","view_direction_mm":[1,2,3],"origin_mm":[160,100]}),
        ),
        (
            "doc.add_drawing_annotation",
            json!({"sheet":"fabrication","view":"aux","kind":"diameter","body":"f1","tolerance":"symmetric","plus_minus":0.1,"datums":["A"]}),
        ),
        (
            "doc.set_title_block",
            json!({"title":"Bored plate","part_number":"PL-04","revision":"C"}),
        ),
    ] {
        call_session(&registry, &mut session, id, params)
            .unwrap_or_else(|err| panic!("{id}: {err}"));
    }
    let before = export(&mut session, &baseline).expect("export before saving");
    assert_eq!(before["views"], json!(["aux", "top"]));
    assert_eq!(before["annotations"], 1);
    let source = std::fs::read_to_string(&baseline).unwrap();
    for text in ["Ø8.00", "Bored plate", "PL-04"] {
        assert!(source.contains(text), "{text} missing from the drawing");
    }
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();

    let mut fresh = Session::new();
    call_session(&registry, &mut fresh, "doc.open", json!({"path":saved})).unwrap();
    let after = export(&mut fresh, &reopened).expect("export the reopened sheet");
    assert_eq!(after["views"], before["views"]);
    assert_eq!(after["annotations"], before["annotations"]);
    assert_eq!(after["size_mm"], before["size_mm"]);
    assert_eq!(std::fs::read_to_string(reopened).unwrap(), source);

    call_session(
        &registry,
        &mut fresh,
        "doc.set_params",
        json!({"id":"f1","params":{"radius":6}}),
    )
    .unwrap();
    export(&mut fresh, &edited).expect("export after editing the reopened model");
    assert!(std::fs::read_to_string(edited).unwrap().contains("Ø12.00"));
}

#[test]
fn an_implicit_diameter_tracks_the_hole_in_a_rounded_plate_and_refuses_two_holes() {
    let registry = strict_registry();
    let mut session = Session::new();
    let tmp = TempDirGuard::new("diameter-target");
    let saved = tmp.path("plate.cadio");
    let output = tmp.path("plate.svg");
    for (command, p) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":3})),
        ("doc.create_cylinder", json!({"radius":4,"height":20})),
        ("doc.place", json!({"id":"f2","x":15})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        (
            "doc.create_drawing_sheet",
            json!({"name":"sheet","size":"a4"}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"sheet","view":"top","kind":"orthographic","direction":"top"}),
        ),
    ] {
        call_session(&registry, &mut session, command, p).unwrap();
    }
    let add = "doc.add_drawing_annotation";
    let diameter = |id: &str| json!({"sheet":"sheet","view":"top","kind":"diameter","body":id});
    let measured = call_session(&registry, &mut session, add, diameter("f3")).unwrap();
    assert_eq!(measured["label"], "Ø8.00");
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();
    let mut fresh = Session::new();
    call_session(&registry, &mut fresh, "doc.open", json!({"path":saved})).unwrap();
    call_session(
        &registry,
        &mut fresh,
        "doc.set_params",
        json!({"id":"f2","params":{"radius":5}}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut fresh,
        "doc.export_drawing_sheet",
        json!({"sheet":"sheet","path":output}),
    )
    .unwrap();
    assert!(std::fs::read_to_string(output).unwrap().contains("Ø10.00"));

    for (cmd, p) in [
        ("doc.create_cylinder", json!({"radius":3.5,"height":20})),
        ("doc.place", json!({"id":"f4","x":-15})),
        ("doc.cut", json!({"target":"f3","tool":"f4"})),
    ] {
        call_session(&registry, &mut session, cmd, p).unwrap();
    }
    let before = session.drawing_sheet("sheet").unwrap().clone();
    let undo = session.undo_depth();
    let error = call_session(&registry, &mut session, add, diameter("f5"))
        .expect_err("two holes require an explicit choice");
    assert!(error.to_string().contains("entity_id"), "{error}");
    assert_eq!(session.undo_depth(), undo);
    assert_eq!(session.drawing_sheet("sheet"), Some(&before));
    let body = session
        .document_feature("f5")
        .unwrap()
        .body
        .as_ref()
        .unwrap();
    let rim = body
        .edges
        .iter()
        .find(|edge| {
            matches!(
                body.curve(edge.curve),
                Some(cadio_model::CurveDef::Circle { centre, radius, .. })
                    if centre.x < 0. && (*radius - 3.5).abs() < 1e-4
            )
        })
        .expect("second bore");
    let mut target = diameter("f5");
    target["entity_id"] = json!(rim.id.value());
    let selected = call_session(&registry, &mut session, add, target).unwrap();
    assert_eq!(selected["label"], "Ø7.00");
}

#[test]
fn exported_height_stays_off_the_part_after_resize_and_reopen() {
    use cadio_app::session::driver::Driver;
    let tmp = TempDirGuard::new("height");
    let file = tmp.path("housing.cadio");
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_body",
            json!({"width":100,"height":65,"above":15,"below":15}),
        )
        .unwrap();
    let body = driver.session().features()[0].body.as_deref().unwrap();
    let side = body
        .edges
        .iter()
        .find(|edge| {
            let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
            a.x == 50. && b.x == 50. && a.y == -32.5 && b.y == -32.5
        })
        .unwrap()
        .id
        .value();
    for (command, params) in [
        (
            "doc.create_drawing_sheet",
            json!({"name":"PCB","size":"a3","scale":1.}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"PCB","view":"front","kind":"orthographic","direction":"front","origin_mm":[100,85]}),
        ),
        (
            "doc.add_drawing_annotation",
            json!({"sheet":"PCB","view":"front","kind":"linear","body":"f1","entity_id":side,"start_mm":[50,-15],"end_mm":[50,15],"offset_mm":[65,0]}),
        ),
        ("doc.save", json!({"path":file})),
    ] {
        driver.call(command, params).unwrap();
    }
    let mut fresh = Driver::new();
    fresh.call("doc.open", json!({"path":file})).unwrap();
    fresh
        .call("doc.set_params", json!({"id":"f1","params":{"above":23}}))
        .unwrap();
    let path = tmp.path("housing.svg");
    fresh
        .call(
            "doc.export_drawing_sheet",
            json!({"sheet":"PCB","path":path}),
        )
        .unwrap();
    let svg = std::fs::read_to_string(path).unwrap();
    let dimensions = svg.split_once(r#"id="dimensions""#).unwrap().1;
    assert!(dimensions.contains(">38.00</text>"));
    // The projected right edge is at x=200. The dimension belongs 15 mm beyond it.
    assert!(
        dimensions.contains(r#"<line x1="215" y1="212" x2="215" y2="174""#),
        "{dimensions}"
    );
}

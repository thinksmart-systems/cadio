//! End-to-end STEP interoperability, B-Rep healing, secondary modeling, 3D re-export,
//! and tolerance / GD&T annotated engineering drawing tests (`SVG`, `PDF`, `DXF`, and desktop UI).

use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{
    CommandError, HandleInfo, ParamCheck, Placement, Registry, Session, UiSnapshot, body_is_closed,
    builtin,
};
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
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-interop-drawing-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn call_session(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: Value,
) -> Result<Value, CommandError> {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .map(|o| o.result)
}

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
                 #9001=UNSUPPORTED_PRESENTATION_ITEM('spare label');\n\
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
    assert!(error.to_string().contains("UNSUPPORTED_PRESENTATION_ITEM"));
    assert!(empty.features().is_empty());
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

fn open_shell_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
) -> (gpui_kit::WindowHandle<Shell>, gpui_kit::VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(dark, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(scale);
            shell
        },
    );
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.render_frame(cx));
    (handle, visual)
}

fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

#[gpui_kit::test]
fn desktop_drawing_view_renders_with_title_block_and_section_in_dark_and_light_themes(
    cx: &mut TestAppContext,
) {
    for dark in [true, false] {
        let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, dark);
        let view_state = handle
            .update(&mut visual, |shell, _, cx| {
                let plate = shell
                    .call(
                        cadio_model::commands::CREATE_BODY,
                        json!({ "width": 40.0, "height": 25.0, "below": 4.0, "above": 4.0 }),
                        cx,
                    )
                    .expect("body");
                let plate_id = plate.result["id"].as_str().unwrap().to_owned();
                shell
                    .call("doc.cut_hole", json!({ "id": plate_id, "radius": 4.0 }), cx)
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
                        cx,
                    )
                    .expect("title block");
                shell
                    .call(
                        "ui.drawing_view",
                        json!({ "open": true, "include_section": true }),
                        cx,
                    )
                    .expect("open drawing view")
                    .result
            })
            .expect("setup drawing view");
        assert_eq!(view_state["open"], json!(true));
        assert_eq!(view_state["include_section"], json!(true));
        assert_eq!(view_state["view_count"], json!(5));
        visual.update(|window, cx| window.render_frame(cx));

        let all = visual.update(|_, cx| handles::snapshot(cx));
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
fn an_outline_follows_its_projected_edge_after_a_source_edit_and_reopen() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("projected-sketch");
    let saved = tmp.path("linked-sketch.cadio");
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();

    let edge_index = projected_triangle(&registry, &mut session, "f1");

    let expect_projected_endpoints = |session: &mut Session| {
        let result = call_session(
            &registry,
            session,
            "sketch.project_edge",
            json!({"entity":"f1","edge":edge_index}),
        )
        .unwrap();
        let endpoints: [cadio_model::Point2; 2] =
            serde_json::from_value(result["link"]["points"].clone()).unwrap();
        let outline = &session.features()[1];
        for endpoint in endpoints {
            assert!(
                outline
                    .body
                    .as_ref()
                    .unwrap()
                    .vertices
                    .iter()
                    .any(|vertex| {
                        let point = outline.placement.apply(vertex.point);
                        endpoint.distance(cadio_model::Point2::new(point.x, point.y)) < 1e-8
                    }),
                "outline missed projected endpoint {endpoint:?}"
            );
        }
    };
    expect_projected_endpoints(&mut session);
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f2","x":3.0}),
    )
    .unwrap();
    expect_projected_endpoints(&mut session);

    let edit = |session: &mut Session, width| {
        call_session(
            &registry,
            session,
            "doc.set_params",
            json!({"id":"f1","params":{"width":width}}),
        )
        .unwrap()
    };
    let expect_prism = |session: &Session, volume: f64| {
        assert!((session.features()[1].volume().unwrap() - volume).abs() < 1e-8);
    };

    edit(&mut session, 30.0);
    expect_prism(&session, 150.0);
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();

    let mut reopened = Session::new();
    call_session(&registry, &mut reopened, "doc.open", json!({"path":saved})).unwrap();
    expect_prism(&reopened, 150.0);
    edit(&mut reopened, 24.0);
    expect_prism(&reopened, 120.0);
    expect_projected_endpoints(&mut reopened);
    let revision = reopened.revision();
    let error = call_session(
        &registry,
        &mut reopened,
        "doc.place",
        json!({"id":"f1","roll":90.0}),
    )
    .expect_err("a collapsed source edge refuses the whole edit");
    assert!(matches!(error, CommandError::Refused(_)), "{error}");
    assert_eq!(reopened.revision(), revision);
    assert_eq!(reopened.features()[0].placement.roll, 0.0);
    expect_prism(&reopened, 120.0);
    let blocked = call_session(
        &registry,
        &mut reopened,
        "doc.delete_feature",
        json!({"id":"f1"}),
    )
    .expect_err("a referenced source cannot disappear");
    assert!(blocked.to_string().contains("sketch `f2`"), "{blocked}");
    assert_eq!(reopened.revision(), revision);
    let step = tmp.path("projected.step");
    call_session(
        &registry,
        &mut reopened,
        "doc.export_step",
        json!({"id":"f2","path":step}),
    )
    .unwrap();
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let checked = std::process::Command::new(reader)
            .arg(&step)
            .args(["5", "120"])
            .status()
            .unwrap();
        assert!(
            checked.success(),
            "projected sketch must export a valid 120 mm³ solid"
        );
    }
}

fn projected_triangle(registry: &Registry, session: &mut Session, source: &str) -> usize {
    projected_triangle_on(registry, session, source, None)
}

fn projected_triangle_on(
    registry: &Registry,
    session: &mut Session,
    source: &str,
    plane: Option<&str>,
) -> usize {
    let (edge_index, link, [a, b]) = (0..12)
        .find_map(|edge| {
            let result = call_session(
                registry,
                session,
                "sketch.project_edge",
                json!({"entity":source,"edge":edge,"plane":plane}),
            )
            .ok()?;
            let points: [cadio_model::Point2; 2] =
                serde_json::from_value(result["link"]["points"].clone()).ok()?;
            ((points[0].distance(points[1]) - 20.0).abs() < 1e-9)
                .then(|| (edge, result["link"].clone(), points))
        })
        .expect("headless projection of a 20 mm edge");
    let normal = [(a.y - b.y) / 20.0, (b.x - a.x) / 20.0];
    let tip = [a.x + normal[0] * 5.0, a.y + normal[1] * 5.0];
    let outline = call_session(
        registry,
        session,
        "doc.create_profile",
        json!({
            "points": [[a.x,a.y],[b.x,b.y],tip],
            "plane": plane,
            "projections": [{"entity":source,"edge":link["edge"],"vertices":[0,1]}],
            "below": 1.0, "above": 1.0
        }),
    )
    .unwrap();
    assert!((outline["volume"].as_f64().unwrap() - 100.0).abs() < 1e-8);
    call_session(
        registry,
        session,
        "doc.set_constraints",
        json!({
            "id":outline["id"], "constraints":[{"kind":"horizontal","segment":0}]
        }),
    )
    .unwrap();

    edge_index
}

#[test]
fn a_projected_outline_follows_a_mated_child_when_its_parent_moves() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({"definition":"f1","x":15.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f2");
    let expect_link = |session: &Session| {
        let outline = session.sketch_edit_data("f3").unwrap();
        let child_min = session.features()[1].placement.x - 10.0;
        assert!(
            (outline.points[0][0].min(outline.points[1][0]) - child_min).abs() < 1e-8,
            "outline endpoints {:?}, mated child x = {}",
            &outline.points[..2],
            child_min + 10.0
        );
    };
    expect_link(&session);
    call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id":"fastener",
            "parent":{"entity":"f1","origin":[0.0,0.0,0.0],"normal":[0.0,0.0,1.0],"ref_axis":[1.0,0.0,0.0]},
            "child":{"entity":"f2","origin":[0.0,0.0,0.0],"normal":[0.0,0.0,1.0],"ref_axis":[1.0,0.0,0.0]},
            "kind":{"kind":"fastened","offset":[20.0,0.0,0.0]}
        }),
    )
    .unwrap();
    expect_link(&session);
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f1","x":12.0}),
    )
    .unwrap();
    assert!((session.features()[1].placement.x - 32.0).abs() < 1e-8);
    expect_link(&session);

    call_session(
        &registry,
        &mut session,
        "doc.remove_mate",
        json!({"id":"fastener"}),
    )
    .unwrap();
    expect_link(&session);
    call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id":"slide",
            "parent":{"entity":"f1","origin":[0.0,0.0,0.0],"normal":[1.0,0.0,0.0],"ref_axis":[0.0,1.0,0.0]},
            "child":{"entity":"f2","origin":[0.0,0.0,0.0],"normal":[1.0,0.0,0.0],"ref_axis":[0.0,1.0,0.0]},
            "kind":{"kind":"slider","offset":20.0}
        }),
    )
    .unwrap();
    let before = session.features()[1].placement.x;
    for commit in [false, true] {
        call_session(
            &registry,
            &mut session,
            "doc.drag_dof",
            json!({"target":"slide","value":24.0,"commit":commit}),
        )
        .unwrap();
        let delta = if commit { 4.0 } else { 0.0 };
        assert!((session.features()[1].placement.x - before - delta).abs() < 1e-8);
        expect_link(&session);
    }
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    assert!((session.features()[1].placement.x - before).abs() < 1e-8);
    expect_link(&session);
}

#[test]
fn a_projected_outline_follows_an_occurrence_rebind() {
    let registry = strict_registry();
    let mut session = Session::new();
    for width in [20, 24] {
        call_session(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":width,"height":10.0,"below":1.0,"above":1.0}),
        )
        .unwrap();
    }
    call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({"definition":"f1"}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f3");
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f3","params":{"definition":"f2"}}),
    )
    .unwrap();
    assert!((session.features()[3].volume().unwrap() - 120.0).abs() < 1e-8);

    let revision = session.revision();
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f3","params":{"definition":"f4"}}),
    )
    .expect_err("an occurrence cannot show the profile that projects it");
    assert_eq!(session.revision(), revision);
    assert_eq!(session.features()[2].occurrence().unwrap().definition, "f2");
}

#[test]
fn a_projected_outline_uses_a_named_datum_plane() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("projected-datum");
    let saved = tmp.path("workplane.cadio");
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.create_datum_plane",
        json!({"name":"Workplane","plane":"xy","origin":[0.0,0.0,3.0]}),
    )
    .unwrap();
    projected_triangle_on(&registry, &mut session, "f1", Some("Workplane"));
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();

    let mut reopened = Session::new();
    call_session(&registry, &mut reopened, "doc.open", json!({"path":saved})).unwrap();
    call_session(
        &registry,
        &mut reopened,
        "doc.set_params",
        json!({"id":"f1","params":{"width":24.0}}),
    )
    .unwrap();
    let feature = &reopened.features()[2];
    assert!((feature.volume().unwrap() - 120.0).abs() < 1e-8);
    assert!(
        feature
            .body
            .as_ref()
            .unwrap()
            .vertices
            .iter()
            .all(|vertex| {
                (vertex.point.z - 2.0).abs() < 1e-8 || (vertex.point.z - 4.0).abs() < 1e-8
            })
    );
}

#[test]
fn a_fillet_cannot_remove_the_edge_a_sketch_projects() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":12.0,"height":10.0,"below":10.0,"above":10.0}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f1","roll":90.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");

    let features = session.features().to_vec();
    let revision = session.revision();
    let undo_depth = session.undo_depth();
    let error = call_session(
        &registry,
        &mut session,
        "doc.fillet",
        json!({"id":"f1","radius":1.0}),
    )
    .expect_err("the rounded corner no longer has a unique edge to project");
    assert!(matches!(error, CommandError::Refused(_)), "{error}");
    assert_eq!(session.features(), features);
    assert_eq!(session.revision(), revision);
    assert_eq!(session.undo_depth(), undo_depth);
}

#[test]
fn a_projected_outline_follows_a_direct_face_move_and_undo() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");

    let body = session.features()[0].body.as_ref().unwrap();
    let end = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            matches!(body.surface(face.surface),
            Some(cadio_model::SurfaceDef::Plane { origin, normal })
                if (origin.x - 10.0).abs() < 1e-8 && normal.x.abs() > 0.99)
        })
        .expect("box face at the positive x end")
        .id
        .value();
    call_session(
        &registry,
        &mut session,
        "doc.move_faces",
        json!({"id":"f1","faces":[end],"translation":[4.0,0.0,0.0]}),
    )
    .unwrap();
    assert!((session.features()[1].volume().unwrap() - 120.0).abs() < 1e-8);
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    assert!((session.features()[1].volume().unwrap() - 100.0).abs() < 1e-8);
    call_session(&registry, &mut session, "doc.redo", json!({})).unwrap();
    assert!((session.features()[1].volume().unwrap() - 120.0).abs() < 1e-8);

    let moved_source = session.features()[0].body.as_ref().unwrap().clone();
    let before = session.sketch_edit_data("f2").unwrap().points;
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f1","x":3.0}),
    )
    .unwrap();
    assert!(
        std::sync::Arc::ptr_eq(session.features()[0].body.as_ref().unwrap(), &moved_source),
        "moving a source preserves its edited B-Rep"
    );
    let after = session.sketch_edit_data("f2").unwrap().points;
    for ([x, y], [u, v]) in after[..2].iter().zip(&before[..2]) {
        assert!((x - u - 3.0).abs() < 1e-8 && (y - v).abs() < 1e-8);
    }
    assert!((session.features()[1].volume().unwrap() - 120.0).abs() < 1e-8);
}

#[test]
fn a_projected_outline_keeps_dimensions_on_its_free_geometry() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");

    call_session(
        &registry,
        &mut session,
        "doc.dimension",
        json!({"id":"f2","segment":1,"kind":"length","value":22.0}),
    )
    .unwrap();
    let expect_length = |session: &Session| {
        let profile = session.sketch_edit_data("f2").unwrap();
        let [[x1, y1], [x2, y2]] = [profile.points[1], profile.points[2]];
        assert!(((x1 - x2).hypot(y1 - y2) - 22.0).abs() < 1e-6);
    };
    expect_length(&session);
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f1","params":{"width":24.0}}),
    )
    .unwrap();
    expect_length(&session);

    let revision = session.revision();
    let error = call_session(
        &registry,
        &mut session,
        "doc.dimension",
        json!({"id":"f2","segment":0,"kind":"length","value":21.0}),
    )
    .expect_err("a dimension cannot move a projected endpoint");
    assert!(error.to_string().contains("projected vertex"), "{error}");
    assert_eq!(session.revision(), revision);
    expect_length(&session);
}

#[test]
fn an_outline_follows_a_source_edit_while_it_is_rolled_back() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");
    call_session(&registry, &mut session, "doc.rollback", json!({"index":1})).unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f1","params":{"width":30.0}}),
    )
    .unwrap();
    call_session(&registry, &mut session, "doc.rollback", json!({"index":2})).unwrap();
    let volume = session.computed_features()[1].volume().unwrap();
    assert!((volume - 150.0).abs() < 1e-8, "projected volume {volume}");
}

#[test]
fn a_projected_mirror_of_an_occurrence_follows_the_definition() {
    let registry = strict_registry();
    let mut session = Session::new();
    for (command, params) in [
        ("doc.create_body", json!({"width":20.0,"height":10.0})),
        ("doc.occurrence", json!({"definition":"f1","x":8.0})),
        ("doc.mirror", json!({"id":"f2","plane":"yz"})),
    ] {
        call_session(&registry, &mut session, command, params).unwrap();
    }
    projected_triangle(&registry, &mut session, "f3");
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f1","params":{"width":30.0}}),
    )
    .unwrap();
    let volume = session.features()[3].volume().unwrap();
    assert!((volume - 150.0).abs() < 1e-8, "projected volume {volume}");
}

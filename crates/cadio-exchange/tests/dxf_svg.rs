#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_exchange::{
    DxfEntity, DxfError, LAYER_CENTER, LAYER_HATCH, LAYER_HIDDEN, LAYER_PROFILE, LAYER_SILHOUETTE,
    LAYER_VISIBLE, dxf_profile_text, dxf_projection_text, dxf_sheet_text, read_dxf, read_dxf_str,
    svg_engineering_drawing, svg_profile, svg_projection, svg_sheet, write_dxf_profile,
    write_dxf_projection, write_dxf_sheet, write_svg_engineering_drawing, write_svg_profile,
    write_svg_projection, write_svg_sheet,
};
use cadio_kernel::capability::Limit;
use cadio_kernel::hlr::{
    ProjectedCurve2D, ProjectedEdgeKind, ProjectedSegment, ProjectionView, SectionPlane,
    TitleBlock, build_engineering_drawing, orthographic_sheet, project_body, project_scene,
    project_section_view,
};
use cadio_kernel::{Hole, cut_through_hole, extrude};
use cadio_model::{Point2, Profile, Segment, Tolerance, Turn, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-exchange-2d-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

fn bored_block(tol: Tolerance) -> cadio_model::Body {
    let block = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("block");
    cut_through_hole(&block, Hole::at(0.0, 0.0, 6.0)).expect("bored block")
}

#[test]
fn hlr_projection_with_visible_hidden_and_silhouette_round_trips_dxf_and_svg() {
    let tol = Tolerance::default();
    let body = bored_block(tol);
    let cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("cylinder")
    .translated([35.0, 0.0, 0.0]);
    let proj = project_scene(
        &[("bored_block", &body), ("cyl", &cyl)],
        ProjectionView::Front,
        tol,
    );

    let expected_visible = proj
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Visible)
        .count();
    let expected_hidden = proj
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hidden)
        .count();
    let expected_sil = proj
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    assert!(expected_visible > 0);
    assert!(expected_hidden > 0);
    assert!(expected_sil > 0);

    let dxf_path = scratch("bored_front.dxf");
    write_dxf_projection(&proj, Unit::Millimetre, &dxf_path).expect("write dxf");
    let dxf_text = dxf_projection_text(&proj, Unit::Millimetre);
    assert!(dxf_text.contains("AC1009"));
    assert!(dxf_text.contains("$INSUNITS"));

    let parsed = read_dxf(&dxf_path).expect("read dxf");
    assert_eq!(parsed.acad_version, "AC1009");
    assert_eq!(parsed.unit, Some(Unit::Millimetre));
    assert!(parsed.linetypes.contains(&"CONTINUOUS".to_owned()));
    assert!(parsed.linetypes.contains(&"DASHED".to_owned()));
    assert!(parsed.linetypes.contains(&"CENTER".to_owned()));
    assert_eq!(parsed.layers.len(), 6);
    assert!(parsed.layers.iter().any(|l| l.name == LAYER_CENTER));
    assert!(parsed.layers.iter().any(|l| l.name == LAYER_HATCH));
    assert_eq!(parsed.entities.len(), proj.segments.len());

    let got_visible = parsed
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_VISIBLE)
        .count();
    let got_hidden = parsed
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_HIDDEN)
        .count();
    let got_sil = parsed
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_SILHOUETTE)
        .count();
    assert_eq!(got_visible, expected_visible);
    assert_eq!(got_hidden, expected_hidden);
    assert_eq!(got_sil, expected_sil);

    // Also test top view where the bore appears as a Circle.
    let top_proj = project_body(&body, "bored_block", ProjectionView::Top, tol);
    let top_dxf = read_dxf_str(&dxf_projection_text(&top_proj, Unit::Inch)).expect("read top dxf");
    assert_eq!(top_dxf.unit, Some(Unit::Inch));
    let has_r6_circle = top_dxf.entities.iter().any(|e| match e {
        DxfEntity::Circle { radius, .. } => (*radius - 6.0).abs() < 1e-6,
        _ => false,
    });
    assert!(has_r6_circle, "top view must preserve R=6 bore circle");

    let svg_path = scratch("bored_front.svg");
    write_svg_projection(&proj, Unit::Millimetre, &svg_path).expect("write svg");
    let svg = svg_projection(&proj, Unit::Millimetre);
    assert!(svg.contains("version=\"1.1\""));
    assert!(svg.contains("mm\" height=\""));
    assert!(svg.contains("viewBox=\"0 0 "));
    assert!(svg.contains("<g id=\"visible\""));
    assert!(svg.contains("<g id=\"hidden\" stroke-dasharray=\"3,2\""));
    assert!(svg.contains("<g id=\"silhouette\""));
}

#[test]
fn closed_profile_with_arcs_and_cw_hole_round_trips_dxf_and_svg() {
    let slot = Profile::slot(40.0, 12.0);
    let cw_arc_hole = vec![
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 3.0,
            from: Point2::new(3.0, 0.0),
            to: Point2::new(-3.0, 0.0),
            turn: Turn::Cw,
        },
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 3.0,
            from: Point2::new(-3.0, 0.0),
            to: Point2::new(3.0, 0.0),
            turn: Turn::Cw,
        },
    ];
    let profile = slot.with_holes(vec![cw_arc_hole]);

    let dxf_path = scratch("slot_profile.dxf");
    write_dxf_profile(&profile, Unit::Centimetre, &dxf_path).expect("write dxf profile");
    let parsed = read_dxf(&dxf_path).expect("read dxf profile");
    assert_eq!(parsed.unit, Some(Unit::Centimetre));
    assert_eq!(parsed.entities.len(), 6);
    assert!(parsed.entities.iter().all(|e| e.layer() == LAYER_PROFILE));

    let line_count = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Line { .. }))
        .count();
    let arc_count = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Arc { .. }))
        .count();
    assert_eq!(line_count, 2);
    assert_eq!(arc_count, 4);

    let r6_arcs = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Arc { radius, .. } if (*radius - 6.0).abs() < 1e-9))
        .count();
    let r3_arcs = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Arc { radius, .. } if (*radius - 3.0).abs() < 1e-9))
        .count();
    assert_eq!(r6_arcs, 2);
    assert_eq!(r3_arcs, 2);

    // Full circle profile emits CIRCLE entity
    let circle_dxf =
        read_dxf_str(&dxf_profile_text(&Profile::circle(7.5), Unit::Metre)).expect("circle dxf");
    assert_eq!(circle_dxf.unit, Some(Unit::Metre));
    assert_eq!(circle_dxf.entities.len(), 1);
    assert!(matches!(
        circle_dxf.entities[0],
        DxfEntity::Circle { radius, .. } if (radius - 7.5).abs() < 1e-9
    ));

    // SVG profile output uses physical mm dimensions (1 inch = 25.4 mm)
    let svg_path = scratch("slot_profile.svg");
    write_svg_profile(&profile, Unit::Inch, &svg_path).expect("write svg profile");
    let svg = svg_profile(&profile, Unit::Inch);
    assert!(svg.contains("<g id=\"profile\""));
    assert!(svg.contains("<path d=\"M "));
    assert!(svg.contains("mm\" height=\""));
    // Slot width is 40 in -> 1016 mm, plus padding -> > 1016mm
    let width_num: f64 = svg
        .split("width=\"")
        .nth(1)
        .and_then(|s| s.split("mm\"").next())
        .and_then(|s| s.parse().ok())
        .expect("width in mm");
    assert!(width_num > 1016.0);
}

#[test]
fn orthographic_sheet_exports_four_views_to_dxf_and_svg_with_title_block() {
    let tol = Tolerance::default();
    let body = bored_block(tol);
    let sheet = orthographic_sheet(&[("bracket", &body)], tol);
    let total_segments = sheet.front.segments.len()
        + sheet.top.segments.len()
        + sheet.right.segments.len()
        + sheet.iso.segments.len();

    let dxf_path = scratch("sheet.dxf");
    write_dxf_sheet(&sheet, Unit::Millimetre, &dxf_path).expect("write dxf sheet");
    let dxf_str = dxf_sheet_text(&sheet, Unit::Millimetre);
    let parsed = read_dxf_str(&dxf_str).expect("read dxf sheet");
    assert_eq!(parsed.entities.len(), total_segments);

    // Ensure any circles/arcs from views survive round-trip with positive radii.
    let expected_arcs_circles = [&sheet.front, &sheet.top, &sheet.right, &sheet.iso]
        .iter()
        .flat_map(|v| v.segments.iter())
        .filter(|s| {
            matches!(
                s.curve,
                ProjectedCurve2D::Arc { .. } | ProjectedCurve2D::Circle { .. }
            )
        })
        .count();
    let got_arcs_circles = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Arc { .. } | DxfEntity::Circle { .. }))
        .count();
    assert_eq!(got_arcs_circles, expected_arcs_circles);

    let svg_path = scratch("sheet.svg");
    write_svg_sheet(&sheet, "Bored Bracket", Unit::Millimetre, &svg_path).expect("write svg sheet");
    let svg = svg_sheet(&sheet, "Bored Bracket", Unit::Millimetre);
    assert!(svg.contains("version=\"1.1\""));
    assert!(svg.contains("mm\" height=\""));
    assert!(svg.contains("viewBox=\"0 0 "));
    assert!(svg.contains("<g id=\"visible\""));
    assert!(svg.contains("<g id=\"hidden\" stroke-dasharray=\"3,2\""));
    assert!(svg.contains("<g id=\"silhouette\""));
    assert!(svg.contains("<g id=\"title-block\">"));
    assert!(svg.contains("Bored Bracket"));
    assert!(svg.contains("THIRD-ANGLE"));
    assert!(svg.contains(">TOP<"));
    assert!(svg.contains(">FRONT<"));
    assert!(svg.contains(">RIGHT<"));
    assert!(svg.contains(">ISO<"));
}

#[test]
fn dxf_reader_refuses_malformed_and_unsupported_entities() {
    let odd = "0\nSECTION\n2\n";
    assert!(matches!(read_dxf_str(odd), Err(DxfError::Malformed { .. })));

    let unsupported = "0\nSECTION\n2\nENTITIES\n0\nSPLINE\n8\nVISIBLE\n0\nENDSEC\n0\nEOF\n";
    assert!(matches!(
        read_dxf_str(unsupported),
        Err(DxfError::UnsupportedEntity { ref entity, .. }) if entity == "SPLINE"
    ));
}

#[test]
fn section_hatch_and_centerline_round_trip_dxf_and_svg() {
    let tol = Tolerance::default();
    let body = bored_block(tol);
    let mut section = project_section_view(
        &[("plate", &body)],
        SectionPlane::xz(0.0),
        ProjectionView::Front,
        tol,
    );
    let hatch_count = section
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hatch)
        .count();
    assert!(
        hatch_count > 0,
        "section view must produce 45-deg hatch segments"
    );

    // Include an explicit Centerline segment as well to verify both layers round-trip.
    section.segments.push(ProjectedSegment {
        curve: ProjectedCurve2D::Line {
            start: [0.0, -12.0],
            end: [0.0, 12.0],
        },
        kind: ProjectedEdgeKind::Centerline,
        source_body: "plate".to_owned(),
        source_edge: None,
    });

    let dxf_str = dxf_projection_text(&section, Unit::Millimetre);
    let parsed = read_dxf_str(&dxf_str).expect("read section dxf");
    let dxf_hatch = parsed
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_HATCH)
        .count();
    let dxf_center = parsed
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_CENTER)
        .count();
    assert_eq!(dxf_hatch, hatch_count);
    assert_eq!(dxf_center, 1);

    let svg = svg_projection(&section, Unit::Millimetre);
    assert!(svg.contains("<g id=\"centerline\" stroke-dasharray=\""));
    assert!(svg.contains("<g id=\"hatch\""));
}

#[test]
fn svg_engineering_drawing_renders_views_section_dimensions_and_title_block() {
    let tol = Tolerance::default();
    let body = bored_block(tol);
    let tb = TitleBlock {
        title: "Flanged Bore Plate".to_owned(),
        part_number: "FBP-22".to_owned(),
        author: "A. Engineer".to_owned(),
        revision: "C".to_owned(),
        unit_label: "mm".to_owned(),
        scale_label: "1:1".to_owned(),
    };
    let drawing = build_engineering_drawing(
        &[("plate", &body)],
        tb,
        Some((SectionPlane::xz(0.0), ProjectionView::Front)),
        tol,
    );

    let svg_path = scratch("engineering_drawing.svg");
    write_svg_engineering_drawing(&drawing, Unit::Millimetre, &svg_path)
        .expect("write engineering drawing svg");
    let svg = svg_engineering_drawing(&drawing, Unit::Millimetre);

    assert!(svg.contains("version=\"1.1\""));
    assert!(svg.contains("<g id=\"visible\""));
    assert!(svg.contains("<g id=\"hidden\" stroke-dasharray=\"3,2\""));
    assert!(svg.contains("<g id=\"silhouette\""));
    assert!(svg.contains("<g id=\"centerline\" stroke-dasharray=\""));
    assert!(svg.contains("<g id=\"hatch\""));
    assert!(svg.contains("<g id=\"dimensions\""));
    assert!(svg.contains("<g id=\"title-block\">"));
    assert!(svg.contains("Flanged Bore Plate"));
    assert!(svg.contains("FBP-22"));
    assert!(svg.contains("A. Engineer"));
    assert!(svg.contains(">C</text>"));
    assert!(svg.contains(">TOP</text>"));
    assert!(svg.contains(">FRONT</text>"));
    assert!(svg.contains(">RIGHT</text>"));
    assert!(svg.contains(">ISO</text>"));
    assert!(svg.contains(">SECTION</text>"));
    assert!(
        svg.contains("Ø12.00"),
        "diameter callout missing in SVG:\n{svg}"
    );
    assert!(svg.contains("40.00"), "width dimension missing in SVG");
}

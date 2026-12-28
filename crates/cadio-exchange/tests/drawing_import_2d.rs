#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "2D DXF/SVG drawing import integration tests fail fast"
)]

use std::path::Path;

use cadio_exchange::{
    import_drawing, import_drawing_bytes, import_dxf_drawing_str, import_svg_drawing_str,
};
use cadio_model::drawing::LinetypeSemantic;
use cadio_model::{DrawingImportError, ImportedCurve2D, ImportedDrawingFormat, Unit};

const DXF_R12_SAMPLE: &str = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1009
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
TABLES
0
TABLE
2
LAYER
0
LAYER
2
VISIBLE
70
0
62
7
6
CONTINUOUS
0
LAYER
2
HIDDEN
70
0
62
8
6
DASHED
0
LAYER
2
CENTER
70
0
62
1
6
CENTER
0
LAYER
2
TITLE
70
0
62
7
6
CONTINUOUS
0
ENDTAB
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
VISIBLE
10
0.0
20
0.0
11
80.0
21
0.0
0
LINE
8
HIDDEN
6
DASHED
10
10.0
20
5.0
11
70.0
21
5.0
0
ARC
8
VISIBLE
10
80.0
20
20.0
40
20.0
50
270.0
51
90.0
0
CIRCLE
8
CENTER
10
40.0
20
20.0
40
6.0
0
LWPOLYLINE
8
VISIBLE
90
2
70
0
10
0.0
20
0.0
42
0.5
10
20.0
20
0.0
0
POLYLINE
8
VISIBLE
70
1
0
VERTEX
8
VISIBLE
10
0.0
20
40.0
0
VERTEX
8
VISIBLE
10
80.0
20
40.0
0
SEQEND
0
ELLIPSE
8
VISIBLE
10
40.0
20
20.0
11
12.0
21
0.0
40
0.5
41
0.0
42
6.283185307179586
0
SPLINE
8
VISIBLE
71
3
10
0.0
20
0.0
10
10.0
20
15.0
10
20.0
20
15.0
10
30.0
20
0.0
0
DIMENSION
8
DIMENSIONS
10
0.0
20
0.0
11
40.0
21
-8.0
13
0.0
23
0.0
14
80.0
24
0.0
42
80.0
1
80.00
0
LEADER
8
CALLOUT
10
40.0
20
20.0
10
55.0
20
32.0
0
TEXT
8
CALLOUT
10
56.0
20
32.0
40
3.5
1
DRILL 12 THRU
0
MTEXT
8
TITLE
10
10.0
20
2.0
40
4.0
1
BRACKET HOUSING\\PREV B
0
INSERT
8
TITLE
2
TITLE_BLOCK
66
1
10
0.0
20
0.0
0
ATTRIB
8
TITLE
2
PART_NUMBER
1
PN-4020
0
ATTRIB
8
TITLE
2
TITLE
1
MOUNTING PLATE
0
ATTRIB
8
TITLE
2
REVISION
1
C
0
ATTRIB
8
TITLE
2
SCALE
1
1:1
0
SEQEND
0
3DSOLID
8
MODEL
1
SOLID_BODY_DATA
0
ENDSEC
0
EOF
";

const DXF_R2010_INCH_SAMPLE: &str = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1024
9
$INSUNITS
70
1
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
OUTLINE
10
0.0
20
0.0
11
2.0
21
0.0
0
CIRCLE
8
OUTLINE
10
1.0
20
1.0
40
0.5
0
ENDSEC
0
EOF
";

const SVG_11_SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="210mm" height="148mm" viewBox="0 0 210 148" stroke="black">
  <title>Flange Adapter Sheet</title>
  <g id="visible-edges" data-layer="VISIBLE">
    <rect x="10" y="10" width="80" height="50" />
    <line x1="10" y1="35" x2="90" y2="35" />
    <circle cx="50" cy="35" r="8" />
    <ellipse cx="140" cy="40" rx="18" ry="10" />
    <polyline points="10,70 30,85 50,70" />
    <polygon points="100,80 120,80 110,100" />
    <path d="M 10 110 L 40 110 C 50 95 70 95 80 110 Z" />
  </g>
  <g id="hidden-edges" data-layer="HIDDEN" stroke-dasharray="4 2">
    <line x1="20" y1="15" x2="80" y2="15" />
  </g>
  <g id="dimensions" data-layer="DIMENSIONS">
    <text x="50" y="6" font-size="3.5">80.00 mm</text>
    <text x="58" y="32" font-size="3.0">Ø16 THRU</text>
  </g>
  <g id="title-block" data-titleblock="true">
    <text x="150" y="130" data-field="part_number">PN-9901</text>
    <text x="150" y="136" data-field="revision">REV D</text>
    <text x="150" y="142" data-field="scale">1:2</text>
  </g>
  <foreignObject x="0" y="0" width="20" height="20"><div>Unsupported</div></foreignObject>
</svg>
"#;

#[test]
fn dxf_r12_import_preserves_layers_entities_title_block_and_reports_unmapped_3dsolid() {
    let (sheet_1, report_1) =
        import_dxf_drawing_str(DXF_R12_SAMPLE, Unit::Millimetre, Some(0.05)).expect("DXF R12");
    let (sheet_2, report_2) =
        import_dxf_drawing_str(DXF_R12_SAMPLE, Unit::Millimetre, Some(0.05)).expect("repeat");
    assert_eq!(sheet_1, sheet_2, "DXF R12 import must be deterministic");
    assert_eq!(report_1, report_2);

    assert_eq!(report_1.format, ImportedDrawingFormat::DxfR12);
    assert_eq!(report_1.source_version.as_str(), "AC1009");
    assert!(report_1.total_preserved() >= 7);
    assert!(
        report_1
            .approximated_counts
            .get("SPLINE")
            .copied()
            .unwrap_or(0)
            >= 1,
        "SPLINE approximation must be accounted for in report"
    );
    assert_eq!(report_1.unmapped_entities.len(), 2);
    let unmapped_types: Vec<&str> = report_1
        .unmapped_entities
        .iter()
        .map(|u| u.entity_type.as_str())
        .collect();
    assert!(unmapped_types.contains(&"INSERT"));
    assert!(unmapped_types.contains(&"3DSOLID"));
    assert!(
        !report_1.preserved_counts.contains_key("INSERT"),
        "unexpanded INSERT block geometry must not be reported as preserved"
    );
    let unmapped_solid = report_1
        .unmapped_entities
        .iter()
        .find(|u| u.entity_type == "3DSOLID")
        .expect("3DSOLID unmapped entry");
    assert_eq!(unmapped_solid.layer.as_str(), "MODEL");
    assert!(!unmapped_solid.location.is_empty());

    let content = sheet_1.imported.as_ref().expect("imported sheet payload");
    assert!(content.layers.contains_key("VISIBLE"));
    assert_eq!(
        content.layers.get("HIDDEN").map(|l| l.semantic),
        Some(LinetypeSemantic::HiddenDashed)
    );
    assert_eq!(
        content.layers.get("CENTER").map(|l| l.semantic),
        Some(LinetypeSemantic::Centerline)
    );
    assert!(!content.dimensions.is_empty(), "DIMENSION preserved");
    assert!(!content.callouts.is_empty(), "LEADER callout preserved");
    assert_eq!(
        content.title_block.drawing_number.as_deref(),
        Some("PN-4020")
    );
    assert_eq!(content.title_block.title.as_deref(), Some("MOUNTING PLATE"));
    assert_eq!(content.title_block.revision.as_deref(), Some("C"));
    assert_eq!(content.title_block.scale.as_deref(), Some("1:1"));
}

#[test]
fn dxf_r2010_import_scales_inches_to_millimetres() {
    let (sheet, report) =
        import_dxf_drawing_str(DXF_R2010_INCH_SAMPLE, Unit::Millimetre, Some(0.05))
            .expect("DXF R2010 inch");
    assert_eq!(report.format, ImportedDrawingFormat::DxfR2010);
    assert_eq!(report.source_version.as_str(), "AC1024");
    assert!(report.unmapped_entities.is_empty());

    let content = sheet.imported.as_ref().expect("imported payload");
    let line_len = content.entities.iter().find_map(|e| match &e.curve {
        ImportedCurve2D::Line { start, end } => Some((end[0] - start[0]).hypot(end[1] - start[1])),
        _ => None,
    });
    assert!(
        (line_len.unwrap() - 50.8).abs() < 1e-6,
        "2 inches must scale to 50.8 mm, got {line_len:?}"
    );
    let circle_r = content.entities.iter().find_map(|e| match &e.curve {
        ImportedCurve2D::Circle { radius, .. } => Some(*radius),
        _ => None,
    });
    assert!((circle_r.unwrap() - 12.7).abs() < 1e-6);
}

#[test]
fn svg_11_import_preserves_layers_bezier_approximation_title_block_and_reports_foreign_object() {
    let (sheet_1, report_1) =
        import_svg_drawing_str(SVG_11_SAMPLE, Unit::Millimetre, Some(0.05)).expect("SVG 1.1");
    let (sheet_2, report_2) =
        import_svg_drawing_str(SVG_11_SAMPLE, Unit::Millimetre, Some(0.05)).expect("repeat");
    assert_eq!(sheet_1, sheet_2, "SVG 1.1 import must be deterministic");
    assert_eq!(report_1, report_2);

    assert_eq!(report_1.format, ImportedDrawingFormat::Svg11);
    assert!(report_1.total_preserved() >= 7);
    assert!(
        report_1.total_approximated() >= 1,
        "cubic Bezier path segment must be counted under approximated_counts"
    );
    assert_eq!(report_1.unmapped_entities.len(), 1);
    assert_eq!(report_1.unmapped_entities[0].entity_type, "<foreignObject>");

    let content = sheet_1.imported.as_ref().expect("imported SVG payload");
    assert!(content.layers.contains_key("VISIBLE"));
    assert_eq!(
        content.layers.get("HIDDEN").map(|l| l.semantic),
        Some(LinetypeSemantic::HiddenDashed)
    );
    assert_eq!(
        content.title_block.title.as_deref(),
        Some("Flange Adapter Sheet")
    );
    assert_eq!(
        content.title_block.drawing_number.as_deref(),
        Some("PN-9901")
    );
    assert_eq!(content.title_block.revision.as_deref(), Some("REV D"));
    assert_eq!(content.title_block.scale.as_deref(), Some("1:2"));
}

#[test]
fn dwg_and_malformed_inputs_are_refused_upfront() {
    // 1. Path with .dwg extension refused upfront without reading.
    let err_path = import_drawing(Path::new("legacy_bracket.dwg"), Unit::Millimetre, None)
        .expect_err("DWG extension must be refused");
    assert_eq!(
        err_path,
        DrawingImportError::UnsupportedFormat("DWG".to_owned())
    );

    // 2. Binary DWG header refused even without .dwg extension hint.
    let dwg_magic = b"AC1024\x00\x00\x00\x00\x00\x03\x10\x20binary_dwg_payload";
    let err_magic = import_drawing_bytes(dwg_magic, Some("dxf"), Unit::Millimetre, None)
        .expect_err("binary DWG header must be refused");
    assert_eq!(
        err_magic,
        DrawingImportError::UnsupportedFormat("DWG".to_owned())
    );

    // 3. Truncated / malformed DXF refused cleanly.
    let err_dxf = import_dxf_drawing_str(
        "0\nSECTION\n2\nENTITIES\n0\nLINE\n10\nnot_a_num\n",
        Unit::Millimetre,
        None,
    )
    .expect_err("malformed DXF must fail");
    assert!(matches!(err_dxf, DrawingImportError::Malformed { .. }));

    // 4. Malformed SVG (non-SVG XML or broken root) refused cleanly.
    let err_svg = import_svg_drawing_str(
        "<html><body>not a drawing</body></html>",
        Unit::Millimetre,
        None,
    )
    .expect_err("non-SVG XML must fail");
    assert!(matches!(err_svg, DrawingImportError::Malformed { .. }));
}

#[test]
fn svg_path_arcs_and_large_ellipses_preserve_geometry_within_chord_tolerance() {
    let svg = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 200 100">
  <g data-layer="CIRC_ARC">
    <path d="M 10 20 A 10 10 0 0 1 20 10" />
  </g>
  <g data-layer="ELLIPSE_ARC">
    <path d="M 10 80 a 25 12 0 0 1 50 0" />
  </g>
</svg>
"#;
    let (sheet, report) =
        import_svg_drawing_str(svg, Unit::Millimetre, Some(0.05)).expect("SVG path arcs");
    let content = sheet.imported.as_ref().expect("imported SVG content");

    // 1. Circular SVG arc must emit an exact ImportedCurve2D::Arc (not a straight line).
    let circ_arc = content
        .entities
        .iter()
        .find(|e| e.layer == "CIRC_ARC")
        .expect("circular arc entity");
    match &circ_arc.curve {
        ImportedCurve2D::Arc {
            center,
            radius,
            start_angle_rad,
            end_angle_rad,
            ccw,
        } => {
            assert!(*ccw);
            assert!((radius - 10.0).abs() < 1e-6, "expected r=10, got {radius}");
            // SVG (10,20) -> (20,10) with sweep=1 has SVG center (20,20) -> sheet (20,80).
            assert!((center[0] - 20.0).abs() < 1e-6, "center x={}", center[0]);
            assert!((center[1] - 80.0).abs() < 1e-6, "center y={}", center[1]);
            let sweep = (end_angle_rad - start_angle_rad).abs();
            assert!(
                (sweep - std::f64::consts::FRAC_PI_2).abs() < 1e-6,
                "expected 90-deg sweep, got {sweep}"
            );
        }
        other => panic!("expected circular SVG path A to emit Arc, got {other:?}"),
    }

    // 2. Elliptical SVG arc must emit a chord-bounded polyline with >= 8 vertices.
    let ell_arc = content
        .entities
        .iter()
        .find(|e| e.layer == "ELLIPSE_ARC")
        .expect("elliptical arc entity");
    match &ell_arc.curve {
        ImportedCurve2D::Polyline { points, closed } => {
            assert!(!closed);
            assert!(
                points.len() >= 12,
                "elliptical arc must be sampled smoothly, got {} points",
                points.len()
            );
            // Endpoints: SVG (10,80) -> sheet (10,20); SVG (60,80) -> sheet (60,20);
            // Midpoint of upper semi-ellipse (cx=35, cy=80 SVG, rx=25, ry=12, sweep=1):
            // SVG (35, 68) -> sheet (35, 32).
            assert!((points[0][0] - 10.0).abs() < 1e-6 && (points[0][1] - 20.0).abs() < 1e-6);
            let last = *points.last().unwrap();
            assert!((last[0] - 60.0).abs() < 1e-6 && (last[1] - 20.0).abs() < 1e-6);
            let max_y = points
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                (max_y - 32.0).abs() <= 0.05,
                "elliptical arc crest must reach y=32mm within 0.05mm, got {max_y}"
            );
        }
        other => panic!("expected elliptical SVG path a to emit Polyline, got {other:?}"),
    }
    assert!(report.total_approximated() >= 1);

    // 3. Huge ellipse (rx=5000, ry=2500) in BOTH SVG and DXF must exceed old 256-step cap
    //    and stay strictly within chord_tol=0.05mm.
    let huge_svg = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="12000mm" height="6000mm" viewBox="0 0 12000 6000">
  <ellipse cx="6000" cy="3000" rx="5000" ry="2500" />
</svg>
"#;
    let (huge_svg_sheet, _) =
        import_svg_drawing_str(huge_svg, Unit::Millimetre, Some(0.05)).expect("huge SVG ellipse");
    let huge_svg_pts = match &huge_svg_sheet.imported.as_ref().unwrap().entities[0].curve {
        ImportedCurve2D::Polyline { points, .. } => points,
        other => panic!("expected huge SVG ellipse polyline, got {other:?}"),
    };
    assert!(
        huge_svg_pts.len() > 512,
        "huge SVG ellipse must exceed 512 vertices for 0.05mm tol, got {}",
        huge_svg_pts.len()
    );

    let huge_dxf = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1024
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
ENTITIES
0
ELLIPSE
8
VISIBLE
10
0.0
20
0.0
11
5000.0
21
0.0
40
0.5
41
0.0
42
6.283185307179586
0
ENDSEC
0
EOF
";
    let (huge_dxf_sheet, _) =
        import_dxf_drawing_str(huge_dxf, Unit::Millimetre, Some(0.05)).expect("huge DXF ellipse");
    let huge_dxf_pts = match &huge_dxf_sheet.imported.as_ref().unwrap().entities[0].curve {
        ImportedCurve2D::Polyline { points, .. } => points,
        other => panic!("expected huge DXF ellipse polyline, got {other:?}"),
    };
    assert!(
        huge_dxf_pts.len() > 512,
        "huge DXF ellipse must exceed 512 vertices for 0.05mm tol, got {}",
        huge_dxf_pts.len()
    );
}

#[test]
fn svg_import_applies_inherited_group_and_element_transforms() {
    let svg = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 200 100">
  <g data-layer="TRANSLATED" stroke="black" transform="translate(20, 10)">
    <line x1="0" y1="0" x2="10" y2="0" />
    <circle cx="5" cy="5" r="4" transform="scale(2)" />
    <text x="5" y="5">MOVED_NOTE</text>
    <g data-layer="NESTED_ROT" transform="translate(50, 20) rotate(90)">
      <line x1="0" y1="0" x2="10" y2="0" />
    </g>
  </g>
</svg>
"#;
    let (sheet, _report) =
        import_svg_drawing_str(svg, Unit::Millimetre, Some(0.05)).expect("transformed SVG");
    let content = sheet.imported.as_ref().expect("imported SVG content");

    // 1. Line under translate(20, 10): SVG (20,10)->(30,10) => sheet (20,90)->(30,90).
    let line = content
        .entities
        .iter()
        .find(|e| e.layer == "TRANSLATED" && matches!(e.curve, ImportedCurve2D::Line { .. }))
        .expect("translated line");
    match &line.curve {
        ImportedCurve2D::Line { start, end } => {
            assert!((start[0] - 20.0).abs() < 1e-6 && (start[1] - 90.0).abs() < 1e-6);
            assert!((end[0] - 30.0).abs() < 1e-6 && (end[1] - 90.0).abs() < 1e-6);
        }
        other => panic!("unexpected curve: {other:?}"),
    }

    // 2. Circle cx=5,cy=5,r=4 with element scale(2) inside translate(20,10):
    //    SVG center (20 + 10, 10 + 10) = (30, 20) => sheet (30, 80), r = 8.
    let circle = content
        .entities
        .iter()
        .find(|e| e.layer == "TRANSLATED" && matches!(e.curve, ImportedCurve2D::Circle { .. }))
        .expect("scaled+translated circle");
    match &circle.curve {
        ImportedCurve2D::Circle { center, radius } => {
            assert!((center[0] - 30.0).abs() < 1e-6 && (center[1] - 80.0).abs() < 1e-6);
            assert!((radius - 8.0).abs() < 1e-6);
        }
        other => panic!("unexpected curve: {other:?}"),
    }

    // 3. Nested <g transform="translate(50, 20) rotate(90)"> inside translate(20, 10):
    //    SVG (0,0)->(10,0) rotated 90deg => (0,0)->(0,10), translated +(70,30) => SVG (70,30)->(70,40)
    //    => sheet (70,70)->(70,60).
    let rot_line = content
        .entities
        .iter()
        .find(|e| e.layer == "NESTED_ROT")
        .expect("nested rotated line");
    match &rot_line.curve {
        ImportedCurve2D::Line { start, end } => {
            assert!((start[0] - 70.0).abs() < 1e-6 && (start[1] - 70.0).abs() < 1e-6);
            assert!((end[0] - 70.0).abs() < 1e-6 && (end[1] - 60.0).abs() < 1e-6);
        }
        other => panic!("unexpected curve: {other:?}"),
    }

    // 4. Text note under translate(20, 10): SVG (25, 15) => sheet (25, 85).
    let note = content
        .texts
        .iter()
        .find(|n| n.text == "MOVED_NOTE")
        .expect("transformed text note");
    assert!(
        (note.position_mm[0] - 25.0).abs() < 1e-6 && (note.position_mm[1] - 85.0).abs() < 1e-6,
        "unexpected text position: {:?}",
        note.position_mm
    );
}

#[test]
fn dxf_large_cubic_spline_subdivides_within_chord_tolerance() {
    let large_spline_dxf = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1024
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
ENTITIES
0
SPLINE
8
VISIBLE
70
8
71
3
40
0.0
40
0.0
40
0.0
40
0.0
40
1.0
40
1.0
40
1.0
40
1.0
10
0.0
20
0.0
10
0.0
20
10000.0
10
10000.0
20
10000.0
10
10000.0
20
0.0
0
ENDSEC
0
EOF
";
    let (sheet, report) =
        import_dxf_drawing_str(large_spline_dxf, Unit::Millimetre, Some(0.05)).expect("DXF spline");
    assert!(
        report.unmapped_entities.is_empty(),
        "10,000 mm cubic spline must converge within 0.05 mm without hitting cap: {:?}",
        report.unmapped_entities
    );
    assert!(
        report
            .approximation_tolerance_mm
            .is_some_and(|t| t <= 0.05 + 1e-9),
        "reported approximation tolerance must stay <= 0.05 mm, got {:?}",
        report.approximation_tolerance_mm
    );
    let content = sheet.imported.as_ref().expect("imported DXF payload");
    let pts = match &content.entities[0].curve {
        ImportedCurve2D::Polyline { points, .. } => points,
        other => panic!("expected spline polyline, got {other:?}"),
    };
    assert!(
        pts.len() > 256,
        "10,000 mm cubic spline at 0.05 mm tol must exceed old 256-sample cap, got {} points",
        pts.len()
    );
    assert!((pts[0][0] - 0.0).abs() < 1e-9 && (pts[0][1] - 0.0).abs() < 1e-9);
    let last = *pts.last().unwrap();
    assert!((last[0] - 10_000.0).abs() < 1e-9 && (last[1] - 0.0).abs() < 1e-9);
}

#[test]
fn svg_viewport_honors_preserve_aspect_ratio_meet_slice_and_none() {
    // 1. Default xMidYMid meet: width=200mm, height=100mm, viewBox="0 0 100 100"
    //    => scale=1.0, tx=50mm, ty=0mm.
    let svg_meet = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 100" stroke="black">
  <line x1="0" y1="0" x2="100" y2="100" />
  <circle cx="50" cy="50" r="20" />
</svg>
"#;
    let (sheet_meet, _) =
        import_svg_drawing_str(svg_meet, Unit::Millimetre, Some(0.05)).expect("SVG meet");
    let ents = &sheet_meet.imported.as_ref().unwrap().entities;
    match &ents[0].curve {
        ImportedCurve2D::Line { start, end } => {
            assert!((start[0] - 50.0).abs() < 1e-6 && (start[1] - 100.0).abs() < 1e-6);
            assert!((end[0] - 150.0).abs() < 1e-6 && (end[1] - 0.0).abs() < 1e-6);
        }
        other => panic!("expected Line, got {other:?}"),
    }
    match &ents[1].curve {
        ImportedCurve2D::Circle { center, radius } => {
            assert!((center[0] - 100.0).abs() < 1e-6 && (center[1] - 50.0).abs() < 1e-6);
            assert!((radius - 20.0).abs() < 1e-6);
        }
        other => panic!("expected Circle, got {other:?}"),
    }

    // 2. preserveAspectRatio="none": independent sx=2.0, sy=1.0 => (50,25) -> sheet (100,75),
    //    and <circle> stretches anisotropically into an approximated elliptical polyline.
    let svg_none = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 100" preserveAspectRatio="none" stroke="black">
  <line x1="0" y1="25" x2="50" y2="25" />
  <circle cx="50" cy="50" r="10" />
</svg>
"#;
    let (sheet_none, report_none) =
        import_svg_drawing_str(svg_none, Unit::Millimetre, Some(0.05)).expect("SVG none");
    let ents_none = &sheet_none.imported.as_ref().unwrap().entities;
    match &ents_none[0].curve {
        ImportedCurve2D::Line { start, end } => {
            assert!((start[0] - 0.0).abs() < 1e-6 && (start[1] - 75.0).abs() < 1e-6);
            assert!((end[0] - 100.0).abs() < 1e-6 && (end[1] - 75.0).abs() < 1e-6);
        }
        other => panic!("expected Line, got {other:?}"),
    }
    assert!(
        matches!(
            ents_none[1].curve,
            ImportedCurve2D::Polyline { closed: true, .. }
        ),
        "anisotropic preserveAspectRatio=none must flatten <circle> to elliptical polyline"
    );
    assert!(report_none.total_approximated() >= 1);

    // 3. preserveAspectRatio="xMaxYMax slice": scale=2.0, tx=0mm, ty=-100mm.
    let svg_slice = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 100" preserveAspectRatio="xMaxYMax slice" stroke="black">
  <line x1="50" y1="100" x2="100" y2="50" />
</svg>
"#;
    let (sheet_slice, _) =
        import_svg_drawing_str(svg_slice, Unit::Millimetre, Some(0.05)).expect("SVG slice");
    match &sheet_slice.imported.as_ref().unwrap().entities[0].curve {
        ImportedCurve2D::Line { start, end } => {
            // (50,100) -> x=100, y_down=-100+200=100 -> sheet (100, 0)
            // (100,50) -> x=200, y_down=-100+100=0   -> sheet (200, 100)
            assert!((start[0] - 100.0).abs() < 1e-6 && (start[1] - 0.0).abs() < 1e-6);
            assert!((end[0] - 200.0).abs() < 1e-6 && (end[1] - 100.0).abs() < 1e-6);
        }
        other => panic!("expected Line, got {other:?}"),
    }
}

#[test]
fn svg_skips_uninstantiated_defs_and_reports_unmapped_use() {
    let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100" stroke="black">
  <defs>
    <circle id="hidden_proto" cx="50" cy="50" r="20" />
    <g id="nested_proto"><line x1="0" y1="0" x2="100" y2="100" /></g>
  </defs>
  <symbol id="sym_proto"><rect x="1" y="1" width="10" height="10" /></symbol>
  <clipPath id="clip_proto"><rect x="0" y="0" width="50" height="50" /></clipPath>
  <line x1="10" y1="10" x2="90" y2="10" />
  <use href="#hidden_proto" x="5" y="5" />
</svg>
"##;
    let (sheet, report) =
        import_svg_drawing_str(svg, Unit::Millimetre, Some(0.05)).expect("SVG with defs");
    let content = sheet.imported.as_ref().expect("imported SVG content");
    assert_eq!(
        content.entities.len(),
        1,
        "only the top-level rendered <line> should be imported; <defs>/<symbol>/<clipPath> must be skipped"
    );
    assert!(matches!(
        content.entities[0].curve,
        ImportedCurve2D::Line { .. }
    ));
    assert_eq!(report.unmapped_entities.len(), 1);
    assert_eq!(report.unmapped_entities[0].entity_type, "<use>");
}

#[test]
fn dxf_insert_block_reference_is_reported_unmapped_not_silently_preserved() {
    let dxf_with_block = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1024
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
BLOCKS
0
BLOCK
2
BOLT_SYMBOL
10
0.0
20
0.0
0
CIRCLE
8
0
10
0.0
20
0.0
40
5.0
0
ENDBLK
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
VISIBLE
10
0.0
20
0.0
11
50.0
21
0.0
0
INSERT
8
FASTENERS
2
BOLT_SYMBOL
10
25.0
20
10.0
0
ENDSEC
0
EOF
";
    let (_sheet, report) =
        import_dxf_drawing_str(dxf_with_block, Unit::Millimetre, Some(0.05)).expect("DXF block");
    assert!(
        !report.preserved_counts.contains_key("INSERT"),
        "unexpanded INSERT must not appear under preserved_counts"
    );
    assert_eq!(report.unmapped_entities.len(), 1);
    assert_eq!(report.unmapped_entities[0].entity_type, "INSERT");
    assert_eq!(report.unmapped_entities[0].layer, "FASTENERS");
    assert!(report.unmapped_entities[0].reason.contains("BOLT_SYMBOL"));
}

#[test]
fn svg_sheared_circle_honors_exact_singular_value_chord_tolerance() {
    // Shear matrix(1 0 1 1 0 0) has largest singular value sigma_max = (1 + sqrt(5)) / 2 ~= 1.618,
    // larger than max column norm sqrt(2) ~= 1.414. Under 0.05 mm chord tolerance, every chord
    // of the transformed radius-10 circle must stay within 0.05 mm of the true sheared ellipse.
    let svg = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <circle cx="20" cy="20" r="10" transform="matrix(1 0 1 1 0 0)" />
</svg>
"#;
    let (sheet, report) =
        import_svg_drawing_str(svg, Unit::Millimetre, Some(0.05)).expect("sheared SVG circle");
    assert!(report.unmapped_entities.is_empty());
    let pts = match &sheet.imported.as_ref().unwrap().entities[0].curve {
        ImportedCurve2D::Polyline { points, closed } => {
            assert!(*closed);
            points
        }
        other => panic!("expected sheared circle polyline, got {other:?}"),
    };
    let n = pts.len();
    assert!(n >= 40, "expected fine sheared subdivision, got {n} pts");

    // Map each polyline segment midpoint back through the inverse of matrix(1 0 1 1 0 0)
    // and check the true forward distance from the exact circle midpoint to the chord.
    let true_pt = |theta: f64| -> [f64; 2] {
        let ux = 20.0 + 10.0 * theta.cos();
        let uy = 20.0 + 10.0 * theta.sin();
        let sx = ux + uy;
        let sy = uy;
        [sx, 100.0 - sy]
    };
    let mut max_err = 0.0_f64;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        // Inverse-map a and b to angles on the original circle.
        let to_angle = |p: [f64; 2]| -> f64 {
            let sy = 100.0 - p[1];
            let sx = p[0];
            let uy = sy;
            let ux = sx - uy;
            (uy - 20.0).atan2(ux - 20.0)
        };
        let th_a = to_angle(a);
        let mut dth = to_angle(b) - th_a;
        while dth <= -std::f64::consts::PI {
            dth += std::f64::consts::TAU;
        }
        while dth > std::f64::consts::PI {
            dth -= std::f64::consts::TAU;
        }
        let m = true_pt(th_a + 0.5 * dth);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len_sq = dx * dx + dy * dy;
        let t = (((m[0] - a[0]) * dx + (m[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0);
        let proj = [a[0] + t * dx, a[1] + t * dy];
        let err = (m[0] - proj[0]).hypot(m[1] - proj[1]);
        max_err = max_err.max(err);
    }
    assert!(
        max_err <= 0.05 + 1e-6,
        "sheared circle max chord error must stay <= 0.05 mm, got {max_err:.6} mm"
    );
}

#[test]
fn dxf_fit_point_only_and_malformed_knot_splines_report_unmapped_not_zero_error() {
    let dxf = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1024
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
VISIBLE
10
0.0
20
0.0
11
100.0
21
0.0
0
SPLINE
8
FIT_ONLY
70
8
71
3
11
0.0
21
0.0
11
50.0
21
40.0
11
100.0
21
0.0
0
SPLINE
8
BAD_KNOTS
70
8
71
3
40
0.0
40
1.0
40
0.5
40
1.0
40
1.0
40
1.0
40
1.0
40
1.0
10
0.0
20
0.0
10
30.0
20
40.0
10
60.0
20
40.0
10
100.0
20
0.0
0
ENDSEC
0
EOF
";
    let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, Some(0.05))
        .expect("import fit-point & malformed DXF");
    let content = sheet.imported.expect("imported content");
    assert_eq!(
        content.entities.len(),
        1,
        "only the valid LINE should be emitted; unverified fit-point-only and invalid-knot splines must not emit unverified polylines"
    );
    assert_eq!(
        report
            .approximated_counts
            .get("SPLINE")
            .copied()
            .unwrap_or(0),
        0,
        "fit-point-only / malformed-knot SPLINE must not be reported as a tolerance-bounded approximation"
    );
    assert_eq!(
        report.unmapped_entities.len(),
        2,
        "both fit-point-only and malformed-knot SPLINEs must appear in unmapped_entities: {:?}",
        report.unmapped_entities
    );
    assert!(
        report
            .unmapped_entities
            .iter()
            .any(|u| u.entity_type == "SPLINE" && u.layer == "FIT_ONLY"),
        "fit-point-only SPLINE must be recorded unmapped: {:?}",
        report.unmapped_entities
    );
    assert!(
        report
            .unmapped_entities
            .iter()
            .any(|u| u.entity_type == "SPLINE" && u.layer == "BAD_KNOTS"),
        "malformed-knot SPLINE must be recorded unmapped: {:?}",
        report.unmapped_entities
    );
}

#[test]
fn dxf_extreme_weight_rational_spline_and_angular_ordinate_dimensions() {
    // 1. Extreme-weight rational DXF SPLINE: (0,0),(0,1e7),(1,0) with weights [1e-12, 1e-12, 1].
    // 2. Well-formed 3-point angular (70=5) and 2-line angular (70=2) DIMENSIONs map to Angular
    //    sheet annotations; ordinate (70=6) and incomplete angular DIMENSIONs report unmapped.
    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        "0\nSPLINE\n8\nEXTREME_RATIONAL\n70\n4\n71\n2\n72\n6\n73\n3\n",
        "40\n0.0\n40\n0.0\n40\n0.0\n40\n1.0\n40\n1.0\n40\n1.0\n",
        "10\n0.0\n20\n0.0\n41\n1e-12\n10\n0.0\n20\n1e7\n41\n1e-12\n10\n1.0\n20\n0.0\n41\n1.0\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n5\n15\n0.0\n25\n0.0\n13\n20.0\n23\n0.0\n14\n0.0\n24\n20.0\n",
        "42\n1.5707963267948966\n1\n90.0°\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n2\n13\n0.0\n23\n0.0\n14\n20.0\n24\n0.0\n",
        "15\n0.0\n25\n0.0\n10\n20.0\n20\n20.0\n42\n0.7853981633974483\n1\n45.0°\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n6\n13\n15.0\n23\n0.0\n14\n15.0\n24\n10.0\n42\n15.0\n1\n15.00\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n5\n13\n10.0\n23\n0.0\n14\n0.0\n24\n10.0\n1\nINCOMPLETE_ANG\n",
        "0\nENDSEC\n0\nEOF\n",
    );
    let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, Some(0.05))
        .expect("import extreme rational spline + angular/ordinate dims");
    let content = sheet.imported.expect("imported content");

    // Extreme-weight rational SPLINE must capture the ~10 mm peak within 0.05 mm chord tol.
    let spline = content
        .entities
        .iter()
        .find(|e| e.layer == "EXTREME_RATIONAL")
        .expect("extreme rational spline polyline");
    match &spline.curve {
        ImportedCurve2D::Polyline { points, .. } => {
            let max_y = points
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                max_y > 9.95 && max_y < 10.05,
                "DXF extreme-weight rational spline must trace ~10 mm peak, got max_y={max_y}"
            );
        }
        other => panic!("expected polyline, got {other:?}"),
    }
    assert!(
        report.approximation_tolerance_mm.unwrap_or(f64::INFINITY) <= 0.05,
        "extreme rational spline approximation must achieve <= 0.05 mm, got {:?}",
        report.approximation_tolerance_mm
    );

    // Only the 2 well-formed angular DIMENSIONs are preserved and emitted as Angular annotations.
    assert_eq!(report.preserved_counts.get("DIMENSION").copied(), Some(2));
    assert_eq!(content.dimensions.len(), 2);
    let angular_labels: Vec<&str> = sheet
        .annotations
        .values()
        .flatten()
        .filter_map(|a| match &a.geometry {
            cadio_model::drawing::AnnotationGeometry::Angular { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(angular_labels, vec!["90.0°", "45.0°"]);

    // Ordinate and incomplete angular DIMENSIONs must be reported unmapped (not silently dropped).
    assert_eq!(
        report.unmapped_entities.len(),
        2,
        "expected ordinate + incomplete angular in unmapped_entities: {:?}",
        report.unmapped_entities
    );
    assert!(
        report
            .unmapped_entities
            .iter()
            .any(|u| u.entity_type == "DIMENSION" && u.reason.contains("ordinate")),
        "ordinate DIMENSION must report unmapped: {:?}",
        report.unmapped_entities
    );
    assert!(
        report
            .unmapped_entities
            .iter()
            .any(|u| u.entity_type == "DIMENSION" && u.reason.contains("angular")),
        "incomplete angular DIMENSION must report unmapped: {:?}",
        report.unmapped_entities
    );
}

#[test]
fn svg_rounded_rect_emits_corner_arcs_and_elliptical_approximation() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="80mm" viewBox="0 0 120 80">
  <g data-layer="CIRC_RRECT">
    <rect x="10" y="10" width="40" height="20" rx="5" />
  </g>
  <g data-layer="ELLIP_RRECT">
    <rect x="60" y="10" width="40" height="20" rx="8" ry="4" />
  </g>
  <g data-layer="STADIUM">
    <rect x="10" y="45" width="20" height="10" rx="15" ry="15" />
  </g>
</svg>"#;
    let (sheet, report) =
        import_svg_drawing_str(svg, Unit::Millimetre, Some(0.05)).expect("rounded rects");
    let content = sheet.imported.expect("imported content");

    // 1. Circular rounded rect (rx=5, implicit ry=5): 4 straight Lines + 4 exact r=5 Arcs.
    let circ_ents: Vec<_> = content
        .entities
        .iter()
        .filter(|e| e.layer == "CIRC_RRECT")
        .collect();
    let circ_lines = circ_ents
        .iter()
        .filter(|e| matches!(e.curve, ImportedCurve2D::Line { .. }))
        .count();
    let circ_arcs: Vec<f64> = circ_ents
        .iter()
        .filter_map(|e| match e.curve {
            ImportedCurve2D::Arc { radius, .. } => Some(radius),
            _ => None,
        })
        .collect();
    assert_eq!(circ_lines, 4);
    assert_eq!(circ_arcs.len(), 4);
    assert!(circ_arcs.iter().all(|r| (*r - 5.0).abs() < 1e-6));

    // 2. Elliptical rounded rect (rx=8, ry=4): 4 straight Lines + 4 tolerance-bounded corner polylines.
    let ell_ents: Vec<_> = content
        .entities
        .iter()
        .filter(|e| e.layer == "ELLIP_RRECT")
        .collect();
    assert_eq!(
        ell_ents
            .iter()
            .filter(|e| matches!(e.curve, ImportedCurve2D::Line { .. }))
            .count(),
        4
    );
    let ell_polys: Vec<usize> = ell_ents
        .iter()
        .filter_map(|e| match &e.curve {
            ImportedCurve2D::Polyline { points, .. } => Some(points.len()),
            _ => None,
        })
        .collect();
    assert_eq!(ell_polys.len(), 4);
    assert!(ell_polys.iter().all(|&n| n >= 4));
    assert_eq!(report.approximated_counts.get("rect").copied(), Some(2));
    assert_eq!(report.preserved_counts.get("rect").copied(), Some(1));
    assert!(report.approximation_tolerance_mm.unwrap_or(f64::INFINITY) <= 0.05);

    // 3. Clamped stadium (rx=15->10, ry=15->5 on 20x10): zero-length edges skipped -> 4 arcs/curves.
    let stadium_ents: Vec<_> = content
        .entities
        .iter()
        .filter(|e| e.layer == "STADIUM")
        .collect();
    assert_eq!(stadium_ents.len(), 4);
}

#[test]
fn dxf_group_60_visibility_and_non_pos_z_ocs_extrusion_are_honored() {
    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        "0\nLINE\n8\n0\n10\n0.0\n20\n0.0\n11\n20.0\n21\n0.0\n",
        "0\nCIRCLE\n8\n0\n60\n1\n10\n10.0\n20\n10.0\n40\n5.0\n",
        "0\nTEXT\n8\n0\n60\n1\n10\n5.0\n20\n5.0\n40\n3.0\n1\nINVISIBLE_G60\n",
        "0\nDIMENSION\n8\n0\n60\n1\n70\n0\n13\n0.0\n23\n0.0\n14\n10.0\n24\n0.0\n10\n5.0\n20\n5.0\n42\n10.0\n",
        "0\nCIRCLE\n8\nMIRROR\n10\n10.0\n20\n20.0\n40\n4.0\n210\n0.0\n220\n0.0\n230\n-1.0\n",
        "0\nARC\n8\nMIRROR\n10\n10.0\n20\n20.0\n40\n4.0\n50\n0.0\n51\n90.0\n210\n0.0\n220\n0.0\n230\n-1.0\n",
        "0\nENDSEC\n0\nEOF\n",
    );
    let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, Some(0.05))
        .expect("import group 60 + non-+Z OCS DXF");
    let content = sheet.imported.expect("imported content");
    assert_eq!(content.entities.len(), 2);
    assert!(content.entities[0].visible);
    assert!(!content.entities[1].visible);
    assert_eq!(content.texts.len(), 1);
    assert!(!content.texts[0].visible);
    assert!(sheet.annotations.values().flatten().next().is_none());
    assert_eq!(report.unmapped_entities.len(), 2);
    assert!(
        report
            .unmapped_entities
            .iter()
            .any(|u| u.entity_type == "CIRCLE" && u.reason.contains("OCS"))
    );
    assert!(
        report
            .unmapped_entities
            .iter()
            .any(|u| u.entity_type == "ARC" && u.reason.contains("OCS"))
    );
}

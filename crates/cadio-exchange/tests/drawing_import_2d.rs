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
<svg xmlns="http://www.w3.org/2000/svg" width="210mm" height="148mm" viewBox="0 0 210 148">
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
    assert_eq!(report_1.unmapped_entities.len(), 1);
    let unmapped = &report_1.unmapped_entities[0];
    assert_eq!(unmapped.entity_type, "3DSOLID");
    assert_eq!(unmapped.layer.as_str(), "MODEL");
    assert!(!unmapped.location.is_empty());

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

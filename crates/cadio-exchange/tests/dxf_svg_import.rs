#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;
use std::path::PathBuf;

use cadio_exchange::{
    DxfError, SvgError, dxf_profile_text, dxf_to_profiles, read_dxf_profiles,
    read_dxf_profiles_with_unit, read_dxf_str, read_svg_profiles, read_svg_str, svg_profile,
    svg_to_profiles,
};
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{Point2, Profile, Segment, Tolerance, Turn, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-w21-2d-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn dxf_lwpolyline_with_bulge_and_hole_round_trips_and_extrudes() {
    // 20x10 rounded slot-like closed LWPOLYLINE (bulge = 1.0 gives CCW semicircle)
    // plus a nested circular hole (CIRCLE) inside it.
    let dxf = "\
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
ENTITIES
0
LWPOLYLINE
8
PROFILE
90
4
70
1
10
-10.0
20
-5.0
10
10.0
20
-5.0
42
1.0
10
10.0
20
5.0
10
-10.0
20
5.0
42
1.0
0
CIRCLE
8
PROFILE
10
0.0
20
0.0
40
2.0
0
ENDSEC
0
EOF
";
    let drawing = read_dxf_str(dxf).expect("parse dxf");
    assert_eq!(drawing.unit, Some(Unit::Millimetre));
    let profiles = dxf_to_profiles(&drawing, Unit::Millimetre).expect("extract profiles");
    assert_eq!(profiles.len(), 1);
    let p = &profiles[0];
    assert!(p.is_valid());
    assert_eq!(p.holes().len(), 1);

    // Outer area = 20*10 + pi*5^2, hole area = pi*2^2
    let expected_area = 200.0 + PI * 25.0 - PI * 4.0;
    assert!(
        (p.area() - expected_area).abs() < 1e-6,
        "area {} vs {expected_area}",
        p.area()
    );

    let body = extrude(
        p,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("extrude imported DXF profile");
    assert!((mass::volume(&body) - expected_area * 10.0).abs() < 1e-4);
}

#[test]
fn dxf_polyline_vertex_seqend_and_large_bulge_import() {
    // Classic R12 POLYLINE/VERTEX/SEQEND with a >180-degree bulge (> 1.0) split cleanly.
    let dxf = "\
0
SECTION
2
ENTITIES
0
POLYLINE
8
0
66
1
70
1
0
VERTEX
8
0
10
0.0
20
0.0
42
0.0
0
VERTEX
8
0
10
10.0
20
0.0
42
0.0
0
VERTEX
8
0
10
10.0
20
10.0
42
1.5
0
VERTEX
8
0
10
0.0
20
10.0
0
SEQEND
8
0
0
ENDSEC
0
EOF
";
    let drawing = read_dxf_str(dxf).expect("parse polyline");
    let profiles = dxf_to_profiles(&drawing, Unit::Millimetre).expect("profiles");
    assert_eq!(profiles.len(), 1);
    assert!(profiles[0].is_valid());
    assert!(profiles[0].area() > 100.0);
}

#[test]
fn dxf_insunits_inch_scales_to_millimetres() {
    let profile = Profile::rectangle(2.0, 1.0);
    let text = dxf_profile_text(&profile, Unit::Inch);
    let path = scratch("inch_rect.dxf");
    std::fs::write(&path, &text).expect("write");

    let (profiles, detected) =
        read_dxf_profiles_with_unit(&path, Unit::Millimetre).expect("read with unit");
    assert_eq!(detected, Some(Unit::Inch));
    assert_eq!(profiles.len(), 1);
    let expected = (2.0 * 25.4) * (1.0 * 25.4);
    assert!(
        (profiles[0].area() - expected).abs() < 1e-6,
        "{} vs {expected}",
        profiles[0].area()
    );

    let direct = read_dxf_profiles(&path, Unit::Inch).expect("read in inches");
    assert!((direct[0].area() - 2.0).abs() < 1e-9);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn dxf_chaining_refuses_open_degenerate_and_self_crossing_contours() {
    let open_dxf = "\
0
SECTION
2
ENTITIES
0
LINE
8
0
10
0.0
20
0.0
11
10.0
21
0.0
0
LINE
8
0
10
10.0
20
0.0
11
10.0
21
10.0
0
ENDSEC
0
EOF
";
    let err = dxf_to_profiles(&read_dxf_str(open_dxf).unwrap(), Unit::Millimetre)
        .expect_err("open chain must fail");
    assert!(matches!(err, DxfError::InvalidProfile(_)));

    let degenerate_dxf = "\
0
SECTION
2
ENTITIES
0
LINE
8
0
10
5.0
20
5.0
11
5.0
21
5.0
0
ENDSEC
0
EOF
";
    assert!(matches!(
        dxf_to_profiles(&read_dxf_str(degenerate_dxf).unwrap(), Unit::Millimetre),
        Err(DxfError::InvalidProfile(_))
    ));

    // Bowtie self-crossing LWPOLYLINE
    let bowtie_dxf = "\
0
SECTION
2
ENTITIES
0
LWPOLYLINE
8
0
70
1
10
0.0
20
0.0
10
10.0
20
10.0
10
10.0
20
0.0
10
0.0
20
10.0
0
ENDSEC
0
EOF
";
    assert!(matches!(
        dxf_to_profiles(&read_dxf_str(bowtie_dxf).unwrap(), Unit::Millimetre),
        Err(DxfError::InvalidProfile(_))
    ));
}

#[test]
fn svg_imports_rect_circle_path_arcs_holes_y_flip_and_physical_units() {
    // 2in x 1in document with viewBox 0 0 200 100 (1 user unit = 0.01 in = 0.254 mm).
    // Outer rounded rect 200x100 with rx=10 (2in x 1in, r=0.1in) + inner circle hole r=20 (0.2in).
    let svg = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="2in" height="1in" viewBox="0 0 200 100">
  <rect x="0" y="0" width="200" height="100" rx="10"/>
  <circle cx="100" cy="50" r="20"/>
</svg>"#;
    let drawing = read_svg_str(svg).expect("parse svg");
    assert_eq!(drawing.entities.len(), 2);

    let profiles_in = svg_to_profiles(&drawing, Unit::Inch).expect("svg to inches");
    assert_eq!(profiles_in.len(), 1);
    let p = &profiles_in[0];
    assert!(p.is_valid());
    assert_eq!(p.holes().len(), 1);

    // Area in inches: 2*1 - (4 - pi)*0.1^2 - pi*0.2^2
    let expected_in2 = 2.0 - (4.0 - PI) * 0.01 - PI * 0.04;
    assert!(
        (p.area() - expected_in2).abs() < 1e-6,
        "got {} vs {expected_in2}",
        p.area()
    );

    let profiles_mm = svg_to_profiles(&drawing, Unit::Millimetre).expect("svg to mm");
    assert!((profiles_mm[0].area() - expected_in2 * 25.4 * 25.4).abs() < 1e-3);
}

#[test]
fn svg_path_commands_and_y_flip_round_trip_correctly() {
    // Compound <path> with M, L, H, V, A, Z and relative l, h, v, a, z.
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
  <path d="M 5 0 H 35 A 10 10 0 0 1 35 20 H 5 A 10 10 0 0 1 5 0 Z"/>
  <path d="M 20 5 a 5 5 0 1 0 0 10 a 5 5 0 1 0 0 -10 z"/>
</svg>"#;
    let path = scratch("slot_hole.svg");
    std::fs::write(&path, svg).expect("write svg");
    let profiles = read_svg_profiles(&path, Unit::Millimetre).expect("read svg profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].holes().len(), 1);
    let expected = 30.0 * 20.0 + PI * 100.0 - PI * 25.0;
    assert!(
        (profiles[0].area() - expected).abs() < 1e-6,
        "{} vs {expected}",
        profiles[0].area()
    );

    // Round-trip Cadio's own svg_profile output (including Inch scaling).
    let hole = vec![
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 2.0,
            from: Point2::new(2.0, 0.0),
            to: Point2::new(-2.0, 0.0),
            turn: Turn::Cw,
        },
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 2.0,
            from: Point2::new(-2.0, 0.0),
            to: Point2::new(2.0, 0.0),
            turn: Turn::Cw,
        },
    ];
    let original = Profile::slot(20.0, 8.0).with_holes(vec![hole]);
    let exported = svg_profile(&original, Unit::Inch);
    let back = svg_to_profiles(&read_svg_str(&exported).unwrap(), Unit::Inch).expect("round-trip");
    assert_eq!(back.len(), 1);
    assert!((back[0].area() - original.area()).abs() < 1e-4);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn svg_96dpi_px_and_explicit_refusals() {
    // 96px x 96px == 1 inch x 1 inch at 96 DPI.
    let svg_px = r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="96" height="96"/></svg>"#;
    let profiles = svg_to_profiles(&read_svg_str(svg_px).unwrap(), Unit::Inch).expect("96px=1in");
    assert!((profiles[0].area() - 1.0).abs() < 1e-9);

    // Open path without Z
    let open_svg =
        r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M 0 0 L 10 0 L 10 10"/></svg>"#;
    assert!(matches!(
        svg_to_profiles(&read_svg_str(open_svg).unwrap(), Unit::Millimetre),
        Err(SvgError::InvalidProfile(_))
    ));

    // Unsupported cubic Bezier command
    let bezier_svg =
        r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M 0 0 C 1 2 3 4 5 0 Z"/></svg>"#;
    assert!(matches!(
        svg_to_profiles(&read_svg_str(bezier_svg).unwrap(), Unit::Millimetre),
        Err(SvgError::Unsupported(_))
    ));
}

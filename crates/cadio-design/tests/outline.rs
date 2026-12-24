#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;
use std::path::PathBuf;

use cadio_design::{Part, Plane, Profile, eval_rust_dsl};
use cadio_kernel::mass;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-design-2d-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn an_outline_closes_into_a_profile() {
    let open = Profile::from_points([[0.0, 0.0], [20.0, 0.0], [20.0, 6.0]]);
    let closed = open.close().expect("three corners close");
    assert_eq!(closed.points().len(), 3);
}

#[test]
fn two_corners_do_not_close() {
    let open = Profile::from_points([[0.0, 0.0], [20.0, 0.0]]);
    assert!(open.close().is_err());
}

#[test]
fn a_repeated_last_point_is_refused() {
    let open = Profile::from_points([[0.0, 0.0], [20.0, 0.0], [20.0, 6.0], [0.0, 0.0]]);
    assert!(open.close().is_err());
}

#[test]
fn profile_from_svg_and_dxf_extrude_end_to_end_and_report_provenance() {
    // 1. Exact SVG slot with polygonal hole -> approximated == false, extrudes cleanly.
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
  <path d="M 5 0 H 35 A 10 10 0 0 1 35 20 H 5 A 10 10 0 0 1 5 0 Z"/>
  <rect x="17" y="7" width="6" height="6"/>
</svg>"#;
    let svg_path = scratch("bracket.svg");
    std::fs::write(&svg_path, svg).expect("write svg");

    let svg_profile = Profile::from_svg(&svg_path).expect("import svg");
    let svg_report = svg_profile.import_report().expect("svg report");
    assert!(!svg_report.approximated);
    assert_eq!(svg_report.chord_tolerance, None);

    let svg_part = Part::new("svg_bracket")
        .sketch("body", svg_profile.to_sketch(Plane::XY).extrude(0.05, 9.95));
    let svg_body = svg_part.body().expect("build svg part");
    let expected_svg_area = 30.0 * 20.0 + PI * 100.0 - 36.0;
    assert!(
        (mass::volume(&svg_body) - expected_svg_area * 10.0).abs() < 1e-2,
        "svg volume {} vs {}",
        mass::volume(&svg_body),
        expected_svg_area * 10.0
    );

    // 2. Bezier SVG -> approximated == true with explicit chord_tolerance.
    let bezier_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <path d="M 0 20 C 0 5 20 5 20 20 Z"/>
</svg>"#;
    let bezier_profile = Profile::from_svg_str(bezier_svg).expect("import bezier svg");
    let bezier_report = bezier_profile.import_report().expect("bezier report");
    assert!(bezier_report.approximated);
    assert!(bezier_report.chord_tolerance.is_some());
    assert_eq!(bezier_report.approximated_entities, 1);

    // 3. DXF LWPOLYLINE -> approximated == false, extrudes cleanly.
    let dxf = "\
0
SECTION
2
ENTITIES
0
LWPOLYLINE
8
PROFILE
70
1
10
0.0
20
0.0
10
30.0
20
0.0
10
30.0
20
15.0
10
0.0
20
15.0
0
ENDSEC
0
EOF
";
    let dxf_path = scratch("plate.dxf");
    std::fs::write(&dxf_path, dxf).expect("write dxf");

    let dxf_profile = Profile::from_dxf(&dxf_path).expect("import dxf");
    let dxf_report = dxf_profile.import_report().expect("dxf report");
    assert!(!dxf_report.approximated);
    assert_eq!(dxf_report.exact_entities, 1);

    let dxf_part = Part::new("dxf_plate").sketch("body", dxf_profile.extrude_symmetric(8.0));
    let dxf_body = dxf_part.body().expect("build dxf part");
    assert!(
        (mass::volume(&dxf_body) - 30.0 * 15.0 * 8.0).abs() < 1e-3,
        "dxf volume {}",
        mass::volume(&dxf_body)
    );

    // 4. Rust DSL evaluator (`eval_rust_dsl`) supports Profile::from_svg and Profile::from_dxf.
    let dsl_source = format!(
        r#"
use cadio_design::prelude::*;

pub fn svg_part() -> Part {{
    let p = Profile::from_svg("{}").expect("svg");
    Part::new("svg_part").sketch("base", p.to_sketch(Plane::XY).extrude(1.0, 9.0))
}}

pub fn dxf_part() -> Part {{
    let p = Profile::from_dxf("{}").expect("dxf");
    Part::new("dxf_part").sketch("base", p.extrude_symmetric(8.0))
}}
"#,
        svg_path.display().to_string().replace('\\', "/"),
        dxf_path.display().to_string().replace('\\', "/"),
    );
    let evaluated = eval_rust_dsl(&dsl_source).expect("eval_rust_dsl with SVG/DXF profiles");
    assert_eq!(evaluated.parts.len(), 2);
    let eval_dxf_body = evaluated.parts[1].body().expect("build evaluated dxf");
    assert!((mass::volume(&eval_dxf_body) - 3600.0).abs() < 1e-3);

    // 5. Negative controls: open SVG and self-crossing DXF fail explicitly.
    let open_svg =
        r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M 0 0 L 10 0 L 10 10"/></svg>"#;
    assert!(Profile::from_svg_str(open_svg).is_err());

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
    assert!(Profile::from_dxf_str(bowtie_dxf).is_err());

    let _ = std::fs::remove_file(&svg_path);
    let _ = std::fs::remove_file(&dxf_path);
}

#[test]
fn curved_hole_reports_chord_tolerance_approximation_and_preserves_volume() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
  <rect x="0" y="0" width="40" height="20"/>
  <circle cx="20" cy="10" r="4"/>
</svg>"#;
    let profile = Profile::from_svg_str(svg).expect("import svg with circular hole");
    let report = profile.import_report().expect("import report");
    assert!(
        report.approximated,
        "polygonized circular hole must report approximated == true"
    );
    assert_eq!(
        report.chord_tolerance,
        Some(cadio_exchange::DEFAULT_PROFILE_CHORD_TOLERANCE_MM)
    );
    assert!(report.approximated_entities >= 2);

    let body = Part::new("plate_with_circle_hole")
        .sketch("body", profile.extrude_symmetric(10.0))
        .body()
        .expect("build extruded plate with circular hole");
    let expected_vol = (40.0 * 20.0 - PI * 16.0) * 10.0;
    assert!(
        (mass::volume(&body) - expected_vol).abs() / expected_vol < 5e-3,
        "volume {} vs expected {expected_vol}",
        mass::volume(&body)
    );
}

#[test]
fn multiple_disjoint_outer_profiles_are_explicitly_refused() {
    let multi_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="20mm" viewBox="0 0 60 20">
  <rect x="0" y="0" width="10" height="10"/>
  <rect x="30" y="0" width="10" height="10"/>
</svg>"#;
    let svg_err = Profile::from_svg_str(multi_svg).expect_err("2 disjoint SVG rects must fail");
    assert!(
        svg_err.to_string().contains("2 disjoint outer profiles"),
        "unexpected error: {svg_err}"
    );

    let multi_dxf = "\
0
SECTION
2
ENTITIES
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
CIRCLE
8
0
10
30.0
20
0.0
40
5.0
0
ENDSEC
0
EOF
";
    let dxf_err = Profile::from_dxf_str(multi_dxf).expect_err("2 disjoint DXF circles must fail");
    assert!(
        dxf_err.to_string().contains("2 disjoint outer profiles"),
        "unexpected error: {dxf_err}"
    );
}

#[test]
fn circle_and_annulus_profiles_convert_via_to_sketch_and_extrude() {
    let cyl = Part::new("p")
        .sketch("s", Profile::circle(5.0).extrude_symmetric(2.0))
        .body()
        .expect("Profile::circle extrudes into valid cylinder");
    let expected_cyl = PI * 25.0 * 2.0;
    assert!(
        (mass::volume(&cyl) - expected_cyl).abs() / expected_cyl < 1e-4,
        "cyl volume {} vs {expected_cyl}",
        mass::volume(&cyl)
    );

    let tube = Part::new("t")
        .sketch("s", Profile::annulus(6.0, 3.0).extrude_symmetric(4.0))
        .body()
        .expect("Profile::annulus extrudes into valid hollow cylinder");
    let expected_tube = PI * (36.0 - 9.0) * 4.0;
    assert!(
        (mass::volume(&tube) - expected_tube).abs() / expected_tube < 1e-2,
        "tube volume {} vs {expected_tube}",
        mass::volume(&tube)
    );
}

#[test]
fn large_radius_curved_hole_honors_reported_chord_tolerance() {
    let r = 5000.0_f64;
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12000mm" height="12000mm" viewBox="0 0 12000 12000">
  <rect x="0" y="0" width="12000" height="12000"/>
  <circle cx="6000" cy="6000" r="5000"/>
</svg>"#;
    let profile = Profile::from_svg_str(svg).expect("import large-radius circular hole");
    let report = profile.import_report().expect("report");
    let reported_tol = report.chord_tolerance.expect("chord_tolerance reported");
    assert!(report.approximated);
    assert!(
        (reported_tol - cadio_exchange::DEFAULT_PROFILE_CHORD_TOLERANCE_MM).abs() < 1e-12,
        "expected 0.05 mm chord tolerance, got {reported_tol}"
    );

    let hole = &profile.holes()[0];
    assert!(
        hole.len() > 512,
        "r=5000mm hole must exceed 512 chords to satisfy 0.05mm sagitta, got {}",
        hole.len()
    );
    let cx = 6000.0_f64;
    let cy = 6000.0_f64;
    for i in 0..hole.len() {
        let a = hole[i];
        let b = hole[(i + 1) % hole.len()];
        let mid_x = 0.5 * (a[0] + b[0]);
        let mid_y = 0.5 * (a[1] + b[1]);
        let sagitta = r - (mid_x - cx).hypot(mid_y - cy);
        assert!(
            sagitta <= reported_tol + 1e-9,
            "chord {i} sagitta {sagitta} exceeds reported tolerance {reported_tol}"
        );
    }
}

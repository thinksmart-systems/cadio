#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::f64::consts::FRAC_1_SQRT_2;
use std::path::PathBuf;

use cadio_exchange::{
    StepError, StepExportAssembly, StepPartSpec, read_assembly_with_report, read_step_with_report,
    step_assembly_text, step_text, write_step_assembly,
};
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{CurveDef, NurbsCurve, OccurrencePlacement, Point3, Profile, Tolerance, Unit};

mod support;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-w21-ap214-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn rational_nurbs_curve_round_trips_via_part21_complex_instance() {
    // Take a valid box and replace one edge's curve with a rational quadratic NURBS curve
    // connecting the same two endpoints (collinear weighted arc/curve so topology & validation hold).
    let mut box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    let edge0 = box_.edges[0].clone();
    let p0 = box_.vertex(edge0.vertices[0]).unwrap().point;
    let p2 = box_.vertex(edge0.vertices[1]).unwrap().point;
    let p_mid = Point3::new(
        0.5 * (p0.x + p2.x),
        0.5 * (p0.y + p2.y),
        0.5 * (p0.z + p2.z),
    );
    let rational = NurbsCurve::new(
        2,
        vec![p0, p_mid, p2],
        vec![1.0, FRAC_1_SQRT_2, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("rational curve");
    support::forget_edge_pcurves(&mut box_, edge0.id);
    box_.curves[edge0.curve.0] = CurveDef::Nurbs(rational.clone());

    let text = step_text(&box_, Unit::Millimetre).expect("write rational STEP");
    assert!(
        text.contains("RATIONAL_B_SPLINE_CURVE"),
        "non-uniform weights emit Part 21 complex instance:\n{text}"
    );

    let path = scratch("rational_curve.step");
    std::fs::write(&path, &text).expect("write");
    let (back, report) = read_step_with_report(&path).expect("read back rational NURBS");
    assert!(report.diagnostic.closed);
    assert_eq!(report.diagnostic.open_edges, 0);

    let restored = back
        .curves
        .iter()
        .find_map(|c| match c {
            CurveDef::Nurbs(n) => Some(n),
            _ => None,
        })
        .expect("restored NURBS curve");
    assert!((restored.weights[1] - FRAC_1_SQRT_2).abs() < 1e-12);
    assert!((mass::volume(&back) - mass::volume(&box_)).abs() < 1e-6);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn standalone_rational_b_spline_is_refused() {
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('bad rational'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=APPLICATION_CONTEXT('automotive design');
#2=MECHANICAL_CONTEXT('',#1,'mechanical');
#3=SI_UNIT(.MILLI.,.METRE.);
#4=RATIONAL_B_SPLINE_CURVE((1.0,0.7,1.0));
ENDSEC;
END-ISO-10303-21;
";
    let path = scratch("bad_rational.step");
    std::fs::write(&path, step).expect("write");
    let err = read_step_with_report(&path).expect_err("standalone rational must fail");
    assert!(matches!(err, StepError::Unsupported(_)));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn styled_multi_part_ap214_assembly_round_trips_names_colors_and_placements() {
    let plate = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("plate");
    let pin = extrude(
        &Profile::circle(3.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        Tolerance::default(),
    )
    .expect("pin");

    let asm = StepExportAssembly {
        name: "bracket_assembly".to_owned(),
        unit: Unit::Millimetre,
        parts: vec![
            StepPartSpec {
                name: "base_plate".to_owned(),
                body: plate.clone(),
                color_rgb: Some([0.2, 0.45, 0.85]),
                placements: vec![
                    OccurrencePlacement::at_origin(),
                    OccurrencePlacement {
                        x: 40.0,
                        y: 10.0,
                        z: 0.0,
                        spin: 45.0,
                        tilt: 0.0,
                        roll: 0.0,
                    },
                ],
            },
            StepPartSpec {
                name: "dowel_pin".to_owned(),
                body: pin.clone(),
                color_rgb: Some([0.9, 0.25, 0.1]),
                placements: vec![OccurrencePlacement {
                    x: 0.0,
                    y: 25.0,
                    z: 2.0,
                    spin: 0.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };

    let text = step_assembly_text(&asm).expect("render assembly");
    for token in [
        "PRODUCT(",
        "NEXT_ASSEMBLY_USAGE_OCCURRENCE(",
        "ITEM_DEFINED_TRANSFORMATION(",
        "AXIS2_PLACEMENT_3D(",
        "COLOUR_RGB(",
        "FILL_AREA_STYLE_COLOUR(",
        "SURFACE_STYLE_FILL_AREA(",
        "PRESENTATION_STYLE_ASSIGNMENT(",
        "STYLED_ITEM(",
    ] {
        assert!(text.contains(token), "missing {token} in AP214 assembly");
    }

    let path = scratch("styled_asm.step");
    write_step_assembly(&path, &asm).expect("write assembly");
    let (back, report) = read_assembly_with_report(&path).expect("read assembly with report");

    assert_eq!(back.instances.len(), 3);
    assert_eq!(back.instances[0].name, "base_plate");
    assert_eq!(back.instances[1].name, "base_plate");
    assert_eq!(back.instances[2].name, "dowel_pin");

    assert!((mass::volume(&back.instances[0].body) - mass::volume(&plate)).abs() < 1e-6);
    assert!((mass::volume(&back.instances[2].body) - mass::volume(&pin)).abs() < 1e-6);
    assert!((back.instances[1].placement.x - 40.0).abs() < 1e-9);
    assert!((back.instances[1].placement.spin - 45.0).abs() < 1e-6);
    assert!((back.instances[2].placement.y - 25.0).abs() < 1e-9);

    assert!(report.diagnostic.closed);
    assert_eq!(report.diagnostic.open_edges, 0);
    assert!(report.diagnostic.warnings.is_empty());
    assert!(report.part_name.is_some());
    assert_eq!(report.color_rgb, Some([0.2, 0.45, 0.85]));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn read_step_with_report_diagnoses_open_shell_without_silent_healing() {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let mut text = step_text(&box_, Unit::Millimetre).expect("step");

    // Drop the last ADVANCED_FACE reference from CLOSED_SHELL so 4 edges become open boundaries.
    let shell_line = text
        .lines()
        .find(|l| l.contains("=CLOSED_SHELL("))
        .expect("closed shell")
        .to_owned();
    let prefix = shell_line.split("(#").next().unwrap();
    let list = shell_line
        .split("(#")
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let refs: Vec<&str> = list.split(',').collect();
    assert_eq!(refs.len(), 6);
    let five = refs[..5].join(",");
    let open_shell_line = format!("{prefix}(#{five}));");
    text = text.replace(&shell_line, &open_shell_line);

    let path = scratch("open_shell.step");
    std::fs::write(&path, &text).expect("write open shell");

    let (body, report) = read_step_with_report(&path).expect("diagnose open shell");
    assert_eq!(body.kind, cadio_model::BodyKind::Sheet);
    assert!(!report.diagnostic.closed);
    assert_eq!(report.diagnostic.total_edges, 12);
    assert_eq!(report.diagnostic.paired_edges, 8);
    assert_eq!(report.diagnostic.open_edges, 4);
    assert!(!report.diagnostic.warnings.is_empty());
    let _ = std::fs::remove_file(&path);
}

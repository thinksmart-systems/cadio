//! Independent STEP AP214/AP242 import tolerance and placement tests.
//! All STEP payloads in this file are self-authored synthetic test cases.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::read_step_with_report;
use cadio_kernel::validate::validate;
use cadio_model::{BodyKind, CurveDef, Point3};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_temp_step(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("cadio-test-w10-step-import");
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("{name}_{id}.step"));
    std::fs::write(&path, content).expect("write temp step");
    path
}

fn step_header() -> &'static str {
    "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('test'),'2;1');\nFILE_NAME('test.step','2026-11-28',('test'),('test'),'cadio','cadio','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n#3=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n#4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('ctx','3D'));\n"
}

#[test]
fn axis2_placement_3d_optional_dollar_axis_and_ref_direction() {
    let body = format!(
        "{}#10=CARTESIAN_POINT('',(10.,20.,30.));\n\
         #11=AXIS2_PLACEMENT_3D(' ',#10,$,$);\n\
         #12=DIRECTION('',(0.,1.,0.));\n\
         #13=AXIS2_PLACEMENT_3D(' ',#10,#12,$);\n\
         #20=CARTESIAN_POINT('',(20.,20.,30.));\n\
         #21=VERTEX_POINT('',#20);\n\
         #22=CIRCLE('',#11,10.);\n\
         #23=EDGE_CURVE('',#21,#21,#22,.T.);\n\
         #24=ORIENTED_EDGE('',*,*,#23,.T.);\n\
         #25=EDGE_LOOP('',(#24));\n\
         #26=FACE_OUTER_BOUND('',#25,.T.);\n\
         #27=PLANE('',#11);\n\
         #28=ADVANCED_FACE('',(#26),#27,.T.);\n\
         #29=PLANE('',#13);\n\
         #30=CARTESIAN_POINT('',(20.,20.,30.));\n\
         #31=CARTESIAN_POINT('',(10.,20.,40.));\n\
         #32=OPEN_SHELL('',(#28));\n\
         #33=SHELL_BASED_SURFACE_MODEL('',(#32));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header()
    );
    let path = write_temp_step("axis2_dollar", &body);
    let (imported, _report) = read_step_with_report(&path).expect("read dollar placement");
    let _ = std::fs::remove_file(&path);
    assert_eq!(imported.kind, BodyKind::Sheet);
    assert_eq!(imported.shells[0].faces.len(), 1);
    validate(&imported).expect("valid sheet");
}

#[test]
fn parabola_wire_and_extrusion_exact_nurbs() {
    let wire_step = format!(
        "{}#10=CARTESIAN_POINT('',(40.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=PARABOLA('',#13,1.);\n\
         #15=CARTESIAN_POINT('',(41.,-2.,0.));\n\
         #16=CARTESIAN_POINT('',(41.,2.,0.));\n\
         #17=TRIMMED_CURVE('',#14,(#15,PARAMETER_VALUE(-2.)),(#16,PARAMETER_VALUE(2.)),.T.,.PARAMETER.);\n\
         #18=GEOMETRIC_CURVE_SET('',(#17));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header()
    );
    let path = write_temp_step("parabola_wire", &wire_step);
    let (wire, _) = read_step_with_report(&path).expect("read parabola wire");
    let _ = std::fs::remove_file(&path);
    assert_eq!(wire.kind, BodyKind::Wire);
    assert_eq!(wire.curves.len(), 1);
    let CurveDef::Nurbs(nc) = &wire.curves[0] else {
        panic!("expected CurveDef::Nurbs for parabola");
    };
    assert_eq!(nc.degree, 2);
    assert!(nc.point_at(0.0).distance(Point3::new(41.0, -2.0, 0.0)) < 1e-9);
    assert!(nc.point_at(0.5).distance(Point3::new(40.0, 0.0, 0.0)) < 1e-9);
    assert!(nc.point_at(1.0).distance(Point3::new(41.0, 2.0, 0.0)) < 1e-9);
    validate(&wire).expect("valid parabola wire");
}

#[test]
fn polyline_and_composite_curve_exact_nurbs() {
    let step = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(10.,5.,0.));\n\
         #13=POLYLINE('',(#10,#11,#12));\n\
         #14=CARTESIAN_POINT('',(10.,5.,0.));\n\
         #15=CARTESIAN_POINT('',(0.,5.,0.));\n\
         #16=DIRECTION('',(-1.,0.,0.));\n\
         #17=VECTOR('',#16,10.);\n\
         #18=LINE('',#14,#17);\n\
         #19=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#13);\n\
         #20=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#18);\n\
         #21=COMPOSITE_CURVE('',(#19,#20),.F.);\n\
         #22=GEOMETRIC_CURVE_SET('',(#21));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header()
    );
    let path = write_temp_step("polyline_composite", &step);
    let (wire, _) = read_step_with_report(&path).expect("read polyline + composite");
    let _ = std::fs::remove_file(&path);
    assert_eq!(wire.kind, BodyKind::Wire);
    assert_eq!(wire.curves.len(), 1);
    let CurveDef::Nurbs(nc) = &wire.curves[0] else {
        panic!("expected CurveDef::Nurbs");
    };
    assert_eq!(nc.degree, 1);
    assert!(nc.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)) < 1e-9);
    assert!(nc.point_at(1.0).distance(Point3::new(0.0, 5.0, 0.0)) < 1e-9);
    validate(&wire).expect("valid composite wire");
}

#[test]
fn tolerant_import_widens_within_cap() {
    // Circle of radius 10 with vertex at (10.02, 0, 0) -> 0.02 mm residual (< 0.05 mm cap)
    // and plane at z = 0.015 mm -> 0.015 mm CurveOffSurface residual.
    let step = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=CARTESIAN_POINT('',(0.,0.,0.015));\n\
         #15=AXIS2_PLACEMENT_3D('',#14,#11,#12);\n\
         #16=PLANE('',#15);\n\
         #17=CIRCLE('',#13,10.);\n\
         #18=CARTESIAN_POINT('',(10.02,0.,0.));\n\
         #19=VERTEX_POINT('',#18);\n\
         #20=EDGE_CURVE('',#19,#19,#17,.T.);\n\
         #21=ORIENTED_EDGE('',*,*,#20,.T.);\n\
         #22=EDGE_LOOP('',(#21));\n\
         #23=FACE_OUTER_BOUND('',#22,.T.);\n\
         #24=ADVANCED_FACE('',(#23),#16,.T.);\n\
         #25=OPEN_SHELL('',(#24));\n\
         #26=SHELL_BASED_SURFACE_MODEL('',(#25));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header()
    );
    let path = write_temp_step("tolerant_circle", &step);
    let (body, report) = read_step_with_report(&path).expect("read tolerant circle");
    let _ = std::fs::remove_file(&path);
    assert!(
        report
            .diagnostic
            .warnings
            .iter()
            .any(|w| w.contains("tolerance widening")),
        "expected tolerance widening warning, got {:?}",
        report.diagnostic.warnings
    );
    let v_tol = body.vertices[0].tolerance.linear();
    let e_tol = body.edges[0].tolerance.linear();
    let f_tol = body.shells[0].faces[0].tolerance.linear();
    assert!(v_tol >= e_tol && e_tol >= f_tol);
    assert!(v_tol <= 0.05 + 1e-9);
    validate(&body).expect("widened sheet passes validate");
}

#[test]
fn ap242_tessellated_solid_imports_cleanly() {
    // Closed tetrahedron as COMPLEX_TRIANGULATED_FACE with a 4-vertex triangle strip + single triangle.
    let step = format!(
        "{}#10=COORDINATES_LIST(' ',4,((0.,0.,0.),(10.,0.,0.),(0.,10.,0.),(0.,0.,10.)));\n\
         #11=COMPLEX_TRIANGULATED_FACE('',#10,4,((0.,0.,-1.)),$,(1,2,3,4),((1,3,2,4),(1,2,4),(1,4,3)),());\n\
         #12=TESSELLATED_SOLID('',(#11),$);\n\
         #13=TESSELLATED_SHAPE_REPRESENTATION('',(#12),#4);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header()
    );
    let path = write_temp_step("ap242_tessellated", &step);
    let (body, report) = read_step_with_report(&path).expect("read ap242 tessellated");
    let _ = std::fs::remove_file(&path);
    assert_eq!(body.shells[0].faces.len(), 4);
    assert_eq!(report.diagnostic.open_edges, 0);
    assert_eq!(body.kind, BodyKind::Solid);
    validate(&body).expect("valid ap242 tessellated solid");
}

#[test]
fn composite_curve_with_non_xy_circle_arc_matches_exact_3d_points() {
    // Circle of radius 10 in XZ plane (normal = (0, 1, 0)), trimmed from 0 to pi/2:
    // x_axis = (1, 0, 0), y_axis = normal x x_axis = (0, 0, -1).
    // At theta=0: (10, 0, 0); at theta=pi/4: (5*sqrt(2), 0, -5*sqrt(2)); at theta=pi/2: (0, 0, -10).
    let step = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,1.,0.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=CIRCLE('',#13,10.);\n\
         #15=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #16=CARTESIAN_POINT('',(0.,0.,-10.));\n\
         #17=TRIMMED_CURVE('',#14,(#15,PARAMETER_VALUE(0.)),(#16,PARAMETER_VALUE(1.5707963267948966)),.T.,.PARAMETER.);\n\
         #18=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#17);\n\
         #19=COMPOSITE_CURVE('',(#18),.F.);\n\
         #20=GEOMETRIC_CURVE_SET('',(#19));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header()
    );
    let path = write_temp_step("composite_xz_circle", &step);
    let (wire, _) = read_step_with_report(&path).expect("read composite xz circle");
    let _ = std::fs::remove_file(&path);
    let CurveDef::Nurbs(nc) = &wire.curves[0] else {
        panic!("expected CurveDef::Nurbs");
    };
    let s2 = 5.0 * std::f64::consts::SQRT_2;
    assert!(nc.point_at(0.0).distance(Point3::new(10.0, 0.0, 0.0)) < 1e-9);
    assert!(nc.point_at(0.5).distance(Point3::new(s2, 0.0, -s2)) < 1e-9);
    assert!(nc.point_at(1.0).distance(Point3::new(0.0, 0.0, -10.0)) < 1e-9);
    validate(&wire).expect("valid composite xz circle wire");
}

#[test]
fn conversion_based_unit_length_measure_with_unit_resolves_inches() {
    let step = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('inch test'),'2;1');\nFILE_NAME('inch.step','2026-11-28',('t'),('t'),'c','c','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
    #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
    #2=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#1);\n\
    #3=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
    #4=(CONVERSION_BASED_UNIT('INCH',#2)LENGTH_UNIT()NAMED_UNIT(#3));\n\
    #5=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
    #6=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
    #7=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#4,#5,#6))REPRESENTATION_CONTEXT('ctx','3D'));\n\
    #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
    #11=CARTESIAN_POINT('',(1.,0.,0.));\n\
    #12=POLYLINE('',(#10,#11));\n\
    #13=GEOMETRIC_CURVE_SET('',(#12));\n\
    ENDSEC;\nEND-ISO-10303-21;\n";
    let path = write_temp_step("inch_unit", step);
    let (wire, _) = read_step_with_report(&path).expect("read inch conversion unit");
    let _ = std::fs::remove_file(&path);
    assert!(wire.vertices[1].point.x > 25.39 && wire.vertices[1].point.x < 25.41);
}

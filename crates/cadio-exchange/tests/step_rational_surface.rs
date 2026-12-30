//! Regression tests for rational `B_SPLINE_SURFACE` STEP import and round-trip.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeSet;
use std::path::PathBuf;

use cadio_kernel::nurbs;
use cadio_kernel::tessellate::tessellate;
use cadio_model::{Body, NurbsSurface, Point3, SurfaceDef, Tolerance};

fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "cadio-exchange-step-rational-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).expect("a temporary directory");
    directory.join(name)
}

fn collect_face_vertex_points(body: &Body, face_index: usize) -> Vec<Point3> {
    let face = &body.shells[0].faces[face_index];
    let mut vertex_ids = BTreeSet::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let edge = body.edge(coedge.edge).expect("edge");
            vertex_ids.insert(edge.vertices[0]);
            vertex_ids.insert(edge.vertices[1]);
        }
    }
    vertex_ids
        .into_iter()
        .map(|id| body.vertex(id).expect("vertex").point)
        .collect()
}

fn rational_patch_step(unit_section: &str) -> String {
    // Non-square rational B-spline surface: degree_u = 3, degree_v = 2;
    // multiplicities_u = (4, 1, 4) -> 5 control points in u;
    // multiplicities_v = (3, 3) -> 3 control points in v (5x3 grid, u != v).
    // Corners (u, v) in {(0,0), (1,0), (1,1), (0,1)} coincide with the 4 corner control points
    // because the knot vectors are clamped and corner weights are 1.0.
    format!(
        "ISO-10303-21;\n\
         HEADER;\n\
         FILE_DESCRIPTION(('rational surface'),'2;1');\n\
         FILE_NAME('rational.step','2026-01-01T00:00:00',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
         ENDSEC;\n\
         DATA;\n\
         #1=APPLICATION_CONTEXT('automotive design');\n\
         #2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);\n\
         #3=PRODUCT_CONTEXT('',#1,'mechanical');\n\
         #4=PRODUCT('P','P','',(#3));\n\
         #5=PRODUCT_DEFINITION_FORMATION('','',#4);\n\
         #6=PRODUCT_DEFINITION('design','',#5,#7);\n\
         #7=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n\
         #8=PRODUCT_DEFINITION_SHAPE('','',#6);\n\
         #9=SHAPE_DEFINITION_REPRESENTATION(#8,#10);\n\
         #10=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#11),#12);\n\
         {unit_section}\n\
         #11=MANIFOLD_SOLID_BREP('Solid',#20);\n\
         #20=CLOSED_SHELL('',(#21,#28));\n\
         #21=ADVANCED_FACE('',(#22),#30,.T.);\n\
         #22=FACE_OUTER_BOUND('',#23,.T.);\n\
         #23=EDGE_LOOP('',(#24,#25,#26,#27));\n\
         #24=ORIENTED_EDGE('',*,*,#240,.T.);\n\
         #25=ORIENTED_EDGE('',*,*,#250,.T.);\n\
         #26=ORIENTED_EDGE('',*,*,#260,.T.);\n\
         #27=ORIENTED_EDGE('',*,*,#270,.T.);\n\
         #28=ADVANCED_FACE('',(#29),#31,.F.);\n\
         #29=FACE_OUTER_BOUND('',#290,.T.);\n\
         #290=EDGE_LOOP('',(#271,#261,#251,#241));\n\
         #241=ORIENTED_EDGE('',*,*,#240,.F.);\n\
         #251=ORIENTED_EDGE('',*,*,#250,.F.);\n\
         #261=ORIENTED_EDGE('',*,*,#260,.F.);\n\
         #271=ORIENTED_EDGE('',*,*,#270,.F.);\n\
         #31=PLANE('',#32);\n\
         #32=AXIS2_PLACEMENT_3D('',#100,#33,#34);\n\
         #33=DIRECTION('',(0.0,0.0,1.0));\n\
         #34=DIRECTION('',(1.0,0.0,0.0));\n\
         #240=EDGE_CURVE('',#400,#401,#500,.T.);\n\
         #250=EDGE_CURVE('',#401,#402,#501,.T.);\n\
         #260=EDGE_CURVE('',#402,#403,#502,.T.);\n\
         #270=EDGE_CURVE('',#403,#400,#503,.T.);\n\
         #400=VERTEX_POINT('',#100);\n\
         #401=VERTEX_POINT('',#112);\n\
         #402=VERTEX_POINT('',#114);\n\
         #403=VERTEX_POINT('',#102);\n\
         #500=LINE('',#100,#600);\n\
         #501=LINE('',#112,#601);\n\
         #502=LINE('',#114,#602);\n\
         #503=LINE('',#102,#603);\n\
         #600=VECTOR('',#610,1.0);\n\
         #601=VECTOR('',#611,1.0);\n\
         #602=VECTOR('',#612,1.0);\n\
         #603=VECTOR('',#613,1.0);\n\
         #610=DIRECTION('',(1.0,0.0,0.0));\n\
         #611=DIRECTION('',(0.0,1.0,0.0));\n\
         #612=DIRECTION('',(-1.0,0.0,0.0));\n\
         #613=DIRECTION('',(0.0,-1.0,0.0));\n\
         #100=CARTESIAN_POINT('',(0.0,0.0,0.0));\n\
         #101=CARTESIAN_POINT('',(0.0,5.0,0.0));\n\
         #102=CARTESIAN_POINT('',(0.0,10.0,0.0));\n\
         #103=CARTESIAN_POINT('',(4.0,0.0,0.0));\n\
         #104=CARTESIAN_POINT('',(4.0,5.0,3.0));\n\
         #105=CARTESIAN_POINT('',(4.0,10.0,0.0));\n\
         #106=CARTESIAN_POINT('',(10.0,0.0,0.0));\n\
         #107=CARTESIAN_POINT('',(10.0,5.0,4.5));\n\
         #108=CARTESIAN_POINT('',(10.0,10.0,0.0));\n\
         #109=CARTESIAN_POINT('',(16.0,0.0,0.0));\n\
         #110=CARTESIAN_POINT('',(16.0,5.0,2.0));\n\
         #111=CARTESIAN_POINT('',(16.0,10.0,0.0));\n\
         #112=CARTESIAN_POINT('',(20.0,0.0,0.0));\n\
         #113=CARTESIAN_POINT('',(20.0,5.0,0.0));\n\
         #114=CARTESIAN_POINT('',(20.0,10.0,0.0));\n\
         #30=(\n\
           BOUNDED_SURFACE()\n\
           B_SPLINE_SURFACE(3,2,(\n\
             (#100,#101,#102),\n\
             (#103,#104,#105),\n\
             (#106,#107,#108),\n\
             (#109,#110,#111),\n\
             (#112,#113,#114)\n\
           ),.UNSPECIFIED.,.F.,.F.,.F.)\n\
           B_SPLINE_SURFACE_WITH_KNOTS((4,1,4),(3,3),(0.0,0.5,1.0),(0.0,1.0),.UNSPECIFIED.)\n\
           GEOMETRIC_REPRESENTATION_ITEM()\n\
           RATIONAL_B_SPLINE_SURFACE((\n\
             (1.0,0.75,1.0),\n\
             (0.85,0.6,0.9),\n\
             (1.2,0.95,1.1),\n\
             (0.7,0.55,0.8),\n\
             (1.0,0.85,1.0)\n\
           ))\n\
           REPRESENTATION_ITEM('')\n\
           SURFACE()\n\
         );\n\
         ENDSEC;\n\
         END-ISO-10303-21;\n"
    )
}

#[test]
fn non_square_rational_b_spline_surface_vertices_lie_on_evaluated_surface() {
    let unit_section = "#12=(GEOMETRIC_REPRESENTATION_CONTEXT(3)\n\
                        GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#13))\n\
                        GLOBAL_UNIT_ASSIGNED_CONTEXT((#14,#15,#16))\n\
                        REPRESENTATION_CONTEXT('Context',''));\n\
                        #13=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.0E-6),#14,'distance','');\n\
                        #14=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
                        #15=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
                        #16=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));";
    let path = scratch("non-square-mm.step");
    std::fs::write(&path, rational_patch_step(unit_section)).expect("written");

    let (body, _) = cadio_exchange::read_step(&path).expect("imported");
    let _ = std::fs::remove_file(&path);

    assert_eq!(body.shells[0].faces.len(), 2);
    let surface = match &body.surfaces[body.shells[0].faces[0].surface.0] {
        SurfaceDef::Nurbs(surface) => surface.as_ref(),
        other => panic!("expected NURBS surface, got {other:?}"),
    };
    assert_eq!(surface.degree_u, 3);
    assert_eq!(surface.degree_v, 2);
    assert_eq!(surface.control.len(), 5);
    assert_eq!(surface.control[0].len(), 3);

    for vertex in collect_face_vertex_points(&body, 0) {
        let (u, v) = nurbs::invert(surface, vertex, 1e-6)
            .unwrap_or_else(|| panic!("vertex {vertex:?} did not invert onto rational surface"));
        let (evaluated, _, _) = nurbs::evaluate(surface, u, v);
        let dist = (evaluated - vertex).length();
        assert!(
            dist < 1e-6,
            "vertex {vertex:?} evaluated {dist} mm away at ({u}, {v})"
        );
    }

    let mesh = tessellate(&body, Tolerance::default()).expect("tessellates cleanly");
    assert!(!mesh.is_empty());
}

#[test]
fn non_square_rational_b_spline_surface_scales_with_file_units() {
    // 1 inch = 25.4 mm; control points and vertex points must scale identically.
    let unit_section = "#12=(GEOMETRIC_REPRESENTATION_CONTEXT(3)\n\
                        GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#13))\n\
                        GLOBAL_UNIT_ASSIGNED_CONTEXT((#14,#15,#16))\n\
                        REPRESENTATION_CONTEXT('Context',''));\n\
                        #13=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.0E-6),#14,'distance','');\n\
                        #14=(CONVERSION_BASED_UNIT('INCH',#17)LENGTH_UNIT()NAMED_UNIT(*));\n\
                        #17=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#18);\n\
                        #18=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
                        #15=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
                        #16=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));";
    let path = scratch("non-square-inch.step");
    std::fs::write(&path, rational_patch_step(unit_section)).expect("written");

    let (body, _unit) = cadio_exchange::read_step(&path).expect("imported");
    let _ = std::fs::remove_file(&path);

    let surface = match &body.surfaces[body.shells[0].faces[0].surface.0] {
        SurfaceDef::Nurbs(surface) => surface.as_ref(),
        other => panic!("expected NURBS surface, got {other:?}"),
    };
    // Control point #114 is (20, 10, 0) in inches -> (508, 254, 0) in mm.
    let corner = surface.control[4][2];
    assert!((corner.x - 508.0).abs() < 1e-9, "x={}", corner.x);
    assert!((corner.y - 254.0).abs() < 1e-9, "y={}", corner.y);

    for vertex in collect_face_vertex_points(&body, 0) {
        let (u, v) = nurbs::invert(surface, vertex, 1e-6)
            .unwrap_or_else(|| panic!("vertex {vertex:?} did not invert onto scaled surface"));
        let (evaluated, _, _) = nurbs::evaluate(surface, u, v);
        let dist = (evaluated - vertex).length();
        assert!(dist < 1e-6, "scaled vertex distance {dist}");
    }

    let mesh = tessellate(&body, Tolerance::default()).expect("tessellates cleanly");
    assert!(!mesh.is_empty());
}

#[test]
fn non_square_rational_patch_round_trips_preserving_grid_and_evaluation() {
    let p = |x, y, z| Point3::new(x, y, z);
    let surface = NurbsSurface::new(
        3,
        2,
        vec![
            vec![p(0.0, 0.0, 0.0), p(0.0, 4.0, 1.0), p(0.0, 8.0, 0.0)],
            vec![p(3.0, 0.0, 1.0), p(3.0, 4.0, 2.5), p(3.0, 8.0, 1.0)],
            vec![p(7.0, 0.0, 2.0), p(7.0, 4.0, 4.0), p(7.0, 8.0, 2.0)],
            vec![p(11.0, 0.0, 1.0), p(11.0, 4.0, 2.0), p(11.0, 8.0, 1.0)],
            vec![p(14.0, 0.0, 0.0), p(14.0, 4.0, 1.0), p(14.0, 8.0, 0.0)],
        ],
        vec![
            vec![1.0, 0.75, 1.0],
            vec![0.85, 0.6, 0.9],
            vec![1.2, 0.95, 1.1],
            vec![0.7, 0.55, 0.8],
            vec![1.0, 0.85, 1.0],
        ],
        vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("valid non-square rational surface");

    let target = scratch("non-square-roundtrip.step");
    cadio_exchange::write_surface(&target, &surface).expect("written");
    let back = match cadio_exchange::read_surface(&target).expect("read back") {
        SurfaceDef::Nurbs(back) => *back,
        other => panic!("expected NURBS surface, got {other:?}"),
    };
    let _ = std::fs::remove_file(&target);

    assert_eq!(back.control, surface.control);
    assert_eq!(back.knots_u, surface.knots_u);
    assert_eq!(back.knots_v, surface.knots_v);
    for (row_b, row_o) in back.weights.iter().zip(&surface.weights) {
        for (wb, wo) in row_b.iter().zip(row_o) {
            assert!((wb - wo).abs() < 1e-12, "{wb} vs {wo}");
        }
    }
    for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
        for v in [0.0, 0.3, 0.7, 1.0] {
            let (pb, _, _) = nurbs::evaluate(&back, u, v);
            let (po, _, _) = nurbs::evaluate(&surface, u, v);
            assert!(
                (pb - po).length() < 1e-12,
                "at ({u}, {v}): {pb:?} vs {po:?}"
            );
        }
    }
}

#[test]
fn a_hollow_bend_preserves_its_balance_and_inertia_through_step() {
    use cadio_kernel::loft::{SweepOptions, sweep_hollow_tube};
    use cadio_model::{CurveDef, Unit, Vector3};

    let radius = 40.;
    let angle = std::f64::consts::FRAC_PI_3;
    let axis = Vector3::new(0., 0., 1.);
    let mid = CurveDef::angle_of(Point3::default(), axis, Point3::new(1., 0., 0.));
    let spine = CurveDef::arc(Point3::default(), axis, radius, mid - angle / 2., angle);
    let bend = sweep_hollow_tube(
        3.,
        2.,
        &spine,
        SweepOptions::default(),
        Tolerance::default(),
    )
    .expect("annular bend");
    let path = scratch("balance.step");
    cadio_exchange::write_step(&path, &bend, Unit::Millimetre).expect("export bend");
    let (read, _) = cadio_exchange::read_step(&path).expect("read bend");
    let _ = std::fs::remove_file(&path);

    // Weight each ring element by its distance from the bend axis.
    let q = (9. + 4.) / 4.;
    let x = (radius + q / radius) * (angle / 2.).sin() / (angle / 2.);
    let mass = std::f64::consts::PI * (9. - 4.) * radius * angle;
    let iz = mass * (radius * radius + 3. * q - x * x);
    let m = cadio_kernel::mass::moments(&read).expect("closed spline panels");
    assert!(m.centroid.distance(Point3::new(x, 0., 0.)) < 1e-5, "{m:?}");
    assert!((m.inertia[2][2] - iz).abs() < iz * 5e-6, "{m:?}");
}

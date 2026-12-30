//! A written STEP file is checked by reading it back and measuring the body it states.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_kernel::capability::Limit;
use cadio_kernel::revolve::{plane_for, ring_profile};
use cadio_kernel::{Hole, cut_through_hole, extrude, mass, revolve};
use cadio_model::{Axis, Body, Profile, Tolerance, Unit, Vector3};

/// A path in the temporary directory: an export test never writes into the repository.
fn scratch(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("cadio-exchange-step-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a temporary directory");
    directory.join(name)
}

/// Write a body and read it back, the way a document is saved and reopened.
fn round_trip(body: &Body, unit: Unit, name: &str) -> (Body, Unit) {
    let path = scratch(name);
    cadio_exchange::write_step(&path, body, unit).expect("written");
    cadio_exchange::read_step(&path).expect("read back")
}

/// The structure a reader must give back, since a file that loses a face has lost a face.
fn structure(body: &Body) -> (usize, usize, usize, usize, usize) {
    (
        body.vertices.len(),
        body.edges.len(),
        body.face_count(),
        body.surfaces.len(),
        body.curves.len(),
    )
}

fn assert_same_measurements(before: &Body, after: &Body) {
    assert_eq!(structure(after), structure(before), "the same structure");
    let volume = mass::volume(before);
    let area = mass::area(before);
    assert!(
        (mass::volume(after) - volume).abs() < 1e-9,
        "{} against {volume}",
        mass::volume(after)
    );
    assert!(
        (mass::area(after) - area).abs() < 1e-9,
        "{} against {area}",
        mass::area(after)
    );
}

#[test]
fn a_box_round_trips_through_step() {
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    let (back, unit) = round_trip(&body, Unit::Millimetre, "box.step");
    assert_eq!(unit, Unit::Millimetre);
    assert_same_measurements(&body, &back);
    assert_eq!(structure(&back), (8, 12, 6, 6, 12));
    assert!((mass::volume(&back) - 2000.0).abs() < 1e-9);
    assert!((mass::area(&back) - 1000.0).abs() < 1e-9);
}

#[test]
fn a_profile_extrude_round_trips_through_step() {
    // Arcs in the profile, so the file has to carry cylinders and the part of each circle
    // its edges use.
    let body = extrude(
        &Profile::slot(20.0, 8.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a slot");
    let (back, unit) = round_trip(&body, Unit::Millimetre, "slot.step");
    assert_eq!(unit, Unit::Millimetre);
    assert_same_measurements(&body, &back);
    assert_eq!(structure(&back), structure(&body));
}

#[test]
fn a_boolean_with_a_hole_round_trips_through_step() {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    let body = cut_through_hole(&box_, Hole::at(0.0, 0.0, 2.0)).expect("a hole through it");
    let (back, unit) = round_trip(&body, Unit::Millimetre, "holed.step");
    assert_eq!(unit, Unit::Millimetre);
    assert_same_measurements(&body, &back);
    assert_eq!(structure(&back), structure(&body));
}

#[test]
fn a_revolved_ring_round_trips_through_step() {
    // A taper, so the file has to carry a cone and its semi-angle.
    let body = revolve(
        &ring_profile(2.0, 5.0, 4.0, 6.0),
        plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("a revolved ring");
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "the ring has a cone in it"
    );
    let (back, unit) = round_trip(&body, Unit::Millimetre, "ring.step");
    assert_eq!(unit, Unit::Millimetre);
    assert_same_measurements(&body, &back);
}

#[test]
fn solid_cones_and_frustums_round_trip_through_step() {
    let cases = [
        ("cone", ring_profile(0.0, 3.0, 0.0, 4.0), 1.0),
        ("frustum", ring_profile(0.0, 3.0, 1.0, 4.0), 1.0),
    ];
    for (name, profile, scale) in cases {
        let body = revolve(&profile, plane_for(Axis::Z), Axis::Z, Tolerance::default())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        cadio_kernel::validate::validate(&body).expect("axis-touching revolve validates");
        let (back, unit) = round_trip(&body, Unit::Millimetre, &format!("{name}.step"));
        assert_eq!(unit, Unit::Millimetre);
        assert_eq!(back.face_count(), body.face_count());
        let expected = mass::volume(&body) * scale;
        assert!(
            (mass::volume(&back) - expected).abs() < 1e-6,
            "{name}: volume {} vs {expected}",
            mass::volume(&back)
        );
        assert!(
            (mass::area(&back) - mass::area(&body)).abs() < 1e-6,
            "{name}: area {} vs {}",
            mass::area(&back),
            mass::area(&body)
        );
    }
}

#[test]
fn a_ring_torus_round_trips_through_step() {
    let body = cadio_kernel::torus(7.0, 2.5, Tolerance::default()).expect("a ring torus");
    let (back, unit) = round_trip(&body, Unit::Millimetre, "torus.step");
    assert_eq!(unit, Unit::Millimetre);
    let volume = mass::volume(&body);
    assert!(
        (mass::volume(&back) - volume).abs() / volume < 1e-9,
        "torus volume {} vs {volume}",
        mass::volume(&back)
    );
    assert!(
        (mass::area(&back) - mass::area(&body)).abs() < 1e-6,
        "torus area {} vs {}",
        mass::area(&back),
        mass::area(&body)
    );
}

#[test]
fn the_file_is_in_millimetres_and_the_document_gets_its_own_unit_back() {
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    let path = scratch("inches.step");
    cadio_exchange::write_step(&path, &body, Unit::Inch).expect("written");
    let text = std::fs::read_to_string(&path).expect("the written text");
    assert!(
        text.contains("508.0"),
        "20 inches is written as 508 millimetres"
    );
    assert!(text.contains("document unit: in"), "{text:.400}");

    let (back, unit) = cadio_exchange::read_step(&path).expect("read back");
    assert_eq!(unit, Unit::Inch, "the document's own unit comes back");
    assert_eq!(structure(&back), structure(&body));
    let before = mass::volume(&body);
    let after = mass::volume(&back);
    // Converted out to millimetres and back, so the volume is the same up to the rounding
    // of one multiplication and one division.
    assert!(
        (after - before).abs() / before < 1e-12,
        "{after} against {before}"
    );
}

#[test]
fn an_entity_the_subset_does_not_know_is_refused_by_name() {
    let path = scratch("clothoid.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('a clothoid'),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=APPLICATION_CONTEXT('automotive design');\n\
         #2=MECHANICAL_CONTEXT('',#1,'mechanical');\n\
         #3=SI_UNIT(.MILLI.,.METRE.);\n\
         #4=CLOTHOID('',#1,2.0);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("written");

    let error = cadio_exchange::read_step(&path).expect_err("a clothoid is not in the subset");
    assert_eq!(
        error.to_string(),
        "the entity `CLOTHOID` is not one this subset reads"
    );
    assert_eq!(
        error,
        cadio_exchange::StepError::Unknown {
            entity: "CLOTHOID".to_owned()
        }
    );
}

#[test]
fn a_b_spline_statement_that_cannot_be_read_is_refused_by_its_own_reason() {
    // The entity is in the subset now: a statement that does not carry the arguments it
    // needs is refused for that reason, which is a different finding from "unknown entity".
    let path = scratch("short-bspline.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('a short b-spline'),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=APPLICATION_CONTEXT('automotive design');\n\
         #2=MECHANICAL_CONTEXT('',#1,'mechanical');\n\
         #3=SI_UNIT(.MILLI.,.METRE.);\n\
         #4=B_SPLINE_SURFACE_WITH_KNOTS('',3,3,(),.UNSPECIFIED.,.F.,.F.,.F.,(),());\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("written");

    let error = cadio_exchange::read_step(&path).expect_err("the statement is short");
    let words = error.to_string();
    assert!(words.contains("fewer than 12 arguments"), "{words}");
}

#[test]
fn a_surface_a_step_direction_cannot_carry_is_refused_by_name() {
    let mut body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    // A plane whose normal carries a length: STEP states a direction, which has none, so
    // writing this would silently change the surface.
    body.surfaces[0] = cadio_model::SurfaceDef::Plane {
        origin: cadio_model::Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(2.0, 0.0, 0.0),
    };
    let error = cadio_exchange::write_step(&scratch("lengthy.step"), &body, Unit::Millimetre)
        .expect_err("a direction with a length is not a direction");
    assert_eq!(
        error.to_string(),
        "PLANE: the direction (2.0, 0.0, 0.0) is not a unit vector, and a STEP DIRECTION cannot \
         carry its length"
    );
}

#[test]
fn the_tolerance_the_body_claims_survives_the_round_trip() {
    // A body states how closely it agrees with its own definitions; a file that drops that
    // and re-derives one from the extent hands back a different claim.
    let mut body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    body.tolerance = Tolerance::stated(2.5e-4, 1e-9, 3e-3).expect("a usable tolerance");

    let (back, _) = round_trip(&body, Unit::Millimetre, "tolerance.step");

    assert_eq!(back.tolerance, body.tolerance, "the claim comes back");
    assert_same_measurements(&body, &back);
}

#[test]
fn a_polynomial_patch_round_trips_through_step() {
    // Quadratic along u, linear along v, every weight one: the form a
    // B_SPLINE_SURFACE_WITH_KNOTS states without a RATIONAL_B_SPLINE_SURFACE beside it.
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let control = vec![
        vec![point3(0.0, 0.0, 0.0), point3(0.0, 0.0, 4.0)],
        vec![point3(2.0, 2.0, 0.0), point3(2.0, 2.0, 4.0)],
        vec![point3(4.0, 0.0, 0.0), point3(4.0, 0.0, 4.0)],
    ];
    let weights = vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]];
    let surface = cadio_model::NurbsSurface::new(
        2,
        1,
        control.clone(),
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a patch");
    let _ = half;

    let target = scratch("patch.step");
    cadio_exchange::write_surface(&target, &surface).expect("written");
    let back = match cadio_exchange::read_surface(&target).expect("read") {
        cadio_model::SurfaceDef::Nurbs(back) => *back,
        other => panic!("expected a free-form surface, got {other:?}"),
    };

    assert_eq!(back.degree_u, 2);
    assert_eq!(back.degree_v, 1);
    assert_eq!(
        back.control, surface.control,
        "control points come back exact"
    );
    assert_eq!(back.knots_u, surface.knots_u);
    assert_eq!(back.knots_v, surface.knots_v);
    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_rational_patch_round_trips_as_a_complex_instance_preserving_weights() {
    let w_mid = std::f64::consts::FRAC_1_SQRT_2;
    let surface = cadio_model::NurbsSurface::new(
        2,
        1,
        vec![
            vec![point3(2.0, 0.0, 0.0), point3(2.0, 0.0, 4.0)],
            vec![point3(2.0, 2.0, 0.0), point3(2.0, 2.0, 4.0)],
            vec![point3(0.0, 2.0, 0.0), point3(0.0, 2.0, 4.0)],
        ],
        vec![vec![1.0, 1.0], vec![w_mid, w_mid], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a patch");

    let target = scratch("rational.step");
    cadio_exchange::write_surface(&target, &surface).expect("written as complex instance");
    let text = std::fs::read_to_string(&target).expect("text");
    assert!(text.contains("RATIONAL_B_SPLINE_SURFACE"), "{text}");

    let back = match cadio_exchange::read_surface(&target).expect("read back") {
        cadio_model::SurfaceDef::Nurbs(back) => *back,
        other => panic!("expected a free-form surface, got {other:?}"),
    };
    assert_eq!(back.control, surface.control);
    assert_eq!(back.knots_u, surface.knots_u);
    assert_eq!(back.knots_v, surface.knots_v);
    for (row_back, row_orig) in back.weights.iter().zip(&surface.weights) {
        for (wb, wo) in row_back.iter().zip(row_orig) {
            assert!((wb - wo).abs() < 1e-12, "weight {wb} vs {wo}");
        }
    }
    let _ = std::fs::remove_file(&target);
}

fn point3(x: f64, y: f64, z: f64) -> cadio_model::Point3 {
    cadio_model::Point3::new(x, y, z)
}

#[test]
fn ap214_applied_assignment_metadata_and_strict_geometry_refusal() {
    let box_body = extrude(
        &Profile::rectangle(12.0, 8.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("box");
    let raw = cadio_exchange::step::step_text(&box_body, Unit::Millimetre).expect("step");
    let metadata = "\
#9001=PERSON('1','Author','Test',$,$,$);\n\
#9002=ORGANIZATION($,'Cadio','');\n\
#9003=PERSON_AND_ORGANIZATION(#9001,#9002);\n\
#9004=PERSON_AND_ORGANIZATION_ROLE('creator');\n\
#9005=APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT(#9003,#9004,(#9001));\n\
#9006=DATE_AND_TIME(#9007,#9008);\n\
#9007=CALENDAR_DATE(2026,7,12);\n\
#9008=LOCAL_TIME(10,0,0.0,#9009);\n\
#9009=COORDINATED_UNIVERSAL_TIME_OFFSET(0,0,.AHEAD.);\n\
#9010=DATE_TIME_ROLE('creation_date');\n\
#9011=APPLIED_DATE_AND_TIME_ASSIGNMENT(#9006,#9010,(#9001));\n\
ENDSEC;";
    let with_meta = raw.replacen("ENDSEC;", metadata, 1);
    let tmp = scratch("ap214_applied_meta.step");
    std::fs::write(&tmp, &with_meta).expect("write");

    let (imported, report) =
        cadio_exchange::step::read_step_with_report(&tmp).expect("AP214 metadata reads");
    assert!(report.diagnostic.closed);
    cadio_kernel::validate::validate(&imported).expect("validates");
    assert!((mass::volume(&imported) - 12.0 * 8.0 * 6.0).abs() < 1e-6);

    // Unknown geometric entities must still be strictly refused by name.
    let edge = raw
        .lines()
        .find(|line| line.contains("=EDGE_CURVE("))
        .unwrap();
    let curve = edge.split('#').nth(3).unwrap().split(',').next().unwrap();
    let with_clothoid = raw
        .replace(edge, &edge.replace(&format!("#{curve},"), "#9904,"))
        .replacen(
            "ENDSEC;",
            "#9900=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #9901=DIRECTION('',(0.,0.,1.));\n\
         #9902=DIRECTION('',(1.,0.,0.));\n\
         #9903=AXIS2_PLACEMENT_3D('',#9900,#9901,#9902);\n\
         #9904=CLOTHOID('',#9903,2.0);\n\
         ENDSEC;",
            1,
        );
    let tmp_bad = scratch("ap214_unknown_geom.step");
    std::fs::write(&tmp_bad, &with_clothoid).expect("write");
    match cadio_exchange::step::read_step_with_report(&tmp_bad) {
        Err(cadio_exchange::StepError::Unknown { entity }) => assert_eq!(entity, "CLOTHOID"),
        other => panic!("expected StepError::Unknown(CLOTHOID), got {other:?}"),
    }
}

#[test]
fn cylindrical_wall_spans_survive_step_across_the_periodic_seam() {
    use cadio_kernel::facts::compile_body_facts;
    use cadio_kernel::revolve::revolve_angle;

    for degrees in [360.0_f64, 315., -270., 90., -30.] {
        let radians = degrees.to_radians();
        let stock = revolve_angle(
            &ring_profile(2., 5., 5., 6.),
            plane_for(Axis::Z),
            Axis::Z,
            radians,
            Tolerance::default(),
        )
        .expect("a cylindrical sector");
        let (back, _) = round_trip(&stock, Unit::Millimetre, &format!("sector-{degrees}.step"));
        for body in [&stock, &back] {
            let facts = compile_body_facts(body, Tolerance::default());
            assert_eq!(facts.cylinders.len(), 2);
            for side in facts.cylinders {
                assert!(
                    (side.angular_span - radians.abs()).abs() < 1e-9,
                    "{degrees} degrees: {side:?}"
                );
            }
        }
    }
}

fn split_sleeve(middle_radius: f64, degrees: f64) -> Body {
    use cadio_model::Point2;

    // Three coaxial sections, with either a continuous wall, a thin web
    // between blind bores, or an internal relief between two lands.
    let p = Point2::new;
    let mut points = vec![
        p(1.6, -3.),
        p(4., -3.),
        p(4., 3.),
        p(1.6, 3.),
        p(1.6, 0.005),
    ];
    if middle_radius != 1.6 {
        points.extend([p(middle_radius, 0.005), p(middle_radius, -0.005)]);
    }
    points.push(p(1.6, -0.005));
    cadio_kernel::revolve::revolve_angle(
        &Profile::polyline(&points).expect("sleeve section"),
        plane_for(Axis::Z),
        Axis::Z,
        degrees.to_radians(),
        Tolerance::default(),
    )
    .expect("turned sleeve")
}

#[test]
fn separate_coaxial_walls_keep_their_own_depths_across_step() {
    use cadio_kernel::facts::{CylinderKind, compile_body_facts};
    for middle in [0., 2.1] {
        let stock = split_sleeve(middle, 360.);
        let (back, _) = round_trip(
            &stock,
            Unit::Millimetre,
            &format!("separated-{middle}.step"),
        );
        for body in [&stock, &back] {
            let facts = compile_body_facts(body, body.tolerance);
            let bores: Vec<_> = facts
                .cylinders
                .iter()
                .filter(|c| c.kind == CylinderKind::Bore && (c.diameter - 3.2).abs() < 1e-9)
                .collect();
            assert_eq!(bores.len(), 2, "{bores:?}");
            for (bore, z) in bores.iter().zip([-1.5025, 1.5025]) {
                assert!(
                    (bore.center[2] - z).abs() < 1e-9 && (bore.height - 2.995).abs() < 1e-9,
                    "{bore:?}"
                );
            }
        }
    }
}

#[test]
fn axial_splits_preserve_one_angular_span_across_step() {
    use cadio_kernel::facts::{CylinderKind, compile_body_facts};
    for degrees in [360., 90., -270.] {
        let mut stock = split_sleeve(1.6, degrees);
        // Visit both ends before the patch that joins them.
        let faces = &stock.shells[0].faces;
        let inner:Vec<_>=faces.iter().enumerate().filter_map(|(i,face)| {
            matches!(stock.surface(face.surface),Some(cadio_model::SurfaceDef::Cylinder{radius,..}) if (radius-1.6).abs()<1e-9).then_some(i)
        }).collect();
        assert_eq!(inner.len(), 3);
        stock.shells[0].faces.swap(inner[1], inner[2]);
        let (back, _) = round_trip(
            &stock,
            Unit::Millimetre,
            &format!("continuous-{degrees}.step"),
        );
        for body in [&stock, &back] {
            let facts = compile_body_facts(body, body.tolerance);
            let mut bores = facts
                .cylinders
                .iter()
                .filter(|c| c.kind == CylinderKind::Bore);
            let bore = bores.next().expect("sleeve bore");
            assert!(bores.next().is_none());
            assert_eq!(bore.face_count, 3);
            assert!((bore.height - 6.).abs() < 1e-9);
            assert!(
                (bore.angular_span - degrees.to_radians().abs()).abs() < 1e-9,
                "{bore:?}"
            );
        }
    }
}

#[test]
fn trimmed_hyperbola_wire_imports_exact_rational_quadratic_forward_reversed_and_subdivided() {
    let a = 3.0_f64;
    let b = 2.0_f64;
    let p_neg = (a * (-0.7_f64).cosh(), b * (-0.7_f64).sinh());
    let p_pos = (a * 0.9_f64.cosh(), b * 0.9_f64.sinh());
    let step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('trimmed hyperbola'),'2;1');\n\
         FILE_NAME('hyp.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=HYPERBOLA('',#5,{a},{b});\n\
         #7=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(-1.5)),(PARAMETER_VALUE(1.5)),.T.,.PARAMETER.);\n\
         #8=CARTESIAN_POINT('',({},{},0.));\n\
         #9=CARTESIAN_POINT('',({},{},0.));\n\
         #10=TRIMMED_CURVE('',#6,(#8),(#9),.F.,.CARTESIAN.);\n\
         #11=GEOMETRIC_CURVE_SET('',(#7,#10));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        p_neg.0, p_neg.1, p_pos.0, p_pos.1
    );
    let (body, _report) = cadio_exchange::step::parse_step_with_report(&step)
        .expect("trimmed hyperbola wire imports cleanly");
    assert_eq!(body.kind, cadio_model::BodyKind::Wire);
    assert_eq!(body.curves.len(), 2);

    // Curve 0: span = 3.0 -> subdivided into 3 rational degree-2 segments (7 control points).
    let cadio_model::CurveDef::Nurbs(ref c0) = body.curves[0] else {
        panic!("expected CurveDef::Nurbs for hyperbola");
    };
    assert_eq!(c0.degree, 2);
    assert_eq!(c0.control.len(), 7);
    assert!(c0.weights.iter().all(|&w| (1.0..=1.2).contains(&w)));
    for i in 0..=30 {
        let u = i as f64 / 30.0;
        let pt = c0.point_at(u);
        assert!(pt.x > 0.0 && pt.z.abs() < 1e-12);
        let implicit = (pt.x / a).powi(2) - (pt.y / b).powi(2);
        assert!(
            (implicit - 1.0).abs() < 1e-11,
            "curve 0 u={u}: (x/a)^2 - (y/b)^2 = {implicit}"
        );
    }
    assert!((c0.point_at(0.0).y - b * (-1.5_f64).sinh()).abs() < 1e-11);
    assert!((c0.point_at(1.0).y - b * 1.5_f64.sinh()).abs() < 1e-11);

    // Curve 1: point-trimmed with sense = .F., runs from p_pos -> p_neg along the hyperbola.
    let cadio_model::CurveDef::Nurbs(ref c1) = body.curves[1] else {
        panic!("expected CurveDef::Nurbs for reversed hyperbola");
    };
    assert_eq!(c1.degree, 2);
    assert!((c1.point_at(0.0).x - p_pos.0).abs() < 1e-11);
    assert!((c1.point_at(0.0).y - p_pos.1).abs() < 1e-11);
    assert!((c1.point_at(1.0).x - p_neg.0).abs() < 1e-11);
    assert!((c1.point_at(1.0).y - p_neg.1).abs() < 1e-11);
    for i in 0..=20 {
        let u = i as f64 / 20.0;
        let pt = c1.point_at(u);
        let implicit = (pt.x / a).powi(2) - (pt.y / b).powi(2);
        assert!(
            (implicit - 1.0).abs() < 1e-11,
            "curve 1 u={u}: (x/a)^2 - (y/b)^2 = {implicit}"
        );
    }
}

#[test]
fn hyperbola_2d_pcurve_matches_on_aligned_plane_and_invalid_hyperbolas_refuse() {
    let a = 4.0_f64;
    let b = 3.0_f64;
    let t0 = -0.5_f64;
    let t1 = 0.5_f64;
    let p0 = (a * t0.cosh(), b * t0.sinh());
    let p1 = (a * t1.cosh(), b * t1.sinh());

    // Open planar sheet bounded by one hyperbolic arc (with untrimmed 2D HYPERBOLA pcurve)
    // and one closing straight chord. Plane frame matches `CurveDef::basis(Z)` so pcurve agrees.
    let step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('2d hyperbola pcurve'),'2;1');\n\
         FILE_NAME('hyp2d.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=PLANE('',#5);\n\
         #7=CARTESIAN_POINT('',({},{},0.));\n\
         #8=CARTESIAN_POINT('',({},{},0.));\n\
         #9=VERTEX_POINT('',#7);\n\
         #10=VERTEX_POINT('',#8);\n\
         #11=HYPERBOLA('',#5,{a},{b});\n\
         #12=CARTESIAN_POINT('',(0.,0.));\n\
         #13=DIRECTION('',(1.,0.));\n\
         #14=AXIS2_PLACEMENT_2D('',#12,#13);\n\
         #15=HYPERBOLA('',#14,{a},{b});\n\
         #16=DEFINITIONAL_REPRESENTATION('',(#15),#17);\n\
         #17=(GEOMETRIC_REPRESENTATION_CONTEXT(2) PARAMETRIC_REPRESENTATION_CONTEXT() REPRESENTATION_CONTEXT('2D',''));\n\
         #18=PCURVE('',#6,#16);\n\
         #19=SURFACE_CURVE('',#11,(#18),.PCURVE_S1.);\n\
         #20=EDGE_CURVE('',#9,#10,#19,.T.);\n\
         #21=DIRECTION('',(0.,-1.,0.));\n\
         #22=VECTOR('',#21,1.);\n\
         #23=LINE('',#8,#22);\n\
         #24=EDGE_CURVE('',#10,#9,#23,.T.);\n\
         #25=ORIENTED_EDGE('',*,*,#20,.T.);\n\
         #26=ORIENTED_EDGE('',*,*,#24,.T.);\n\
         #27=EDGE_LOOP('',(#25,#26));\n\
         #28=FACE_OUTER_BOUND('',#27,.T.);\n\
         #29=ADVANCED_FACE('',(#28),#6,.T.);\n\
         #30=OPEN_SHELL('',(#29));\n\
         #31=SHELL_BASED_SURFACE_MODEL('',(#30));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        p0.0, p0.1, p1.0, p1.1
    );
    let (body, report) = cadio_exchange::step::parse_step_with_report(&step)
        .expect("planar sheet with 2D HYPERBOLA pcurve imports");
    assert_eq!(body.kind, cadio_model::BodyKind::Sheet);
    let coedge0 = &body.shells[0].faces[0].loops[0].coedges[0];
    assert!(
        matches!(coedge0.pcurve, Some(cadio_model::PCurve::Nurbs2(_))),
        "expected matched 2D Nurbs2 pcurve for HYPERBOLA, warnings={:?}",
        report.diagnostic.warnings
    );
    assert!(
        !report
            .diagnostic
            .warnings
            .iter()
            .any(|w| w.contains("PCURVE #18")),
        "aligned 2D HYPERBOLA pcurve should match without fallback: {:?}",
        report.diagnostic.warnings
    );

    // Invalid / degenerate HYPERBOLA cases must all refuse cleanly with StepError::Unsupported.
    let invalid_cases = [
        (
            "non-positive semi_axis",
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n#3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=HYPERBOLA('',#5,0.,2.);\n\
             #7=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(-1.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);\n\
             #8=GEOMETRIC_CURVE_SET('',(#7));\nENDSEC;\nEND-ISO-10303-21;\n",
        ),
        (
            "negative semi_imag_axis",
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n#3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=HYPERBOLA('',#5,2.,-1.);\n\
             #7=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(-1.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);\n\
             #8=GEOMETRIC_CURVE_SET('',(#7));\nENDSEC;\nEND-ISO-10303-21;\n",
        ),
        (
            "degenerate zero-length trim",
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n#3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=HYPERBOLA('',#5,2.,3.);\n\
             #7=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(0.5)),(PARAMETER_VALUE(0.5)),.T.,.PARAMETER.);\n\
             #8=GEOMETRIC_CURVE_SET('',(#7));\nENDSEC;\nEND-ISO-10303-21;\n",
        ),
        (
            "unbounded overflow trim",
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n#3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=HYPERBOLA('',#5,2.,3.);\n\
             #7=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1000.)),.T.,.PARAMETER.);\n\
             #8=GEOMETRIC_CURVE_SET('',(#7));\nENDSEC;\nEND-ISO-10303-21;\n",
        ),
        (
            "untrimmed wire hyperbola",
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n#3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=HYPERBOLA('',#5,2.,3.);\n\
             #7=GEOMETRIC_CURVE_SET('',(#6));\nENDSEC;\nEND-ISO-10303-21;\n",
        ),
        (
            "off-curve negative-branch vertex",
            "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n#3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=PLANE('',#5);\n#7=HYPERBOLA('',#5,4.,3.);\n\
             #8=CARTESIAN_POINT('',(-4.,0.,0.));\n#9=CARTESIAN_POINT('',(4.,0.,0.));\n\
             #10=VERTEX_POINT('',#8);\n#11=VERTEX_POINT('',#9);\n\
             #12=EDGE_CURVE('',#10,#11,#7,.T.);\n\
             #13=ORIENTED_EDGE('',*,*,#12,.T.);\n#14=EDGE_LOOP('',(#13));\n\
             #15=FACE_OUTER_BOUND('',#14,.T.);\n#16=ADVANCED_FACE('',(#15),#6,.T.);\n\
             #17=OPEN_SHELL('',(#16));\n#18=SHELL_BASED_SURFACE_MODEL('',(#17));\n\
             ENDSEC;\nEND-ISO-10303-21;\n",
        ),
    ];
    for (label, payload) in invalid_cases {
        let err = cadio_exchange::step::parse_step_with_report(payload)
            .expect_err(&format!("{label} must be refused"));
        assert!(
            matches!(err, cadio_exchange::StepError::Unsupported(_)),
            "{label}: expected StepError::Unsupported, got {err:?}"
        );
    }
}

#[test]
fn hyperbola_revolution_and_extrusion_generators_undo_sweep_for_bounds_outside_unit_range() {
    use cadio_kernel::surface_eval::SurfaceEval;
    use cadio_model::Point3;

    // XY hyperbola (a=2, b=3) revolved around the X-axis with generator bounds [2.0, 3.0] and
    // angular boundaries at pi/2 (+Z) and 3*pi/2 (-Z), so all four face vertices have Y = 0.
    let (a, b) = (2.0_f64, 3.0_f64);
    let (t0, t1) = (2.0_f64, 3.0_f64);
    let (x0, r0) = (a * t0.cosh(), b * t0.sinh());
    let (x1, r1) = (a * t1.cosh(), b * t1.sinh());
    let rev_step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('revolved hyperbola'),'2;1');\n\
         FILE_NAME('rev_hyp.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=HYPERBOLA('',#5,{a},{b});\n\
         #7=AXIS1_PLACEMENT('',#2,#4);\n\
         #8=SURFACE_OF_REVOLUTION('',#6,#7);\n\
         #9=CARTESIAN_POINT('',({x0},0.,{r0}));\n\
         #10=CARTESIAN_POINT('',({x1},0.,{r1}));\n\
         #11=CARTESIAN_POINT('',({x1},0.,{nr1}));\n\
         #12=CARTESIAN_POINT('',({x0},0.,{nr0}));\n\
         #13=VERTEX_POINT('',#9);\n\
         #14=VERTEX_POINT('',#10);\n\
         #15=VERTEX_POINT('',#11);\n\
         #16=VERTEX_POINT('',#12);\n\
         #17=DIRECTION('',(0.,-1.,0.));\n\
         #18=AXIS2_PLACEMENT_3D('',#2,#17,#4);\n\
         #19=HYPERBOLA('',#18,{a},{b});\n\
         #20=DIRECTION('',(0.,1.,0.));\n\
         #21=AXIS2_PLACEMENT_3D('',#2,#20,#4);\n\
         #22=HYPERBOLA('',#21,{a},{b});\n\
         #23=CARTESIAN_POINT('',({x0},0.,0.));\n\
         #24=CARTESIAN_POINT('',({x1},0.,0.));\n\
         #25=AXIS2_PLACEMENT_3D('',#23,#4,#3);\n\
         #26=AXIS2_PLACEMENT_3D('',#24,#4,#3);\n\
         #27=CIRCLE('',#25,{r0});\n\
         #28=CIRCLE('',#26,{r1});\n\
         #29=EDGE_CURVE('',#13,#14,#19,.T.);\n\
         #30=EDGE_CURVE('',#14,#15,#28,.T.);\n\
         #31=EDGE_CURVE('',#15,#16,#22,.F.);\n\
         #32=EDGE_CURVE('',#16,#13,#27,.F.);\n\
         #33=ORIENTED_EDGE('',*,*,#29,.T.);\n\
         #34=ORIENTED_EDGE('',*,*,#30,.T.);\n\
         #35=ORIENTED_EDGE('',*,*,#31,.T.);\n\
         #36=ORIENTED_EDGE('',*,*,#32,.T.);\n\
         #37=EDGE_LOOP('',(#33,#34,#35,#36));\n\
         #38=FACE_OUTER_BOUND('',#37,.T.);\n\
         #39=ADVANCED_FACE('',(#38),#8,.T.);\n\
         #40=OPEN_SHELL('',(#39));\n\
         #41=SHELL_BASED_SURFACE_MODEL('',(#40));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        nr0 = -r0,
        nr1 = -r1
    );
    let (rev_body, _) = cadio_exchange::step::parse_step_with_report(&rev_step)
        .expect("revolved hyperbola sheet imports");
    let surf = &rev_body.surfaces[0];
    for corner in [
        Point3::new(x0, 0.0, r0),
        Point3::new(x1, 0.0, r1),
        Point3::new(x1, 0.0, -r1),
        Point3::new(x0, 0.0, -r0),
    ] {
        let cp = SurfaceEval::closest_point(surf, corner, None, 1e-6)
            .expect("corner projects onto revolved hyperbola");
        assert!(
            cp.point.distance(corner) < 1e-8,
            "revolved hyperbola generator missed corner {corner:?}: closest={:?}, dist={}",
            cp.point,
            cp.point.distance(corner)
        );
    }

    // Oblique linear extrusion along (1, 2, 5) of XY hyperbola on [2.0, 3.0]: vertices shifted
    // out of the XY plane by s = 10 must invert back to generator bounds [2.0, 3.0].
    let (dx, dy, dz) = (1.0_f64, 2.0_f64, 5.0_f64);
    let dlen = (dx * dx + dy * dy + dz * dz).sqrt();
    let (ux, uy, uz) = (dx / dlen, dy / dlen, dz / dlen);
    let s = 10.0_f64;
    let ext_step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('extruded hyperbola'),'2;1');\n\
         FILE_NAME('ext_hyp.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=HYPERBOLA('',#5,{a},{b});\n\
         #7=DIRECTION('',({ux},{uy},{uz}));\n\
         #8=VECTOR('',#7,1.);\n\
         #9=SURFACE_OF_LINEAR_EXTRUSION('',#6,#8);\n\
         #10=CARTESIAN_POINT('',({x0},{r0},0.));\n\
         #11=CARTESIAN_POINT('',({x1},{r1},0.));\n\
         #12=CARTESIAN_POINT('',({x1s},{r1s},{zs}));\n\
         #13=CARTESIAN_POINT('',({x0s},{r0s},{zs}));\n\
         #14=VERTEX_POINT('',#10);\n\
         #15=VERTEX_POINT('',#11);\n\
         #16=VERTEX_POINT('',#12);\n\
         #17=VERTEX_POINT('',#13);\n\
         #18=CARTESIAN_POINT('',({sx},{sy},{zs}));\n\
         #19=AXIS2_PLACEMENT_3D('',#18,#3,#4);\n\
         #20=HYPERBOLA('',#19,{a},{b});\n\
         #21=LINE('',#11,#8);\n\
         #22=LINE('',#10,#8);\n\
         #23=EDGE_CURVE('',#14,#15,#6,.T.);\n\
         #24=EDGE_CURVE('',#15,#16,#21,.T.);\n\
         #25=EDGE_CURVE('',#16,#17,#20,.F.);\n\
         #26=EDGE_CURVE('',#17,#14,#22,.F.);\n\
         #27=ORIENTED_EDGE('',*,*,#23,.T.);\n\
         #28=ORIENTED_EDGE('',*,*,#24,.T.);\n\
         #29=ORIENTED_EDGE('',*,*,#25,.T.);\n\
         #30=ORIENTED_EDGE('',*,*,#26,.T.);\n\
         #31=EDGE_LOOP('',(#27,#28,#29,#30));\n\
         #32=FACE_OUTER_BOUND('',#31,.T.);\n\
         #33=ADVANCED_FACE('',(#32),#9,.T.);\n\
         #34=OPEN_SHELL('',(#33));\n\
         #35=SHELL_BASED_SURFACE_MODEL('',(#34));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        sx = s * ux,
        sy = s * uy,
        zs = s * uz,
        x0s = x0 + s * ux,
        r0s = r0 + s * uy,
        x1s = x1 + s * ux,
        r1s = r1 + s * uy,
    );
    let (ext_body, _) = cadio_exchange::step::parse_step_with_report(&ext_step)
        .expect("extruded hyperbola sheet imports");
    let ext_surf = &ext_body.surfaces[0];
    for corner in [
        Point3::new(x0, r0, 0.0),
        Point3::new(x1, r1, 0.0),
        Point3::new(x1 + s * ux, r1 + s * uy, s * uz),
        Point3::new(x0 + s * ux, r0 + s * uy, s * uz),
    ] {
        let cp = SurfaceEval::closest_point(ext_surf, corner, None, 1e-6)
            .expect("corner projects onto extruded hyperbola");
        assert!(
            cp.point.distance(corner) < 1e-8,
            "extruded hyperbola generator missed corner {corner:?}: dist={}",
            cp.point.distance(corner)
        );
    }
}

#[test]
fn point_trimmed_offset_curve_on_untrimmed_hyperbola_bounds_beyond_unit_range() {
    use cadio_model::{Point3, Vector3};

    let (a, b, d) = (2.0_f64, 3.0_f64, 1.5_f64);
    let ref_dir = Vector3::new(0.0, 0.0, 1.0);
    let eval_off = |t: f64| -> Point3 {
        let p = Point3::new(a * t.cosh(), b * t.sinh(), 0.0);
        let tan = Vector3::new(a * t.sinh(), b * t.cosh(), 0.0)
            .normalized()
            .expect("unit tangent");
        let off = ref_dir.cross(tan).normalized().expect("unit offset");
        p + off * d
    };
    let q0 = eval_off(2.0);
    let q1 = eval_off(3.0);
    let q_mid = eval_off(2.5);

    let step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('point-trimmed offset hyperbola'),'2;1');\n\
         FILE_NAME('off_hyp.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=HYPERBOLA('',#5,{a},{b});\n\
         #7=OFFSET_CURVE_3D('',#6,{d},.F.,#3);\n\
         #8=CARTESIAN_POINT('',({},{},{}));\n\
         #9=CARTESIAN_POINT('',({},{},{}));\n\
         #10=TRIMMED_CURVE('',#7,(#8),(#9),.T.,.CARTESIAN.);\n\
         #11=TRIMMED_CURVE('',#7,(#8),(#9),.F.,.CARTESIAN.);\n\
         #12=GEOMETRIC_CURVE_SET('',(#10,#11));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        q0.x, q0.y, q0.z, q1.x, q1.y, q1.z
    );
    let (body, _) = cadio_exchange::step::parse_step_with_report(&step)
        .expect("point-trimmed offset hyperbola wire imports");
    assert_eq!(body.curves.len(), 2);

    // Forward (.T.): q0 -> q1 along offset hyperbola on [2.0, 3.0].
    let fwd = &body.curves[0];
    assert!(
        fwd.point_at(0.0).distance(q0) < 1e-4,
        "fwd start {:?} vs {q0:?}",
        fwd.point_at(0.0)
    );
    assert!(
        fwd.point_at(1.0).distance(q1) < 1e-4,
        "fwd end {:?} vs {q1:?}",
        fwd.point_at(1.0)
    );
    let min_mid_dist = (0..=40)
        .map(|i| fwd.point_at(i as f64 / 40.0).distance(q_mid))
        .fold(f64::INFINITY, f64::min);
    assert!(
        min_mid_dist < 2e-3,
        "offset hyperbola missed midpoint q_mid={q_mid:?}: min_dist={min_mid_dist}"
    );

    // Reversed (.F.): q1 -> q0.
    let rev = &body.curves[1];
    assert!(
        rev.point_at(0.0).distance(q1) < 1e-4,
        "rev start {:?} vs {q1:?}",
        rev.point_at(0.0)
    );
    assert!(
        rev.point_at(1.0).distance(q0) < 1e-4,
        "rev end {:?} vs {q0:?}",
        rev.point_at(1.0)
    );
}

#[test]
fn trimmed_composite_curve_preserves_native_hyperbola_parameterization() {
    use cadio_model::Point3;

    let (a, b) = (10.0_f64, 6.0_f64);
    let p_at = |t: f64| Point3::new(a * t.cosh(), b * t.sinh(), 0.0);

    // 1) Single trimmed HYPERBOLA [0, 1] inside a COMPOSITE_CURVE, trimmed at [0.25, 0.75]
    //    (both forward and reversed segment senses). Linear NURBS knot interpolation would miss
    //    P(0.25) and P(0.75) by ~0.025 mm; exact hyperbolic mapping matches to < 1e-10.
    // 2) Multi-segment COMPOSITE_CURVE: LINE [0, 1] + subdivided HYPERBOLA [0, 2.5], trimmed at
    //    [1.4, 3.1] (native hyperbola parameters [0.4, 2.1]).
    let step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('trimmed composite hyperbola'),'2;1');\n\
         FILE_NAME('comp_hyp.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=HYPERBOLA('',#5,{a},{b});\n\
         #7=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);\n\
         #8=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#7);\n\
         #9=COMPOSITE_CURVE('',(#8),.F.);\n\
         #10=TRIMMED_CURVE('',#9,(PARAMETER_VALUE(0.25)),(PARAMETER_VALUE(0.75)),.T.,.PARAMETER.);\n\
         #11=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.F.,#7);\n\
         #12=COMPOSITE_CURVE('',(#11),.F.);\n\
         #13=TRIMMED_CURVE('',#12,(PARAMETER_VALUE(0.25)),(PARAMETER_VALUE(0.75)),.T.,.PARAMETER.);\n\
         #14=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #15=VECTOR('',#4,{a});\n\
         #16=LINE('',#14,#15);\n\
         #17=TRIMMED_CURVE('',#16,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);\n\
         #18=TRIMMED_CURVE('',#6,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(2.5)),.T.,.PARAMETER.);\n\
         #19=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#17);\n\
         #20=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#18);\n\
         #21=COMPOSITE_CURVE('',(#19,#20),.F.);\n\
         #22=TRIMMED_CURVE('',#21,(PARAMETER_VALUE(1.4)),(PARAMETER_VALUE(3.1)),.T.,.PARAMETER.);\n\
         #23=GEOMETRIC_CURVE_SET('',(#10,#13,#22));\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    let (body, _) = cadio_exchange::step::parse_step_with_report(&step)
        .expect("trimmed composite hyperbola wire imports");
    assert_eq!(body.curves.len(), 3);

    // Forward [0.25, 0.75] on [0, 1] -> P(0.25) to P(0.75).
    let fwd = &body.curves[0];
    assert!(
        fwd.point_at(0.0).distance(p_at(0.25)) < 1e-10,
        "fwd start {:?} vs {:?}",
        fwd.point_at(0.0),
        p_at(0.25)
    );
    assert!(
        fwd.point_at(1.0).distance(p_at(0.75)) < 1e-10,
        "fwd end {:?} vs {:?}",
        fwd.point_at(1.0),
        p_at(0.75)
    );

    // Reversed segment [0.25, 0.75] on [0, 1] -> P(0.75) to P(0.25).
    let rev = &body.curves[1];
    assert!(
        rev.point_at(0.0).distance(p_at(0.75)) < 1e-10,
        "rev start {:?} vs {:?}",
        rev.point_at(0.0),
        p_at(0.75)
    );
    assert!(
        rev.point_at(1.0).distance(p_at(0.25)) < 1e-10,
        "rev end {:?} vs {:?}",
        rev.point_at(1.0),
        p_at(0.25)
    );

    // Multi-segment composite (LINE [0, 1] + subdivided HYPERBOLA [0, 2.5]), trimmed at [1.4, 3.1]
    // -> native hyperbola [0.4, 2.1].
    let multi = &body.curves[2];
    assert!(
        multi.point_at(0.0).distance(p_at(0.4)) < 1e-10,
        "multi start {:?} vs {:?}",
        multi.point_at(0.0),
        p_at(0.4)
    );
    assert!(
        multi.point_at(1.0).distance(p_at(2.1)) < 1e-10,
        "multi end {:?} vs {:?}",
        multi.point_at(1.0),
        p_at(2.1)
    );
}

#[test]
fn offset_surface_over_hyperbola_revolution_and_extrusion_infers_bounds_outside_unit_range() {
    use cadio_kernel::surface_eval::SurfaceEval;
    use cadio_model::{Point3, Vector3};

    let (a, b) = (2.0_f64, 3.0_f64);
    let (t0, t1) = (2.0_f64, 3.0_f64);
    let axis_dir = Vector3::new(1.0, 0.0, 0.0);

    // 1) OFFSET_SURFACE (both zero and non-zero distances!) over SURFACE_OF_REVOLUTION about X,
    //    with corners at angles pi/2 and 3*pi/2 so all vertices have Y = 0 and generator t in [2, 3].
    for off_dist in [0.0_f64, 1.25_f64] {
        let rev_off_pt = |t: f64, sign_z: f64| -> Point3 {
            let p = Point3::new(a * t.cosh(), b * t.sinh(), 0.0);
            let dp = Vector3::new(a * t.sinh(), b * t.cosh(), 0.0);
            let off = Vector3::new(p.x, p.y, p.z);
            let n = axis_dir
                .cross(off)
                .cross(dp)
                .normalized()
                .expect("unit rev normal");
            let q = p + n * off_dist;
            // Rotate (q.x, q.y, 0) around +X by pi/2 (+1) or 3*pi/2 (-1) -> (q.x, 0, sign_z * q.y).
            Point3::new(q.x, 0.0, sign_z * q.y)
        };
        let c0 = rev_off_pt(t0, 1.0);
        let c1 = rev_off_pt(t1, 1.0);
        let c2 = rev_off_pt(t1, -1.0);
        let c3 = rev_off_pt(t0, -1.0);
        let step = format!(
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('offset revolved hyperbola'),'2;1');\n\
             FILE_NAME('off_rev_hyp.step','',(''),(''),'','','');\n\
             FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
             #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
             #3=DIRECTION('',(0.,0.,1.));\n\
             #4=DIRECTION('',(1.,0.,0.));\n\
             #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
             #6=HYPERBOLA('',#5,{a},{b});\n\
             #7=AXIS1_PLACEMENT('',#2,#4);\n\
             #8=SURFACE_OF_REVOLUTION('',#6,#7);\n\
             #9=OFFSET_SURFACE('',#8,{off_dist},.F.);\n\
             #10=CARTESIAN_POINT('',({},{},{}));\n\
             #11=CARTESIAN_POINT('',({},{},{}));\n\
             #12=CARTESIAN_POINT('',({},{},{}));\n\
             #13=CARTESIAN_POINT('',({},{},{}));\n\
             #14=VERTEX_POINT('',#10);\n\
             #15=VERTEX_POINT('',#11);\n\
             #16=VERTEX_POINT('',#12);\n\
             #17=VERTEX_POINT('',#13);\n\
             #18=CARTESIAN_POINT('',({},0.,0.));\n\
             #19=CARTESIAN_POINT('',({},0.,0.));\n\
             #20=AXIS2_PLACEMENT_3D('',#18,#4,#3);\n\
             #21=AXIS2_PLACEMENT_3D('',#19,#4,#3);\n\
             #22=CIRCLE('',#20,{});\n\
             #23=CIRCLE('',#21,{});\n\
             #24=EDGE_CURVE('',#15,#16,#23,.T.);\n\
             #25=EDGE_CURVE('',#17,#14,#22,.T.);\n\
             #26=ORIENTED_EDGE('',*,*,#24,.T.);\n\
             #27=ORIENTED_EDGE('',*,*,#25,.T.);\n\
             #28=EDGE_LOOP('',(#26,#27));\n\
             #29=FACE_OUTER_BOUND('',#28,.T.);\n\
             #30=ADVANCED_FACE('',(#29),#9,.T.);\n\
             #31=OPEN_SHELL('',(#30));\n\
             #32=SHELL_BASED_SURFACE_MODEL('',(#31));\n\
             ENDSEC;\nEND-ISO-10303-21;\n",
            c0.x,
            c0.y,
            c0.z,
            c1.x,
            c1.y,
            c1.z,
            c2.x,
            c2.y,
            c2.z,
            c3.x,
            c3.y,
            c3.z,
            c0.x,
            c1.x,
            c0.z.abs(),
            c1.z.abs(),
        );
        let (body, _) = cadio_exchange::step::parse_step_with_report(&step)
            .expect("offset revolved hyperbola sheet imports");
        let surf = &body.surfaces[0];
        for corner in [c0, c1, c2, c3] {
            let cp = SurfaceEval::closest_point(surf, corner, None, 1e-6)
                .expect("corner projects onto offset revolved hyperbola");
            assert!(
                cp.point.distance(corner) < 1e-6,
                "offset({off_dist}) revolved hyperbola missed corner {corner:?}: dist={}",
                cp.point.distance(corner)
            );
        }
    }

    // 2) Chained OFFSET_SURFACE (d1 = 0.5, d2 = 1.0 -> total 1.5) over oblique
    //    SURFACE_OF_LINEAR_EXTRUSION with generator t in [2, 3].
    let dir = Vector3::new(0.4, -0.3, 1.0).normalized().expect("unit dir");
    let total_d = 1.5_f64;
    let s = 8.0_f64;
    let ext_off_pt = |t: f64, along: f64| -> Point3 {
        let p = Point3::new(a * t.cosh(), b * t.sinh(), 0.0);
        let dp = Vector3::new(a * t.sinh(), b * t.cosh(), 0.0);
        let n = dp.cross(dir).normalized().expect("unit ext normal");
        p + n * total_d + dir * along
    };
    let e0 = ext_off_pt(t0, 0.0);
    let e1 = ext_off_pt(t1, 0.0);
    let e2 = ext_off_pt(t1, s);
    let e3 = ext_off_pt(t0, s);
    let ext_step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('offset extruded hyperbola'),'2;1');\n\
         FILE_NAME('off_ext_hyp.step','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         #2=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #3=DIRECTION('',(0.,0.,1.));\n\
         #4=DIRECTION('',(1.,0.,0.));\n\
         #5=AXIS2_PLACEMENT_3D('',#2,#3,#4);\n\
         #6=HYPERBOLA('',#5,{a},{b});\n\
         #7=DIRECTION('',({},{},{}));\n\
         #8=VECTOR('',#7,1.);\n\
         #9=SURFACE_OF_LINEAR_EXTRUSION('',#6,#8);\n\
         #10=OFFSET_SURFACE('',#9,0.5,.F.);\n\
         #11=OFFSET_SURFACE('',#10,1.0,.F.);\n\
         #12=CARTESIAN_POINT('',({},{},{}));\n\
         #13=CARTESIAN_POINT('',({},{},{}));\n\
         #14=CARTESIAN_POINT('',({},{},{}));\n\
         #15=CARTESIAN_POINT('',({},{},{}));\n\
         #16=VERTEX_POINT('',#12);\n\
         #17=VERTEX_POINT('',#13);\n\
         #18=VERTEX_POINT('',#14);\n\
         #19=VERTEX_POINT('',#15);\n\
         #20=LINE('',#13,#8);\n\
         #21=LINE('',#12,#8);\n\
         #22=EDGE_CURVE('',#17,#18,#20,.T.);\n\
         #23=EDGE_CURVE('',#19,#16,#21,.F.);\n\
         #24=ORIENTED_EDGE('',*,*,#22,.T.);\n\
         #25=ORIENTED_EDGE('',*,*,#23,.T.);\n\
         #26=EDGE_LOOP('',(#24,#25));\n\
         #27=FACE_OUTER_BOUND('',#26,.T.);\n\
         #28=ADVANCED_FACE('',(#27),#11,.T.);\n\
         #29=OPEN_SHELL('',(#28));\n\
         #30=SHELL_BASED_SURFACE_MODEL('',(#29));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        dir.x, dir.y, dir.z, e0.x, e0.y, e0.z, e1.x, e1.y, e1.z, e2.x, e2.y, e2.z, e3.x, e3.y, e3.z
    );
    let (ext_body, _) = cadio_exchange::step::parse_step_with_report(&ext_step)
        .expect("chained offset extruded hyperbola sheet imports");
    let ext_surf = &ext_body.surfaces[0];
    for corner in [e0, e1, e2, e3] {
        let cp = SurfaceEval::closest_point(ext_surf, corner, None, 1e-6)
            .expect("corner projects onto chained offset extruded hyperbola");
        assert!(
            cp.point.distance(corner) < 1e-6,
            "offset extruded hyperbola missed corner {corner:?}: dist={}",
            cp.point.distance(corner)
        );
    }
}

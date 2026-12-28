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
    let path = scratch("hyperbola.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('a hyperbola'),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=APPLICATION_CONTEXT('automotive design');\n\
         #2=MECHANICAL_CONTEXT('',#1,'mechanical');\n\
         #3=SI_UNIT(.MILLI.,.METRE.);\n\
         #4=HYPERBOLA('',#1,2.0,3.0);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("written");

    let error = cadio_exchange::read_step(&path).expect_err("a hyperbola is not in the subset");
    assert_eq!(
        error.to_string(),
        "the entity `HYPERBOLA` is not one this subset reads"
    );
    assert_eq!(
        error,
        cadio_exchange::StepError::Unknown {
            entity: "HYPERBOLA".to_owned()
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
    let with_hyperbola = raw
        .replace(edge, &edge.replace(&format!("#{curve},"), "#9904,"))
        .replacen(
            "ENDSEC;",
            "#9900=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #9901=DIRECTION('',(0.,0.,1.));\n\
         #9902=DIRECTION('',(1.,0.,0.));\n\
         #9903=AXIS2_PLACEMENT_3D('',#9900,#9901,#9902);\n\
         #9904=HYPERBOLA('',#9903,2.0,1.0);\n\
         ENDSEC;",
            1,
        );
    let tmp_bad = scratch("ap214_unknown_geom.step");
    std::fs::write(&tmp_bad, &with_hyperbola).expect("write");
    match cadio_exchange::step::read_step_with_report(&tmp_bad) {
        Err(cadio_exchange::StepError::Unknown { entity }) => assert_eq!(entity, "HYPERBOLA"),
        other => panic!("expected StepError::Unknown(HYPERBOLA), got {other:?}"),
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

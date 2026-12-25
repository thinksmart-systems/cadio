//! A cylinder cutting a plate at an angle: the hole's rim is an ellipse.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;

use cadio_kernel::capability::Limit;
use cadio_kernel::{cut, extrude, extrude_on, mass, validate};
use cadio_model::{Plane, Point3, Profile, Tolerance, Vector3};

fn plate() -> cadio_model::Body {
    extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

/// A cylinder whose axis is at 45° to the plate's caps, long enough to pass right through.
fn slanted_tool() -> cadio_model::Body {
    tool_at(45., 0., 10.)
}

fn tool_at(tilt: f64, x: f64, reach: f64) -> cadio_model::Body {
    let (dx, dz) = tilt.to_radians().sin_cos();
    let axis = Vector3::new(dx, 0.0, dz);
    let plane = Plane::new(Point3::new(x, 0.0, 0.0), axis, Vector3::new(0.0, 1.0, 0.0));
    extrude_on(
        &Profile::circle(2.0),
        plane,
        Limit::offset(reach),
        Limit::offset(reach),
        Tolerance::default(),
    )
    .expect("a slanted cylinder")
}

#[test]
fn a_slanted_cylinder_through_a_plate_removes_its_own_volume() {
    let plate = plate();
    let tool = slanted_tool();
    let holed = cut(&plate, &tool).expect("the cut is in the closure");

    // The axis crosses the 4 mm plate over 4 / cos 45° = 4·√2 of its own length, so the hole's
    // volume is π r² times that; the rims are ellipses with semi-axes 2 and 2√2.
    let length = 4.0 * std::f64::consts::SQRT_2;
    let volume = 20.0 * 20.0 * 4.0 - PI * 4.0 * length;
    // Two elliptical rims are removed (π·a·b each, with a = 2√2 and b = 2) and the wall is
    // added: 2π r L.
    let rim = PI * (2.0 * std::f64::consts::SQRT_2) * 2.0;
    let wall = 2.0 * PI * 2.0 * length;
    let area = 2.0 * 400.0 + 4.0 * 20.0 * 4.0 - 2.0 * rim + wall;
    let placed = holed
        .rotated_about(cadio_model::Axis::Y, 31.)
        .translated([7., -4., 11.]);
    for body in [&holed, &placed] {
        let measured = mass::volume(body);
        assert!(
            (measured - volume).abs() <= 1e-6,
            "the volume is {measured} against {volume}"
        );
        let measured_area = mass::area(body);
        assert!(
            (measured_area - area).abs() <= 1e-6,
            "the area is {measured_area} against {area}"
        );
    }
    validate::validate(&holed).expect("a closed solid");
}

#[test]
fn the_rims_are_ellipses_with_the_axis_as_their_major_direction() {
    let holed = cut(&plate(), &slanted_tool()).expect("the cut is in the closure");
    let ellipses: Vec<&cadio_model::CurveDef> = holed
        .curves
        .iter()
        .filter(|curve| matches!(curve, cadio_model::CurveDef::Ellipse { .. }))
        .collect();
    assert_eq!(ellipses.len(), 2, "one rim per cap");
    for curve in ellipses {
        let cadio_model::CurveDef::Ellipse { major, minor, .. } = *curve else {
            unreachable!()
        };
        assert!(
            (minor - 2.0).abs() <= 1e-9,
            "the minor axis is the radius: {minor}"
        );
        let expected = 2.0 * std::f64::consts::SQRT_2;
        assert!(
            (major - expected).abs() <= 1e-9,
            "the major axis is r/sin 45°: {major} against {expected}"
        );
    }
}

#[test]
fn a_slanted_blind_tool_cuts_a_validated_pocket_with_exact_volume() {
    // 1. The centre of the inclined 45° end sits on the top cap z = 2: half of the tool end
    //    stops inside the plate, clipping a wedge of volume (2/3) r^3 = 16/3 from the full bore.
    let axis = Vector3::new(1.0, 0.0, 1.0).normalized().expect("an axis");
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        axis,
        Vector3::new(0.0, 1.0, 0.0),
    );
    let reach = 2.0 * std::f64::consts::SQRT_2;
    let tool = extrude_on(
        &Profile::circle(2.0),
        plane,
        Limit::offset(10.0),
        Limit::offset(reach),
        Tolerance::default(),
    )
    .expect("a slanted cylinder");
    let clipped = cut(&plate(), &tool).expect("partially penetrating oblique cut succeeds");
    validate::validate(&clipped).expect("clipped oblique bore is a closed solid");
    assert!(cadio_kernel::tessellate::is_closed(
        &cadio_kernel::tessellate::tessellate(&clipped, Tolerance::default()).expect("mesh")
    ));
    let expected_clipped = 1600.0 - (16.0 * PI * std::f64::consts::SQRT_2 - 16.0 / 3.0);
    assert!(
        (mass::volume(&clipped) - expected_clipped).abs() < 1e-6,
        "clipped oblique volume {} against {expected_clipped}",
        mass::volume(&clipped)
    );

    // 2. An oblique blind pocket whose inclined floor stays strictly inside the plate.
    let angle = 15_f64.to_radians();
    let (dx, dz) = angle.sin_cos();
    let strict_blind = extrude_on(
        &Profile::circle(2.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(dx, 0.0, dz),
            Vector3::new(0.0, 1.0, 0.0),
        ),
        Limit::offset(0.5),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("strict oblique blind cylinder");
    let pocket = cut(&plate(), &strict_blind).expect("strict oblique blind pocket succeeds");
    validate::validate(&pocket).expect("strict oblique blind pocket is valid");
    assert!(cadio_kernel::tessellate::is_closed(
        &cadio_kernel::tessellate::tessellate(&pocket, Tolerance::default()).expect("mesh")
    ));
    let expected_pocket = 1600.0 - 4.0 * PI * (0.5 + 2.0 / angle.cos());
    assert!(
        (mass::volume(&pocket) - expected_pocket).abs() < 1e-6,
        "strict oblique blind volume {} against {expected_pocket}",
        mass::volume(&pocket)
    );
}

#[test]
fn a_tilted_tool_clears_the_finite_plate_only_if_its_full_rim_fits() {
    let angle = 15_f64.to_radians();
    let limit = 10. - 2. * angle.tan() - 2. / angle.cos();
    let body = cut(&plate(), &tool_at(15., limit - 0.001, 8.)).expect("the bore clears the wall");
    let expected = 1600. - PI * 4. * 4. / angle.cos();
    assert!((mass::volume(&body) - expected).abs() < 1e-8);
    let almost_vertical =
        cut(&plate(), &tool_at(0.001, 2., 8.)).expect("a slight tilt also has two rims");
    assert!(
        (mass::volume(&almost_vertical) - (1600. - PI * 16. / 0.001_f64.to_radians().cos())).abs()
            < 1e-8
    );
    for (x, reach, reason) in [
        (limit, 8., "tangent"),
        (limit + 0.001, 8., "exit through a side wall"),
    ] {
        assert!(
            cut(&plate(), &tool_at(15., x, reach))
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
    }

    // A short 15° tool (reach = 2.2) whose inclined caps intersect both plate caps is accepted
    // and removes the exact clipped cylinder volume.
    let short = cut(&plate(), &tool_at(15., 0., 2.2)).expect("short tilted tool succeeds");
    validate::validate(&short).expect("short tilted cut validates");
    assert!(cadio_kernel::tessellate::is_closed(
        &cadio_kernel::tessellate::tessellate(&short, Tolerance::default()).expect("mesh")
    ));
    let (r, h, half_t) = (2.0_f64, 2.2_f64, 2.0_f64);
    let (sin_a, cos_a) = angle.sin_cos();
    let u_star = (half_t - h * cos_a) / sin_a;
    let f0 = |u: f64| 0.5 * (u * (r * r - u * u).max(0.0).sqrt() + r * r * (u / r).asin());
    let f1 = |u: f64| -(1.0 / 3.0) * (r * r - u * u).max(0.0).powf(1.5);
    let half_removed = 2.0 * h * (f0(u_star) - f0(-r))
        + (2.0 * half_t / cos_a) * (f0(r) - f0(u_star))
        - (2.0 * angle.tan()) * (f1(r) - f1(u_star));
    let expected_short = 1600.0 - 2.0 * half_removed;
    assert!(
        (mass::volume(&short) - expected_short).abs() < 1e-6,
        "short tilted cut volume {} against {expected_short}",
        mass::volume(&short)
    );
}

#[test]
fn a_plate_face_can_run_against_its_plane_as_in_a_step_import() {
    let mut target = plate();
    for face in &mut target.shells[0].faces {
        if let cadio_model::SurfaceDef::Plane { normal, .. } = &mut target.surfaces[face.surface.0]
        {
            *normal = *normal * -1.;
            face.sense = face.sense.flipped();
            for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
                coedge.pcurve = None;
            }
        }
    }
    cadio_kernel::pcurve::fill_pcurves(&mut target);
    validate::validate(&target).expect("a closed plate with equivalent reversed planes");
    let cut = cut(&target, &tool_at(15., 2., 8.)).unwrap();
    assert_eq!(cut.face_count(), 7);
    assert!((mass::volume(&cut) - (1600. - PI * 16. / 15_f64.to_radians().cos())).abs() < 1e-8);
}

#[test]
fn tilted_sections_bound_a_thin_wall_even_when_their_height_ranges_overlap() {
    let stock = extrude(
        &Profile::rectangle(20., 20.),
        Limit::offset(0.75),
        Limit::offset(0.75),
        Tolerance::default(),
    )
    .unwrap();
    let cutter = tool_at(60., 0., 10.).rotated_about(cadio_model::Axis::Z, 27.);
    let (bore, history) = cadio_kernel::boolean::cut_journalled(&stock, &cutter).unwrap();
    let fused = cadio_kernel::fuse::general_fuse(
        &stock,
        &cutter,
        cadio_kernel::BooleanOperation::Removal,
        Tolerance::for_scale(stock.extent().max(cutter.extent())),
    )
    .unwrap();
    assert_eq!(bore, fused.body);
    assert_eq!(history.changes(), fused.journal.changes());
    validate::validate(&bore).unwrap();
    assert_eq!(bore.face_count(), 7);
    let expected = 600. - PI * 4. * 3.;
    assert!((mass::volume(&bore) - expected).abs() < 1e-8);
}

#[test]
fn a_second_drill_preserves_the_first_bore_and_both_openings() {
    let first = cut(&plate(), &tool_at(0., -5., 8.)).unwrap();
    let second = cut(&first, &tool_at(15., 4., 8.)).unwrap();
    validate::validate(&second).unwrap();
    assert_eq!(second.face_count(), 8);
    let expected = 1600. - PI * 16. * (1. + 1. / 15_f64.to_radians().cos());
    assert!((mass::volume(&second) - expected).abs() < 1e-8);
}

#[test]
fn a_cut_needs_material_even_after_the_first_bore() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::fuse::general_fuse;
    let first = cut(&plate(), &tool_at(0., 0., 8.)).expect("first bore");
    let drill = extrude(
        &Profile::circle(1.),
        Limit::offset(5.),
        Limit::offset(5.),
        Tolerance::default(),
    )
    .expect("smaller drill");
    for x in [0., 11., 16.] {
        let tool = drill.translated([x, 0., 0.]);
        let error = cut(&first, &tool).expect_err("air, tangency and empty space remove nothing");
        assert!(error.to_string().contains("removes nothing"), "{error}");
        let difference = general_fuse(
            &first,
            &tool,
            BooleanOperation::Removal,
            Tolerance::default(),
        )
        .expect("a set difference can preserve the stock");
        assert!((mass::volume(&difference.body) - mass::volume(&first)).abs() < 1e-9);
    }
}

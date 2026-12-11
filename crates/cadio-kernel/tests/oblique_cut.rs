//! A cylinder cutting a plate at an angle: the hole's rim is an ellipse.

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
    let axis = Vector3::new(1.0, 0.0, 1.0).normalized().expect("an axis");
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        axis,
        Vector3::new(0.0, 1.0, 0.0),
    );
    extrude_on(
        &Profile::circle(2.0),
        plane,
        Limit::offset(10.0),
        Limit::offset(10.0),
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
    let measured = mass::volume(&holed);
    assert!(
        (measured - volume).abs() <= 1e-6,
        "the volume is {measured} against {volume}"
    );
    let measured_area = mass::area(&holed);
    assert!(
        (measured_area - area).abs() <= 1e-6,
        "the area is {measured_area} against {area}"
    );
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
fn a_slanted_tool_whose_end_lies_in_a_cap_plane_is_refused_by_name() {
    // The tool's upper end is exactly at z = 2, the plate's top cap: a coincident face, which
    // this closure refuses rather than deciding which side the material is on.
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
    match cut(&plate(), &tool) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("coincident"), "{reason}");
        }
        other => panic!("expected the coincident-end refusal, got {other:?}"),
    }
}

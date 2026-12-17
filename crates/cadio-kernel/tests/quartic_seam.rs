//! The quartic: two equal-radius cylinders whose axes are perpendicular. It is the seam between
//! the two walls of a rounded corner, and each of its points is solved rather than searched, so
//! the only error is where a sample sits along the curve.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::intersect::{IntersectError, surface_intersection};
use cadio_model::{Point3, SurfaceDef, Vector3};

const CHECK: f64 = 1e-9;

fn off_cylinder(surface: &SurfaceDef, point: Point3) -> f64 {
    match *surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let offset = point - origin;
            let radial = offset - axis * offset.dot(axis);
            (radial.length() - radius).abs()
        }
        _ => panic!("not a cylinder"),
    }
}

fn assert_on_both(
    a: &SurfaceDef,
    b: &SurfaceDef,
    curves: &[cadio_kernel::intersect::IntersectionCurve],
) {
    assert!(!curves.is_empty(), "the seam exists");
    for curve in curves {
        assert!(curve.points.len() >= 2, "a curve has points");
        for point in &curve.points {
            assert!(point.x.is_finite() && point.y.is_finite() && point.z.is_finite());
            assert!(
                off_cylinder(a, *point) <= CHECK,
                "{point:?} is off the first cylinder by {}",
                off_cylinder(a, *point)
            );
            assert!(
                off_cylinder(b, *point) <= CHECK,
                "{point:?} is off the second cylinder by {}",
                off_cylinder(b, *point)
            );
        }
    }
}

fn cylinder(origin: Point3, axis: Vector3, radius: f64) -> SurfaceDef {
    SurfaceDef::cylinder(origin, axis, radius)
}

#[test]
fn two_equal_cylinders_whose_axes_meet_share_two_ellipses() {
    let radius = 2.0;
    let first = cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let second = cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        radius,
    );
    let curves = surface_intersection(&first, &second, 1e-9).expect("a seam");
    println!(
        "MEETING {} curves of {:?} points",
        curves.len(),
        curves
            .iter()
            .map(|curve| curve.points.len())
            .collect::<Vec<_>>()
    );
    assert_eq!(curves.len(), 2, "the closed quartic splits into two loops");
    assert!(curves.iter().all(|curve| curve.closed), "both loops close");
    assert_on_both(&first, &second, &curves);
}

#[test]
fn two_equal_cylinders_whose_axes_are_skew_share_a_sampled_quartic() {
    // The corner's own case: the two fillet axes are parallel to perpendicular edges and do not
    // meet. One unit apart, radius two, so they overlap and the seam exists.
    let radius = 2.0;
    let first = cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let second = cylinder(
        Point3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        radius,
    );
    let curves = surface_intersection(&first, &second, 1e-9).expect("a seam");
    println!("SKEW {} curves", curves.len());
    assert_on_both(&first, &second, &curves);
}

#[test]
fn cylinders_that_cannot_reach_each_other_have_no_seam() {
    let first = cylinder(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0), 1.0);
    let second = cylinder(Point3::new(0.0, 5.0, 0.0), Vector3::new(1.0, 0.0, 0.0), 1.0);
    let curves = surface_intersection(&first, &second, 1e-9).expect("an answer");
    assert!(curves.is_empty(), "five apart, radius one each: nothing");
}

#[test]
fn non_perpendicular_axes_are_refused_by_name() {
    let first = cylinder(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0), 2.0);
    let tilted = Vector3::new(1.0, 0.0, 1.0)
        .normalized()
        .expect("a direction");
    let second = cylinder(Point3::new(0.0, 1.0, 0.0), tilted, 2.0);
    match surface_intersection(&first, &second, 1e-9) {
        Err(IntersectError::UnsupportedPair(message)) => {
            assert!(
                message.contains("perpendicular"),
                "the refusal says what is missing: {message}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

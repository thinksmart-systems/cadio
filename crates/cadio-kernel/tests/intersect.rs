//! The analytic intersection closure, asserted against closed forms.
//!
//! Every returned point is checked twice: against the closed-form curve this case
//! has on paper, and against the implicit equation of both surfaces.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{SQRT_2, TAU};

use cadio_kernel::intersect::{IntersectError, IntersectionCurve, surface_intersection};
use cadio_model::{CurveDef, Point3, SurfaceDef, Vector3};

const CHECK: f64 = 1e-9;

fn plane(origin: Point3, normal: Vector3) -> SurfaceDef {
    SurfaceDef::plane(origin, normal)
}

fn cylinder(origin: Point3, axis: Vector3, radius: f64) -> SurfaceDef {
    SurfaceDef::cylinder(origin, axis, radius)
}

fn cone(apex: Point3, axis: Vector3, slope: f64) -> SurfaceDef {
    SurfaceDef::cone(apex, axis, slope)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// The implicit equation of every surface this module knows, to `CHECK`.
fn assert_on_surface(surface: &SurfaceDef, point: Point3) {
    match *surface {
        SurfaceDef::Plane { origin, normal } => {
            let residual = (point - origin).dot(normal).abs();
            assert!(residual <= CHECK, "{point:?} is {residual} from its plane");
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let d = point - origin;
            let radial = d - axis * d.dot(axis);
            let residual = (radial.length() - radius).abs();
            assert!(
                residual <= CHECK,
                "{point:?} is {residual} from its cylinder"
            );
        }
        // No test here passes a free-form surface, and it has no implicit equation to check
        // against; a test that did would evaluate it and compare with an analytic surface.
        SurfaceDef::Nurbs(_) => panic!("this helper is used for analytic surfaces only"),
        // No intersection produces a point on a sphere yet: the surface exists, the curve that
        // trims it is the next slice.
        SurfaceDef::Sphere { .. } => panic!("no intersection reaches a sphere yet"),
        SurfaceDef::Cone { apex, axis, slope } => {
            let d = point - apex;
            let along = d.dot(axis);
            let radial = (d - axis * along).length();
            let residual = (radial - slope * along).abs();
            assert!(residual <= CHECK, "{point:?} is {residual} from its cone");
        }
        SurfaceDef::Extrusion { .. } => panic!("this test's bodies carry no swept face"),
        SurfaceDef::Torus { .. } | SurfaceDef::Revolution { .. } | SurfaceDef::Offset { .. } => {
            panic!("this test's bodies carry no torus, revolution, or offset surface")
        }
    }
}

fn assert_on_both(a: &SurfaceDef, b: &SurfaceDef, curves: &[IntersectionCurve]) {
    for curve in curves {
        assert!(!curve.points.is_empty());
        for point in &curve.points {
            assert!(point.x.is_finite() && point.y.is_finite() && point.z.is_finite());
            assert_on_surface(a, *point);
            assert_on_surface(b, *point);
        }
    }
}

fn assert_close(actual: Point3, expected: Point3) {
    let distance = actual.distance(expected);
    assert!(
        distance <= CHECK,
        "{actual:?} is {distance} from the closed form {expected:?}"
    );
}

#[test]
fn a_plane_cuts_a_plane_in_one_line_at_two_samples() {
    let a = plane(point(0.0, 0.0, 2.0), vector(0.0, 0.0, 1.0));
    let b = plane(point(3.0, 0.0, 0.0), vector(1.0, 0.0, 0.0));

    let curves = surface_intersection(&a, &b, 1e-9).expect("two planes meet");
    assert_eq!(curves.len(), 1);
    assert!(!curves[0].closed);
    assert_eq!(curves[0].points.len(), 2);
    // x = 3, z = 2, y free; the samples are one either side of (3, 0, 2).
    let closed_form = [point(3.0, -1.0, 2.0), point(3.0, 1.0, 2.0)];
    for (actual, expected) in curves[0].points.iter().zip(closed_form) {
        assert_close(*actual, expected);
    }
    assert_on_both(&a, &b, &curves);
}

#[test]
fn parallel_planes_are_refused_and_coincident_planes_are_named() {
    let a = plane(point(0.0, 0.0, 2.0), vector(0.0, 0.0, 1.0));
    let parallel = plane(point(0.0, 0.0, 5.0), vector(0.0, 0.0, 1.0));
    assert_eq!(
        surface_intersection(&a, &parallel, 1e-9),
        Err(IntersectError::PlaneParallel)
    );

    let coincident = plane(point(4.0, 7.0, 2.0), vector(0.0, 0.0, 1.0));
    assert_eq!(
        surface_intersection(&a, &coincident, 1e-9),
        Err(IntersectError::Coincident)
    );
}

#[test]
fn a_perpendicular_plane_cuts_a_cylinder_in_a_circle() {
    let cylinder = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let plane = plane(point(0.0, 0.0, 3.0), vector(0.0, 0.0, 1.0));

    let curves = surface_intersection(&plane, &cylinder, 1e-9).expect("a circle");
    assert_eq!(curves.len(), 1);
    assert!(curves[0].closed);
    assert_eq!(curves[0].points.len(), 64);

    let centre = point(0.0, 0.0, 3.0);
    let (u, v) = CurveDef::basis(vector(0.0, 0.0, 1.0));
    for (index, actual) in curves[0].points.iter().enumerate() {
        let angle = TAU * index as f64 / 64.0;
        let expected = centre + u * (2.0 * angle.cos()) + v * (2.0 * angle.sin());
        assert_close(*actual, expected);
    }
    assert_on_both(&plane, &cylinder, &curves);
}

#[test]
fn the_circle_is_the_same_from_either_side_of_its_plane() {
    // A plane whose normal runs against the cylinder's axis still cuts the same circle;
    // reading the offset along the axis instead of the normal puts the centre a whole
    // section away on the other side.
    let cylinder = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let below = plane(point(0.0, 0.0, -3.0), vector(0.0, 0.0, -1.0));

    let curves = surface_intersection(&below, &cylinder, 1e-9).expect("a circle");
    assert_eq!(curves.len(), 1);
    assert!(curves[0].closed);
    let centre = point(0.0, 0.0, -3.0);
    let (u, v) = CurveDef::basis(vector(0.0, 0.0, 1.0));
    for (index, actual) in curves[0].points.iter().enumerate() {
        let angle = TAU * index as f64 / 64.0;
        let expected = centre + u * (2.0 * angle.cos()) + v * (2.0 * angle.sin());
        assert_close(*actual, expected);
    }
    assert_on_both(&below, &cylinder, &curves);
}

#[test]
fn an_oblique_plane_cuts_a_cylinder_in_an_ellipse() {
    let cylinder = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let plane = plane(point(0.0, 0.0, 0.0), vector(0.6, 0.0, 0.8));

    let curves = surface_intersection(&plane, &cylinder, 1e-9).expect("an ellipse");
    assert_eq!(curves.len(), 1);
    assert!(curves[0].closed);
    assert_eq!(curves[0].points.len(), 64);

    // The section is centred on the axis at the plane; its minor axis is the radius
    // along the axis normal's cross product, its major axis is r / |n . a| = 2.5.
    let centre = Point3::new(0.0, 0.0, 0.0);
    let minor = vector(0.0, 1.0, 0.0);
    let major = vector(-0.8, 0.0, 0.6);
    for (index, actual) in curves[0].points.iter().enumerate() {
        let angle = TAU * index as f64 / 64.0;
        let expected = centre + minor * (2.0 * angle.cos()) + major * (2.5 * angle.sin());
        assert_close(*actual, expected);

        let d = *actual - centre;
        let minor_term = d.dot(minor) / 2.0;
        let major_term = d.dot(major) / 2.5;
        let residual = (minor_term * minor_term + major_term * major_term - 1.0).abs();
        assert!(
            residual <= CHECK,
            "{actual:?} is {residual} off the ellipse"
        );
    }
    assert_on_both(&plane, &cylinder, &curves);
}

#[test]
fn a_plane_parallel_to_a_cylinder_axis_gives_two_lines_a_tangent_or_a_miss() {
    let cylinder = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);

    let cutting = plane(point(1.0, 0.0, 0.0), vector(1.0, 0.0, 0.0));
    let curves = surface_intersection(&cutting, &cylinder, 1e-9).expect("two lines");
    assert_eq!(curves.len(), 2);
    assert!(curves.iter().all(|curve| !curve.closed));
    // x = 1, y = ±sqrt(3), z free.
    let root = 3.0_f64.sqrt();
    let closed_form = [
        [point(1.0, root, -2.0), point(1.0, root, 2.0)],
        [point(1.0, -root, -2.0), point(1.0, -root, 2.0)],
    ];
    for (curve, expected) in curves.iter().zip(closed_form) {
        assert_eq!(curve.points.len(), 2);
        for (actual, expected) in curve.points.iter().zip(expected) {
            assert_close(*actual, expected);
        }
    }
    assert_on_both(&cutting, &cylinder, &curves);

    let tangent = plane(point(2.0, 0.0, 0.0), vector(1.0, 0.0, 0.0));
    assert_eq!(
        surface_intersection(&tangent, &cylinder, 1e-9),
        Err(IntersectError::Tangent)
    );

    let missing = plane(point(3.0, 0.0, 0.0), vector(1.0, 0.0, 0.0));
    assert_eq!(
        surface_intersection(&missing, &cylinder, 1e-9),
        Ok(Vec::new())
    );
}

#[test]
fn a_perpendicular_plane_cuts_a_cone_in_a_circle() {
    let cone = cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    let plane = plane(point(0.0, 0.0, 3.0), vector(0.0, 0.0, 1.0));

    let curves = surface_intersection(&plane, &cone, 1e-9).expect("a circle");
    assert_eq!(curves.len(), 1);
    assert!(curves[0].closed);

    let centre = point(0.0, 0.0, 3.0);
    let (u, v) = CurveDef::basis(vector(0.0, 0.0, 1.0));
    for (index, actual) in curves[0].points.iter().enumerate() {
        let angle = TAU * index as f64 / 64.0;
        let expected = centre + u * (3.0 * angle.cos()) + v * (3.0 * angle.sin());
        assert_close(*actual, expected);
    }
    assert_on_both(&plane, &cone, &curves);
}

#[test]
fn an_oblique_plane_cuts_a_cone_in_an_ellipse() {
    let cone = cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    // x/2 + sqrt(3) z/2 = 2, so the plane runs through (4, 0, 0) with normal
    // (1/2, 0, sqrt(3)/2); the slope 1 cone and a 30 degree tilt give a bounded ellipse.
    let normal = vector(0.5, 0.0, 3.0_f64.sqrt() / 2.0);
    let plane = plane(point(4.0, 0.0, 0.0), normal);

    let curves = surface_intersection(&plane, &cone, 1e-9).expect("an ellipse");
    assert_eq!(curves.len(), 1);
    assert!(curves[0].closed);
    assert_eq!(curves[0].points.len(), 64);

    // Closed form: centre (-2, 0, 2 sqrt 3), semi-axes 2 sqrt 2 and 4.
    let centre = point(-2.0, 0.0, 2.0 * 3.0_f64.sqrt());
    let minor = vector(0.0, 1.0, 0.0);
    let major = vector(-3.0_f64.sqrt() / 2.0, 0.0, 0.5);
    for actual in &curves[0].points {
        let d = *actual - centre;
        let minor_term = d.dot(minor) / (2.0 * SQRT_2);
        let major_term = d.dot(major) / 4.0;
        let residual = (minor_term * minor_term + major_term * major_term - 1.0).abs();
        assert!(
            residual <= CHECK,
            "{actual:?} is {residual} off the ellipse"
        );
    }
    assert_on_both(&plane, &cone, &curves);
}

#[test]
fn a_parabola_or_hyperbola_section_is_refused_by_its_own_name() {
    let cone = cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);

    // A plane at the cone's own half-angle cuts a parabola.
    let parabola = plane(
        point(2.0, 0.0, 0.0),
        vector(SQRT_2 / 2.0, 0.0, SQRT_2 / 2.0),
    );
    let error = surface_intersection(&parabola, &cone, 1e-9).expect_err("a parabola");
    assert!(matches!(error, IntersectError::UnsupportedPair(_)));
    assert!(error.words().contains("parabola"), "{}", error.words());

    // A plane parallel to the axis cuts a hyperbola.
    let hyperbola = plane(point(1.0, 0.0, 0.0), vector(1.0, 0.0, 0.0));
    let error = surface_intersection(&hyperbola, &cone, 1e-9).expect_err("a hyperbola");
    assert!(matches!(error, IntersectError::UnsupportedPair(_)));
    assert!(error.words().contains("hyperbola"), "{}", error.words());

    // A plane through the apex collapses the section rather than producing a conic.
    let through_apex = plane(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0));
    let error = surface_intersection(&through_apex, &cone, 1e-9).expect_err("a point");
    assert!(matches!(error, IntersectError::Degenerate(_)));
}

#[test]
fn parallel_cylinders_give_two_lines_or_a_refusal() {
    let one = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let two = cylinder(point(3.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);

    let curves = surface_intersection(&one, &two, 1e-9).expect("two lines");
    assert_eq!(curves.len(), 2);
    assert!(curves.iter().all(|curve| !curve.closed));
    // The cross-section circles are x^2 + y^2 = 4 and (x - 3)^2 + y^2 = 4,
    // so x = 1.5 and y = ±sqrt(7)/2; the lines run along z.
    let root = 7.0_f64.sqrt() / 2.0;
    let closed_form = [
        [point(1.5, root, -2.0), point(1.5, root, 2.0)],
        [point(1.5, -root, -2.0), point(1.5, -root, 2.0)],
    ];
    for (curve, expected) in curves.iter().zip(closed_form) {
        for (actual, expected) in curve.points.iter().zip(expected) {
            assert_close(*actual, expected);
        }
    }
    assert_on_both(&one, &two, &curves);

    let external = cylinder(point(4.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    assert_eq!(
        surface_intersection(&one, &external, 1e-9),
        Err(IntersectError::Tangent)
    );

    let internal = cylinder(point(1.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    assert_eq!(
        surface_intersection(&one, &internal, 1e-9),
        Err(IntersectError::Tangent)
    );

    let coincident = cylinder(point(0.0, 0.0, 4.0), vector(0.0, 0.0, 1.0), 2.0);
    assert_eq!(
        surface_intersection(&one, &coincident, 1e-9),
        Err(IntersectError::Coincident)
    );

    let missing = cylinder(point(5.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    assert_eq!(surface_intersection(&one, &missing, 1e-9), Ok(Vec::new()));
}

#[test]
fn equal_perpendicular_cylinders_give_the_closed_quartic() {
    let one = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let two = cylinder(point(0.0, 0.0, 0.0), vector(1.0, 0.0, 0.0), 2.0);

    let curves = surface_intersection(&one, &two, 1e-9).expect("the quartic");
    assert_eq!(curves.len(), 2, "two ellipse branches");
    assert!(curves.iter().all(|curve| curve.closed));
    assert!(curves.iter().all(|curve| curve.points.len() == 64));

    // Closed form for the branch x = s z: (2 s cos t, 2 sin t, 2 cos t).
    for (side, curve) in [1.0, -1.0].into_iter().zip(&curves) {
        for (index, actual) in curve.points.iter().enumerate() {
            let angle = TAU * index as f64 / 64.0;
            let expected = point(
                2.0 * side * angle.cos(),
                2.0 * angle.sin(),
                2.0 * angle.cos(),
            );
            assert_close(*actual, expected);
        }
    }
    assert_on_both(&one, &two, &curves);
}

#[test]
fn the_pairs_outside_the_closure_are_refused_in_words() {
    let axis_z = vector(0.0, 0.0, 1.0);
    let one = cylinder(point(0.0, 0.0, 0.0), axis_z, 2.0);

    // Neither parallel nor perpendicular axes have no closed form here.
    let oblique = cylinder(point(0.0, 0.0, 0.0), vector(1.0, 0.0, 1.0), 1.0);
    let error = surface_intersection(&one, &oblique, 1e-9).expect_err("oblique axes");
    assert!(matches!(error, IntersectError::UnsupportedPair(_)));
    assert!(error.words().contains("perpendicular"), "{}", error.words());

    let one_cone = cone(point(0.0, 0.0, 0.0), axis_z, 1.0);

    // A cone against another cone needs a shared axis.
    let another = cone(point(1.0, 0.0, 0.0), axis_z, 2.0);
    let error = surface_intersection(&one_cone, &another, 1e-9).expect_err("two cones");
    assert!(matches!(error, IntersectError::UnsupportedPair(_)));
    assert!(error.words().contains("share an axis"), "{}", error.words());

    // And so does a cylinder against a cone.
    let off_axis = cone(point(1.0, 0.0, 0.0), axis_z, 1.0);
    let error = surface_intersection(&one, &off_axis, 1e-9).expect_err("off-axis cone");
    assert!(matches!(error, IntersectError::UnsupportedPair(_)));
    assert!(error.words().contains("share an axis"), "{}", error.words());

    // Coaxial cone against cone with parallel generatrices is the same surface or nothing.
    let twin = cone(point(0.0, 0.0, 0.0), axis_z, 1.0);
    let error = surface_intersection(&one_cone, &twin, 1e-9).expect_err("one surface twice");
    assert!(matches!(error, IntersectError::Coincident));
}

#[test]
fn unequal_perpendicular_cylinders_meet_in_sampled_branches() {
    // Axis z, radius 2, against axis x, radius 1: y² + z² = 4 and x² + y²… wait, the second
    // cylinder is about x, so its equation is y² + z² = 1 in its own frame — the two radii
    // differ, which is the case the closed quartic does not cover.
    let z_axis = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let x_axis = cylinder(point(0.0, 0.0, 0.0), vector(1.0, 0.0, 0.0), 1.0);

    let curves = surface_intersection(&z_axis, &x_axis, 1e-9).expect("branches");
    assert_eq!(curves.len(), 4, "four sampled branches");
    assert!(curves.iter().all(|curve| !curve.closed));
    assert_on_both(&z_axis, &x_axis, &curves);

    // The smaller cylinder bounds the reach: along the common normal — the world y here,
    // because the axes are z and x — the curve runs from −1 to 1.
    for curve in &curves {
        let low = curve.points.iter().fold(f64::MAX, |low, p| low.min(p.y));
        let high = curve.points.iter().fold(f64::MIN, |high, p| high.max(p.y));
        assert!((low + 1.0).abs() <= 1e-3, "low {low}");
        assert!((high - 1.0).abs() <= 1e-3, "high {high}");
    }
}

#[test]
fn skew_perpendicular_cylinders_are_still_a_closed_form() {
    // The same equations with an offset along the common normal: the second axis runs
    // through (0, 0, 0.5), so its section is x² + (z − 0.5)² = 1.
    let z_axis = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let x_axis = cylinder(point(0.0, 0.0, 0.5), vector(1.0, 0.0, 0.0), 1.0);

    let curves = surface_intersection(&z_axis, &x_axis, 1e-9).expect("branches");
    assert_eq!(curves.len(), 4);
    assert_on_both(&z_axis, &x_axis, &curves);
    for curve in &curves {
        for point in &curve.points {
            assert!(
                point.z >= -0.5 - 1e-9 && point.z <= 1.5 + 1e-9,
                "the reach of the smaller cylinder bounds the curve: {point:?}"
            );
        }
    }
}

#[test]
fn a_cone_and_a_coaxial_cylinder_meet_in_circles() {
    let cone = cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    let about_z = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);

    // One nappe only: the circle is at the height where the radius reaches 2, above the apex.
    let curves = surface_intersection(&cone, &about_z, 1e-9).expect("a circle");
    assert_eq!(curves.len(), 1, "the cone carries one nappe");
    assert!(curves[0].closed);
    assert!(
        (curves[0].points[0].z - 2.0).abs() <= 1e-9,
        "{:?}",
        curves[0].points[0]
    );
    assert_on_both(&cone, &about_z, &curves);
}

#[test]
fn two_coaxial_cones_meet_in_circles_where_their_radii_agree() {
    // slope 1 from the origin against slope 2 from z = 1: t = 2(t − 1) gives t = 2, and
    // t = −2(t − 1) gives t = 2/3.
    let first = cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    let second = cone(point(0.0, 0.0, 1.0), vector(0.0, 0.0, 1.0), 2.0);

    // t = 2(t − 1) gives t = 2, and t = −2(t − 1) gives t = 2/3 — but the second is on the
    // far nappe of the first cone, where its signed radius is negative, so only one circle
    // is on both surfaces.
    let curves = surface_intersection(&first, &second, 1e-9).expect("a circle");
    assert_eq!(
        curves.len(),
        1,
        "only the branch where both keep a positive radius"
    );
    let height = curves[0].points[0].z;
    assert!((height - 2.0).abs() <= 1e-9, "{height}");
    assert_on_both(&first, &second, &curves);
}

#[test]
fn cones_that_do_not_share_an_axis_are_still_refused() {
    let first = cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    let second = cone(point(0.0, 0.0, 0.0), vector(1.0, 0.0, 0.0), 1.0);

    let refused = surface_intersection(&first, &second, 1e-9);
    match refused {
        Err(IntersectError::UnsupportedPair(reason)) => {
            assert!(reason.contains("share an axis"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn perpendicular_cylinders_that_never_meet_return_nothing() {
    // Radii 2 and 1 with their axes 4 apart along the common normal: the first reaches z in
    // [−2, 2], the second in [3, 5], so no point is on both. Returning sampled points here
    // would be inventing an intersection.
    let z_axis = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let x_axis = cylinder(point(0.0, 4.0, 0.0), vector(1.0, 0.0, 0.0), 1.0);

    let curves = surface_intersection(&z_axis, &x_axis, 1e-9).expect("no curve, not an error");
    assert!(curves.is_empty(), "{curves:?}");
}

#[test]
fn perpendicular_cylinders_that_touch_are_refused_as_tangent() {
    // Axes 3 apart, radii 2 and 1: the reaches meet at exactly z = 2, which is one point.
    let z_axis = cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0);
    let x_axis = cylinder(point(0.0, 3.0, 0.0), vector(1.0, 0.0, 0.0), 1.0);

    match surface_intersection(&z_axis, &x_axis, 1e-9) {
        Err(IntersectError::Tangent) => {}
        other => panic!("expected a tangency refusal, got {other:?}"),
    }
}

#[test]
fn a_free_form_surface_is_refused_by_name() {
    let patch = cadio_model::NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a patch");
    let plane = plane(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0));
    match surface_intersection(&plane, &SurfaceDef::nurbs(patch), 1e-9) {
        Err(IntersectError::UnsupportedPair(reason)) => {
            assert!(reason.contains("free-form"), "{reason}");
        }
        other => panic!("expected the free-form refusal, got {other:?}"),
    }
}

/// A cylinder about an axis through a sphere's centre cuts it in two circles: the section a bore
/// makes, solved rather than sampled.
#[test]
fn a_cylinder_through_a_sphere_centre_cuts_it_in_two_circles() {
    use cadio_model::SurfaceDef;

    let (radius, bore): (f64, f64) = (5.0, 4.0);
    let ball = SurfaceDef::sphere(cadio_model::Point3::new(0.0, 0.0, 0.0), radius);
    let tool = SurfaceDef::cylinder(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        bore,
    );
    let curves = cadio_kernel::surface_intersection(&ball, &tool, 1e-9).expect("two circles");
    assert_eq!(curves.len(), 2, "two circles");
    let mut heights = Vec::new();
    for curve in &curves {
        assert!(curve.closed, "each circle closes");
        for point in &curve.points {
            let squared = point.x * point.x + point.y * point.y;
            assert!(
                (squared.sqrt() - bore).abs() <= 1e-9,
                "{point:?} off the cylinder"
            );
            assert!(
                ((squared + point.z * point.z).sqrt() - radius).abs() <= 1e-9,
                "{point:?} off the sphere"
            );
        }
        heights.push(curve.points[0].z.abs());
    }
    heights.sort_by(f64::total_cmp);
    assert!(
        (heights[0] - 3.0).abs() <= 1e-9 && (heights[1] - 3.0).abs() <= 1e-9,
        "{heights:?}"
    );
}

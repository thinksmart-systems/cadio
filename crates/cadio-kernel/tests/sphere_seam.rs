//! Where a sphere meets a plane, and where two spheres meet: both are conics, and both are
//! checked point by point against the surfaces that produced them.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::intersect::surface_intersection;
use cadio_model::{Point3, SurfaceDef};

/// How close a sampled point has to be to the surface that produced it.
const CHECK: f64 = 1e-9;

fn on_sphere(surface: &SurfaceDef, point: Point3) -> f64 {
    match *surface {
        SurfaceDef::Sphere { centre, radius } => ((point - centre).length() - radius).abs(),
        _ => panic!("not a sphere"),
    }
}

fn on_plane(surface: &SurfaceDef, point: Point3) -> f64 {
    match *surface {
        SurfaceDef::Plane { origin, normal } => (point - origin).dot(normal).abs(),
        _ => panic!("not a plane"),
    }
}

#[test]
fn a_plane_cuts_a_sphere_in_a_circle_of_the_right_radius() {
    let sphere = SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), 5.0);
    let plane = SurfaceDef::plane(
        Point3::new(0.0, 0.0, 3.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
    );
    let curves = surface_intersection(&sphere, &plane, 1e-9).expect("an intersection");
    assert_eq!(curves.len(), 1, "one circle");
    let curve = &curves[0];
    assert!(curve.closed);
    assert_eq!(curve.points.len(), 64, "sampled like every other conic");
    // Every point lies on both, and all of them are four from the axis: sqrt(5² - 3²).
    for point in &curve.points {
        assert!(
            on_sphere(&sphere, *point) <= CHECK,
            "off the sphere: {point:?}"
        );
        assert!(
            on_plane(&plane, *point) <= CHECK,
            "off the plane: {point:?}"
        );
        let radial = (point.x * point.x + point.y * point.y).sqrt();
        assert!(
            (radial - 4.0).abs() <= 1e-9,
            "the circle has radius 4: {radial}"
        );
    }
}

#[test]
fn a_plane_clear_of_a_sphere_meets_it_nowhere() {
    let sphere = SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), 1.0);
    let plane = SurfaceDef::plane(
        Point3::new(0.0, 0.0, 2.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
    );
    let curves = surface_intersection(&sphere, &plane, 1e-9).expect("an intersection");
    assert!(
        curves.is_empty(),
        "a plane 2 away misses a sphere of radius 1"
    );
}

#[test]
fn a_plane_through_the_centre_is_a_great_circle() {
    let sphere = SurfaceDef::sphere(Point3::new(1.0, 2.0, 3.0), 4.0);
    let plane = SurfaceDef::plane(
        Point3::new(1.0, 2.0, 3.0),
        cadio_model::Vector3::new(0.0, 1.0, 0.0),
    );
    let curves = surface_intersection(&sphere, &plane, 1e-9).expect("an intersection");
    assert_eq!(curves.len(), 1);
    for point in &curves[0].points {
        assert!(on_sphere(&sphere, *point) <= CHECK);
        assert!(on_plane(&plane, *point) <= CHECK);
        let from_centre = (*point - Point3::new(1.0, 2.0, 3.0)).length();
        assert!(
            (from_centre - 4.0).abs() <= 1e-9,
            "a great circle: {from_centre}"
        );
    }
}

#[test]
fn two_equal_spheres_meet_in_a_circle_halfway_between_them() {
    // The case a rounded corner makes: two corner spheres of the same radius, one step apart.
    let radius = 2.0;
    let first = SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius);
    let second = SurfaceDef::sphere(Point3::new(2.0, 0.0, 0.0), radius);
    let curves = surface_intersection(&first, &second, 1e-9).expect("an intersection");
    assert_eq!(curves.len(), 1);
    let expected = (radius * radius - 1.0).sqrt();
    for point in &curves[0].points {
        assert!(on_sphere(&first, *point) <= CHECK);
        assert!(on_sphere(&second, *point) <= 1e-9);
        assert!(
            (point.x - 1.0).abs() <= 1e-9,
            "the plane between them: {}",
            point.x
        );
        let radial = (point.y * point.y + point.z * point.z).sqrt();
        assert!(
            (radial - expected).abs() <= 1e-9,
            "radius {radial} against {expected}"
        );
    }
}

#[test]
fn two_spheres_that_do_not_reach_each_other_meet_nowhere() {
    let first = SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), 1.0);
    let second = SurfaceDef::sphere(Point3::new(5.0, 0.0, 0.0), 1.0);
    assert!(
        surface_intersection(&first, &second, 1e-9)
            .expect("an intersection")
            .is_empty()
    );
}

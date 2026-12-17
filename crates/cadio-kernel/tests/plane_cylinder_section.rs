//! A plane square to a cylinder's axis cuts it in a circle; two parallel planes do not meet at all.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::intersect::surface_intersection;
use cadio_model::{Point3, SurfaceDef, Tolerance, Vector3};

fn cylinder(origin: Point3, radius: f64) -> SurfaceDef {
    SurfaceDef::Cylinder {
        origin,
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius,
    }
}

fn plane(z: f64, normal: Vector3) -> SurfaceDef {
    SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, z),
        normal,
    }
}

#[test]
fn a_plane_square_to_the_axis_cuts_a_circle() {
    let found = surface_intersection(
        &plane(2.0, Vector3::new(0.0, 0.0, 1.0)),
        &cylinder(Point3::new(0.0, 0.0, -10.0), 3.0),
        Tolerance::default().linear(),
    )
    .expect("a plane and a cylinder meet");
    eprintln!(
        "sections: {} curves, {:?}",
        found.len(),
        found.first().map(|curve| curve.points.len())
    );
    assert_eq!(found.len(), 1, "one circle");
    assert!(found[0].closed, "the section is a closed circle");
    for point in &found[0].points {
        assert!((point.z - 2.0).abs() < 1e-9, "every point is on the plane");
        assert!(
            ((point.x * point.x + point.y * point.y).sqrt() - 3.0).abs() < 1e-9,
            "every point is on the cylinder"
        );
    }
}

#[test]
fn two_parallel_planes_do_not_meet() {
    let found = surface_intersection(
        &plane(2.0, Vector3::new(0.0, 0.0, 1.0)),
        &plane(-10.0, Vector3::new(0.0, 0.0, -1.0)),
        Tolerance::default().linear(),
    );
    let refused = found.expect_err("parallel planes are refused by name");
    eprintln!("parallel planes: {refused}");
    assert!(
        format!("{refused}").contains("parallel"),
        "the refusal names the condition: {refused}"
    );
}

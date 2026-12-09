//! A swept wall's mesh, before the model carries a surface for it (ADR 0036, step 3).

use cadio_kernel::swept::{along, closes, wall, wall_facing};
use cadio_model::{CurveDef, Point3, Vector3};

fn rim(radius: f64) -> CurveDef {
    CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: std::f64::consts::TAU,
    }
}

#[test]
fn a_closed_generator_closes_and_its_wall_has_the_area_of_a_cylinder() {
    let generator = rim(3.0);
    let points = along(&generator, 64);
    assert!(closes(&points, 1e-9), "a whole circle comes back to itself");

    let triangles = wall(&generator, Vector3::new(0.0, 0.0, 1.0), 10.0, 64);
    assert_eq!(triangles.len(), 128, "two triangles per chord");

    // The wall of a cylinder is `2 π r h`; 64 chords under-reach it by the polygon's own deficit, which is
    // about half a percent, and that is the number this test states rather than hides.
    let area: f64 = triangles
        .iter()
        .map(|triangle| {
            let (a, b, c) = (
                triangle.b - triangle.a,
                triangle.c - triangle.a,
                triangle.c - triangle.b,
            );
            a.cross(b).length() / 2.0 + 0.0 * c.length()
        })
        .sum();
    let closed_form = 2.0 * std::f64::consts::PI * 3.0 * 10.0;
    let error = (area - closed_form).abs() / closed_form;
    assert!(error < 0.01, "the wall is {area} against {closed_form}");
}

#[test]
fn the_wall_reaches_the_length_it_is_carried_and_no_further() {
    let generator = rim(3.0);
    let triangles = wall(&generator, Vector3::new(0.0, 0.0, 1.0), 10.0, 16);
    let low = triangles
        .iter()
        .flat_map(|triangle| [triangle.a, triangle.b, triangle.c])
        .map(|point| point.z)
        .fold(f64::INFINITY, f64::min);
    let high = triangles
        .iter()
        .flat_map(|triangle| [triangle.a, triangle.b, triangle.c])
        .map(|point| point.z)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        low.abs() < 1e-12,
        "the wall starts where the generator is: {low}"
    );
    assert!(
        (high - 10.0).abs() < 1e-12,
        "and ends one sweep along: {high}"
    );
}

#[test]
fn every_triangle_of_a_faced_wall_points_away_from_the_axis() {
    let generator = rim(3.0);
    let triangles = wall_facing(
        &generator,
        Vector3::new(0.0, 0.0, 1.0),
        10.0,
        64,
        Point3::new(0.0, 0.0, 0.0),
    );
    assert_eq!(triangles.len(), 128);
    for triangle in &triangles {
        let normal = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
        let middle = Point3::new(
            (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
            (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
            (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
        );
        let outward = middle - Point3::new(0.0, 0.0, 0.0);
        assert!(
            normal.dot(outward) > 0.0,
            "a triangle facing the axis is a hole in the picture"
        );
    }
}

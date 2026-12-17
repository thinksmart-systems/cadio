//! Splitting a polygon by a plane: the one geometric primitive a body boolean is built on.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::csg::{Plane, Polygon, Side, split};
use cadio_model::{Point3, Vector3};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn square(size: f64) -> Polygon {
    Polygon {
        points: vec![
            point(0.0, 0.0, 0.0),
            point(size, 0.0, 0.0),
            point(size, size, 0.0),
            point(0.0, size, 0.0),
        ],
    }
}

fn plane(normal: Vector3, offset: f64) -> Plane {
    Plane {
        normal: normal.normalized().expect("a normal"),
        offset,
    }
}

fn polygon_area(polygon: &Polygon) -> f64 {
    // Signed shoelace in the polygon's own plane, not a fan of triangle magnitudes: a fan
    // counts a reflex polygon's outside twice.
    let Some(plane) = Plane::of(polygon) else {
        return 0.0;
    };
    let mut total = 0.0;
    for index in 1..polygon.points.len() - 1 {
        let a = polygon.points[index] - polygon.points[0];
        let b = polygon.points[index + 1] - polygon.points[0];
        total += a.cross(b).dot(plane.normal) * 0.5;
    }
    total.abs()
}

/// A "U": two prongs on a base, cut above the base.
fn u_shape() -> Polygon {
    Polygon {
        points: vec![
            point(0.0, 0.0, 0.0),
            point(10.0, 0.0, 0.0),
            point(10.0, 10.0, 0.0),
            point(7.0, 10.0, 0.0),
            point(7.0, 4.0, 0.0),
            point(3.0, 4.0, 0.0),
            point(3.0, 10.0, 0.0),
            point(0.0, 10.0, 0.0),
        ],
    }
}

#[test]
fn a_polygons_plane_is_the_one_its_winding_states() {
    let plane = Plane::of(&square(2.0)).expect("a plane");
    assert!((plane.normal.z - 1.0).abs() <= 1e-12, "{:?}", plane.normal);
    assert!(plane.offset.abs() <= 1e-12, "{}", plane.offset);
}

#[test]
fn a_plane_through_a_square_splits_it_into_two_quads() {
    let cutting = plane(Vector3::new(1.0, 0.0, 0.0), 1.0);
    let (front, back, on) = split(&square(2.0), &cutting, 1e-9);
    assert!(on.is_none());
    assert_eq!(front.len(), 1, "a convex square gives one piece in front");
    assert_eq!(back.len(), 1, "and one behind");
    assert!((polygon_area(&front[0]) - 2.0).abs() <= 1e-9);
    assert!((polygon_area(&back[0]) - 2.0).abs() <= 1e-9);
    for point in &front[0].points {
        assert!(point.x >= 1.0 - 1e-9, "{point:?}");
    }
    for point in &back[0].points {
        assert!(point.x <= 1.0 + 1e-9, "{point:?}");
    }
}

#[test]
fn a_plane_that_misses_leaves_the_polygon_whole() {
    let away = plane(Vector3::new(0.0, 0.0, 1.0), 5.0);
    let (front, back, on) = split(&square(2.0), &away, 1e-9);
    assert!(front.is_empty());
    assert_eq!(back.len(), 1);
    assert!(on.is_none());
}

#[test]
fn a_coplanar_polygon_is_reported_as_on_the_plane() {
    let same = plane(Vector3::new(0.0, 0.0, 1.0), 0.0);
    let (front, back, on) = split(&square(2.0), &same, 1e-9);
    assert!(front.is_empty() && back.is_empty());
    assert_eq!(on.expect("coplanar").points.len(), 4);
}

#[test]
fn points_are_classified_with_a_band() {
    let same = plane(Vector3::new(0.0, 0.0, 1.0), 0.0);
    assert_eq!(same.side(point(0.0, 0.0, 1.0), 1e-9), Side::Front);
    assert_eq!(same.side(point(0.0, 0.0, -1.0), 1e-9), Side::Back);
    assert_eq!(same.side(point(0.0, 0.0, 1e-12), 1e-9), Side::On);
}

#[test]
fn a_concave_polygon_cut_through_its_notch_gives_two_pieces_on_one_side() {
    let cutting = plane(Vector3::new(0.0, 1.0, 0.0), 7.0);
    let (front, back, on) = split(&u_shape(), &cutting, 1e-9);
    assert!(on.is_none());
    assert_eq!(front.len(), 2, "the two prongs are separate pieces");
    assert_eq!(back.len(), 1, "the base is one piece, around the notch");
    let above: f64 = front.iter().map(polygon_area).sum();
    let below: f64 = back.iter().map(polygon_area).sum();
    assert!((above - 18.0).abs() <= 1e-9, "two 3 x 3 prongs: {above}");
    assert!((below - 58.0).abs() <= 1e-9, "the base: {below}");
}

//! The free-form evaluator, held to the analytic surfaces it has to agree with.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::FRAC_PI_2;

use cadio_kernel::nurbs::{evaluate, normal};
use cadio_model::{NurbsSurface, Point3, Vector3};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

/// A plane patch: degree 1 in both directions, four control points.
fn plane_patch() -> NurbsSurface {
    NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(0.0, 0.0, 2.0), point(0.0, 4.0, 2.0)],
            vec![point(6.0, 0.0, 2.0), point(6.0, 4.0, 2.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a plane patch")
}

/// A quarter cylinder about z: quadratic (rational) around the arc, linear along the axis.
/// The middle control point sits at the corner and carries the weight cos(45°) so the arc is
/// a true circle.
fn quarter_cylinder() -> NurbsSurface {
    let r = 2.0;
    let half = std::f64::consts::FRAC_1_SQRT_2;
    // Rows run along u (the arc), columns along v (the axis).
    let control = vec![
        vec![point(r, 0.0, 0.0), point(r, 0.0, 5.0)],
        vec![point(r, r, 0.0), point(r, r, 5.0)],
        vec![point(0.0, r, 0.0), point(0.0, r, 5.0)],
    ];
    let weights = vec![vec![1.0, 1.0], vec![half, half], vec![1.0, 1.0]];
    NurbsSurface::new(
        2,
        1,
        control,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a cylinder patch")
}

/// A quarter cone: the same arc at the base, and the apex as the whole top row.
fn quarter_cone() -> NurbsSurface {
    let r = 3.0;
    let height = 4.0;
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let base = [point(r, 0.0, 0.0), point(r, r, 0.0), point(0.0, r, 0.0)];
    let apex = point(0.0, 0.0, height);
    // Rows along u (the base arc), columns along v (base to apex).
    NurbsSurface::new(
        2,
        1,
        vec![
            vec![base[0], apex],
            vec![base[1], apex],
            vec![base[2], apex],
        ],
        // The middle control row carries the same weight in both columns: the weights that
        // shape the arc must not vary along v, or the surface stops being a cone.
        vec![vec![1.0, 1.0], vec![half, half], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a cone patch")
}

fn close(actual: Point3, expected: Point3, tolerance: f64, what: &str) {
    let distance = actual.distance(expected);
    assert!(
        distance <= tolerance,
        "{what}: {actual:?} is {distance} from {expected:?}"
    );
}

fn assert_unit(actual: Vector3, expected: Vector3, tolerance: f64, what: &str) {
    let dot = actual.dot(expected);
    assert!(
        (1.0 - dot).abs() <= tolerance,
        "{what}: {actual:?} against {expected:?} dot {dot}"
    );
}

#[test]
fn a_plane_patch_is_the_plane_it_states() {
    let surface = plane_patch();
    for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
        for v in [0.0, 0.5, 1.0] {
            let (place, _, _) = evaluate(&surface, u, v);
            close(place, point(6.0 * u, 4.0 * v, 2.0), 1e-12, "the plane");
            let normal = normal(&surface, u, v).expect("a normal");
            assert_unit(normal, vector(0.0, 0.0, 1.0), 1e-12, "the plane's normal");
        }
    }
}

#[test]
fn a_quarter_cylinder_patch_is_the_cylinder_it_states() {
    let surface = quarter_cylinder();
    let radius = 2.0;
    for index in 0..=16 {
        let u = index as f64 / 16.0;
        for v in [0.0, 0.5, 1.0] {
            let (place, _, _) = evaluate(&surface, u, v);
            let radial = (place.x * place.x + place.y * place.y).sqrt();
            assert!(
                (radial - radius).abs() <= 1e-12,
                "the radius at ({u}, {v}) is {radial}"
            );
            assert!(
                (place.z - 5.0 * v).abs() <= 1e-12,
                "the height is {}",
                place.z
            );
            let expected_normal = vector(place.x / radius, place.y / radius, 0.0);
            let normal = normal(&surface, u, v).expect("a normal");
            assert_unit(normal, expected_normal, 1e-12, "the cylinder's normal");
        }
    }
}

#[test]
fn a_quarter_cone_patch_is_the_cone_it_states() {
    let surface = quarter_cone();
    let (radius, height) = (3.0, 4.0);
    for index in 0..=16 {
        let u = index as f64 / 16.0;
        for v in [0.0, 0.25, 0.5, 0.75] {
            let (place, _, _) = evaluate(&surface, u, v);
            let radial = (place.x * place.x + place.y * place.y).sqrt();
            let expected_radius = radius * (1.0 - v);
            assert!(
                (radial - expected_radius).abs() <= 1e-12,
                "the radius at ({u}, {v}) is {radial} against {expected_radius}"
            );
            assert!(
                (place.z - height * v).abs() <= 1e-9,
                "the height is {}",
                place.z
            );
            // The outward normal is perpendicular to the generator: radial times the height,
            // plus the axis times the base radius, over the generator's length. It points
            // away from the body, which is outward and up.
            let generator = (height * height + radius * radius).sqrt();
            let radial_direction = vector(place.x / radial, place.y / radial, 0.0);
            let expected = (radial_direction * (height / generator)
                + vector(0.0, 0.0, radius / generator))
            .normalized()
            .expect("unit");
            let normal = normal(&surface, u, v).expect("a normal");
            assert_unit(normal, expected, 1e-9, "the cone's normal");
        }
    }
}

#[test]
fn the_evaluated_area_of_a_quarter_cylinder_is_the_analytic_one() {
    // ∫∫ |S_u × S_v| over the patch: a quarter of a cylinder of radius 2 and height 5 is
    // (π/2) * 2 * 5 in area.
    let surface = quarter_cylinder();
    let area = cadio_kernel::mass::patch_area(&surface);
    let expected = FRAC_PI_2 * 2.0 * 5.0;
    assert!(
        (area - expected).abs() <= 1e-9,
        "the patch's area is {area} against {expected}"
    );
}

#[test]
fn a_surface_whose_knots_do_not_match_its_degree_is_refused() {
    let refused = NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
            vec![point(2.0, 0.0, 0.0), point(2.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    match refused {
        Err(cadio_model::NurbsError::KnotCount {
            direction: "u",
            expected,
            found,
        }) => {
            assert_eq!((expected, found), (6, 4));
        }
        other => panic!("expected the knot count refusal, got {other:?}"),
    }
}

#[test]
fn a_weight_that_is_not_positive_is_refused() {
    let refused = NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![0.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    assert!(
        matches!(refused, Err(cadio_model::NurbsError::Weight { .. })),
        "{refused:?}"
    );
}

#[test]
fn a_ragged_control_net_is_refused() {
    let refused = NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    assert!(
        matches!(refused, Err(cadio_model::NurbsError::ControlNet { .. })),
        "{refused:?}"
    );
}

#[test]
fn a_surface_of_degree_zero_is_refused() {
    let refused = NurbsSurface::new(
        0,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    assert!(
        matches!(refused, Err(cadio_model::NurbsError::Degree)),
        "{refused:?}"
    );
}

#[test]
fn changing_parameter_speed_preserves_a_cylinders_area() {
    // Multiplying row i by a^i composes the rational Bezier arc with
    // t -> a*t/(1-t+a*t). Its endpoints and swept area do not change.
    for speed in [8., 1. / 64.] {
        let mut surface = quarter_cylinder();
        let mut scale = 1.;
        for row in &mut surface.weights {
            for weight in row {
                *weight *= scale;
            }
            scale *= speed;
        }
        let area = cadio_kernel::mass::patch_area(&surface);
        assert!(
            (area - FRAC_PI_2 * 10.).abs() < 1e-9,
            "speed {speed}: {area}"
        );
    }
}

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::FRAC_PI_2;

use cadio_kernel::validate::distance_to_curve;
use cadio_model::{CurveDef, NurbsCurve, Point3, Vector3};

const CENTRE: Point3 = Point3::new(2.0, -4.0, 7.0);
const NORMAL: Vector3 = Vector3::new(1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
const X_AXIS: Vector3 = Vector3::new(2.0 / 3.0, 1.0 / 3.0, -2.0 / 3.0);

fn assert_distance(curve: &CurveDef, point: Point3, expected: f64) {
    let measured = distance_to_curve(curve, point);
    assert!(
        (measured - expected).abs() < 1e-10,
        "distance to {point:?}: expected {expected}, got {measured}"
    );
}

#[test]
fn oblique_circle_arcs_use_the_correct_endpoint_and_keep_axial_error() {
    let near_x = Vector3::new(6.0, 2.0, 1.0)
        .normalized()
        .expect("unit normal");
    for (normal, start, span) in [(NORMAL, 2.9, 1.1), (near_x, -2.9, -1.1)] {
        let arc = CurveDef::Circle {
            centre: CENTRE,
            normal,
            radius: 3.0,
            start,
            span,
        };
        let middle = arc.point_at(0.5);
        let offset = middle - CENTRE;
        let point = middle + offset * (2.0 / 3.0) + normal * 4.0;
        assert_distance(&arc, point, 20.0_f64.sqrt());

        for (beyond, endpoint) in [(-0.2, 0.0), (1.2, 1.0)] {
            let point = arc.point_at(beyond) + normal * 0.75;
            assert_distance(&arc, point, point.distance(arc.point_at(endpoint)));
        }
    }
}

#[test]
fn oblique_ellipse_keeps_the_plane_distance_and_clamps_an_excluded_quadrant() {
    let ellipse = CurveDef::Ellipse {
        centre: CENTRE,
        normal: NORMAL,
        x_axis: X_AXIS,
        major: 5.0,
        minor: 2.0,
        start: 0.0,
        span: FRAC_PI_2,
    };
    assert_distance(&ellipse, ellipse.point_at(0.4) + NORMAL * 4.0, 4.0);
    let beyond = ellipse.point_at(1.1) + NORMAL * 0.9;
    assert_distance(&ellipse, beyond, beyond.distance(ellipse.point_at(1.0)));
    let before = ellipse.point_at(-0.1) + NORMAL * 0.9;
    assert_distance(&ellipse, before, before.distance(ellipse.point_at(0.0)));
}

#[test]
fn quadratic_spline_subtracts_the_chords_measured_sagitta() {
    let y = NORMAL.cross(X_AXIS);
    let p0 = CENTRE;
    let p1 = CENTRE + X_AXIS + y * 3.0;
    let p2 = CENTRE + X_AXIS * 4.0;
    let curve = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![p0, p1, p2],
            vec![1.0; 3],
            vec![2.0, 2.0, 2.0, 7.0, 7.0, 7.0],
        )
        .expect("a quadratic Bezier in an oblique plane"),
    );
    // Every chord of this quadratic has the same midpoint error. A point
    // exactly perpendicular to a sample endpoint is three units from the chords.
    let sagitta = ((p2 - p1) - (p1 - p0)).length() / (4.0 * 512.0_f64.powi(2));
    let point = curve.point_at(117.0 / 512.0) + NORMAL * 3.0;
    assert_distance(&curve, point, 3.0 - sagitta);
}

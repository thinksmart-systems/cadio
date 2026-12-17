//! Curves are sampled by one definition, so display and mass properties agree.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{CurveDef, Point3, Vector3};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

#[test]
fn an_ellipse_walks_its_own_axes() {
    let ellipse = CurveDef::ellipse(
        point(1.0, 2.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        4.0,
        2.0,
    );
    let quarter = ellipse.point_at(0.25);
    let half = ellipse.point_at(0.5);
    assert!((ellipse.point_at(0.0).distance(point(5.0, 2.0, 0.0))).abs() <= 1e-12);
    assert!((quarter.distance(point(1.0, 4.0, 0.0))).abs() <= 1e-12);
    assert!((half.distance(point(-3.0, 2.0, 0.0))).abs() <= 1e-12);
}

#[test]
fn an_ellipse_with_equal_semi_axes_is_a_circle() {
    let ellipse = CurveDef::ellipse(
        point(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        2.0,
        2.0,
    );
    for step in 0..8 {
        let parameter = step as f64 / 8.0;
        assert!((ellipse.point_at(parameter).distance(point(0.0, 0.0, 0.0)) - 2.0).abs() <= 1e-12);
    }
}

#[test]
fn an_ellipse_keeps_its_major_axis_inside_its_plane() {
    // A major axis that is not in the plane is projected into it, so the curve stays planar.
    let ellipse = CurveDef::ellipse(
        point(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 1.0),
        3.0,
        1.0,
    );
    for step in 0..12 {
        let parameter = step as f64 / 12.0;
        assert!(
            ellipse.point_at(parameter).y.abs() <= 1e-12,
            "the curve is in the plane"
        );
    }
}

#[test]
fn only_a_whole_turn_is_closed() {
    let full = CurveDef::ellipse(
        point(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        3.0,
        1.0,
    );
    assert!(full.is_closed());
    let mut half = full;
    if let CurveDef::Ellipse { span, .. } = &mut half {
        *span = std::f64::consts::PI;
    }
    assert!(!half.is_closed());
}

#[test]
fn a_knot_repeated_more_than_its_degree_allows_is_refused() {
    // Degree 1 in u, two control points, and an interior knot twice: the inner span has zero
    // length, so there is a point in the middle the surface cannot be evaluated across.
    let refused = cadio_model::NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.5, 0.5, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    match refused {
        Err(cadio_model::NurbsError::KnotMultiplicity {
            direction: "u",
            count: 2,
            limit: 1,
            ..
        }) => {}
        other => panic!("expected the multiplicity refusal, got {other:?}"),
    }
}

#[test]
fn a_clamped_end_may_repeat_degree_plus_one_times_and_no_more() {
    // The valid case: a quadratic with its ends repeated three times.
    let surface = cadio_model::NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 1.0, 0.0), point(1.0, 1.0, 0.0)],
            vec![point(2.0, 0.0, 0.0), point(2.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a valid clamped surface");
    assert_eq!(surface.domain(), ([0.0, 1.0], [0.0, 1.0]));

    // And the invalid one: four at the end for a quadratic.
    let refused = cadio_model::NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(1.0, 1.0, 0.0), point(1.0, 1.0, 0.0)],
            vec![point(2.0, 0.0, 0.0), point(2.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    assert!(
        refused.is_err(),
        "seven knots for three control points is a count error"
    );
}

#[test]
fn rotating_an_elliptical_arc_preserves_its_parameter() {
    let arc = CurveDef::Ellipse {
        centre: point(5., -2., 3.),
        normal: Vector3::new(0., 0., 1.),
        x_axis: Vector3::new(1., 0., 0.),
        major: 4.,
        minor: 2.,
        start: 0.4,
        span: -1.7,
    };
    let turned = arc.rotated_about(cadio_model::Axis::Z, 90.);
    for t in [0., 0.5, 1.] {
        let p = arc.point_at(t);
        assert!(turned.point_at(t).distance(point(-p.y, p.x, p.z)) < 1e-12);
    }
}

//! A rational B-spline curve evaluates to the geometry it states.

use cadio_model::Point3;
use cadio_model::{CurveDef, NurbsCurve, Vector3};

/// A straight line, stated as a degree-1 B-spline: the simplest curve the representation must get right.
fn line() -> NurbsCurve {
    NurbsCurve {
        degree: 1,
        control: vec![Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)],
        weights: vec![1.0, 1.0],
        knots: vec![0.0, 0.0, 1.0, 1.0],
    }
}

/// The unit quarter circle as a rational quadratic: this is the case that tells a rational evaluator from a
/// polynomial one, because its middle control point is off the circle and its weight is what pulls it back on.
fn quarter_circle() -> NurbsCurve {
    NurbsCurve {
        degree: 2,
        control: vec![
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ],
        weights: vec![1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
        knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    }
}

#[test]
fn a_degree_one_spline_is_the_line_through_its_controls() {
    let curve = line();
    assert_eq!(curve.domain(), [0.0, 1.0]);
    assert!(curve.is_polynomial());
    let middle = curve.point_at(0.5);
    assert!(
        (middle.x - 0.5).abs() <= 1e-12 && middle.y.abs() <= 1e-12,
        "{middle:?}"
    );
    assert_eq!(curve.point_at(0.0), Point3::new(0.0, 0.0, 0.0));
    assert_eq!(curve.point_at(1.0), Point3::new(1.0, 0.0, 0.0));
    // Past its own domain the curve states its end, not an extrapolation.
    assert_eq!(curve.point_at(2.0), Point3::new(1.0, 0.0, 0.0));
}

#[test]
fn the_rational_quarter_circle_stays_on_the_circle() {
    let curve = quarter_circle();
    assert!(!curve.is_polynomial(), "a circle is rational");
    for step in 0..=16 {
        let t = step as f64 / 16.0;
        let point = curve.point_at(t);
        let radius = (point.x * point.x + point.y * point.y).sqrt();
        assert!(
            (radius - 1.0).abs() <= 1e-12,
            "at {t}: {point:?} stands {radius} from the centre"
        );
    }
    let middle = curve.point_at(0.5);
    let half = std::f64::consts::FRAC_1_SQRT_2;
    assert!(
        (middle.x - half).abs() <= 1e-12 && (middle.y - half).abs() <= 1e-12,
        "the middle of the quarter arc is at 45 degrees: {middle:?}"
    );
}

#[test]
fn the_curve_is_a_curve_the_model_can_carry() {
    // The variant, not only the type: an edge on a spline answers the same questions every other curve does.
    let curve = CurveDef::Nurbs(quarter_circle());
    assert!(
        !curve.is_closed(),
        "a quarter arc does not end where it starts"
    );
    let start = curve.point_at(0.0);
    assert!(
        (start.x - 1.0).abs() <= 1e-12 && start.y.abs() <= 1e-12,
        "{start:?}"
    );

    let moved = curve.translated(Vector3::new(0.0, 0.0, 2.0));
    let CurveDef::Nurbs(spline) = moved else {
        panic!("a moved spline is still a spline");
    };
    let lifted = spline.point_at(0.0);
    assert!((lifted.z - 2.0).abs() <= 1e-12, "{lifted:?}");
    // Moving it changed the points and nothing else: the weights and knots it is stated by are the same.
    assert_eq!(spline.weights, quarter_circle().weights);
    assert_eq!(spline.knots, quarter_circle().knots);
}

#[test]
fn a_splines_own_knot_domain_is_mapped_from_the_normalised_parameter() {
    // STEP files state a spline on whatever knots the translator chose; `[2, 10]` here. Every consumer reads
    // `point_at(t)` with `t` a fraction of the curve's span, so the fraction has to be mapped onto the domain —
    // forwarding it raw reads the curve as if it started at 2 and ended at 3.
    let mut curve = quarter_circle();
    curve.knots = vec![2.0, 2.0, 2.0, 10.0, 10.0, 10.0];
    assert_eq!(curve.domain(), [2.0, 10.0]);
    let wrapped = CurveDef::Nurbs(curve);
    let start = wrapped.point_at(0.0);
    assert!(
        (start.x - 1.0).abs() <= 1e-12 && start.y.abs() <= 1e-12,
        "{start:?}"
    );
    let middle = wrapped.point_at(0.5);
    let half = std::f64::consts::FRAC_1_SQRT_2;
    assert!(
        (middle.x - half).abs() <= 1e-12 && (middle.y - half).abs() <= 1e-12,
        "the midpoint of the fraction is the midpoint of the arc: {middle:?}"
    );
    let end = wrapped.point_at(1.0);
    assert!(
        (end.x).abs() <= 1e-12 && (end.y - 1.0).abs() <= 1e-12,
        "{end:?}"
    );
}

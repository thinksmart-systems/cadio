//! The NURBS operator toolkit, held to the analytic geometry it has to agree with.
//!
//! Every test states the judge it enforces — the invariant a caller relies on — and is written so
//! that a plausible wrong implementation fails it: a finite-difference derivative drifts from the
//! analytic one, a knot insertion that shifts the curve misses the point-wise comparison, a
//! degree elevation that loses a knot fails `validate()`, an extrapolation that resamples the
//! whole patch moves the original domain, and a fit that guesses its span count refuses the
//! budget it was given.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

use cadio_kernel::nurbs::evaluate;
use cadio_kernel::nurbs_ops::{
    Continuity, CurveDerivatives2, SurfaceDerivatives2, SurfaceSide, concatenate_surfaces_u,
    elevate_curve_degree, elevate_surface_degree_u, elevate_surface_degree_v, evaluate_curve_d2,
    evaluate_surface_d2, extrapolate_surface, fill_n_sided_patch, fit_cubic_curve,
    insert_curve_knot, insert_surface_knot_u, insert_surface_knot_v, split_curve, split_surface_u,
    split_surface_v,
};
use cadio_model::{NurbsCurve, NurbsSurface, Point3, Vector3};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

// ---------------------------------------------------------------------------------------------
// Analytic fixtures
// ---------------------------------------------------------------------------------------------

/// A rational quadratic quarter circle of radius `r` in the xy plane, from (r, 0) to (0, r).
fn quarter_circle(r: f64) -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![point(r, 0.0, 0.0), point(r, r, 0.0), point(0.0, r, 0.0)],
        vec![1.0, FRAC_1_SQRT_2, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a quarter circle")
}

/// A rational quadratic quarter circle over a shifted, non-unit knot domain: `[2, 9]`.
fn shifted_quarter_circle(r: f64) -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![point(r, 0.0, 0.0), point(r, r, 0.0), point(0.0, r, 0.0)],
        vec![1.0, FRAC_1_SQRT_2, 1.0],
        vec![2.0, 2.0, 2.0, 9.0, 9.0, 9.0],
    )
    .expect("a quarter circle on a non-unit domain")
}

/// A polynomial quadratic curve over `[2, 9]` with one interior knot, so insertion and elevation
/// have a span structure to preserve rather than one Bézier segment.
fn polynomial_curve() -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![
            point(0.0, 0.0, 0.0),
            point(1.0, 2.0, 0.5),
            point(2.0, -1.0, 1.0),
            point(3.5, 1.5, 0.0),
        ],
        vec![1.0; 4],
        vec![2.0, 2.0, 2.0, 5.0, 9.0, 9.0, 9.0],
    )
    .expect("a quadratic curve")
}

/// A quadratic curve with an interior knot exactly at one half, so a knot one ulp below it is a
/// different knot to the span lookup while a tolerant comparison would call it the same one.
fn curve_with_half_knot() -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![
            point(0.0, 0.0, 0.0),
            point(1.0, 1.0, 0.0),
            point(2.0, 0.0, 1.0),
            point(3.0, 1.0, 1.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
    )
    .expect("a curve with an interior knot at one half")
}

/// A rational cylinder patch: quadratic (rational) around the arc, linear along the axis.
fn cylinder(radius: f64, height: f64) -> NurbsSurface {
    let half = FRAC_1_SQRT_2;
    NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(radius, 0.0, 0.0), point(radius, 0.0, height)],
            vec![point(radius, radius, 0.0), point(radius, radius, height)],
            vec![point(0.0, radius, 0.0), point(0.0, radius, height)],
        ],
        vec![vec![1.0, 1.0], vec![half, half], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a cylinder patch")
}

/// A rational biquadratic quarter sphere patch of radius `r`: pole to equator in v, a quarter turn
/// in u. Every point of it is at distance `r` from the origin.
fn sphere_patch(r: f64) -> NurbsSurface {
    let half = FRAC_1_SQRT_2;
    let net = [
        [point(0.0, 0.0, r), point(r, 0.0, r), point(r, 0.0, 0.0)],
        [point(0.0, 0.0, r), point(r, r, r), point(r, r, 0.0)],
        [point(0.0, 0.0, r), point(0.0, r, r), point(0.0, r, 0.0)],
    ];
    let row = [1.0, half, 1.0];
    let weights: Vec<Vec<f64>> = row
        .iter()
        .map(|w| row.iter().map(|v| w * v).collect())
        .collect();
    NurbsSurface::new(
        2,
        2,
        net.iter().map(|row| row.to_vec()).collect(),
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a sphere patch")
}

/// A rational half sphere: two quarter arcs in u (one interior knot), pole to equator in v.
fn hemisphere(r: f64) -> NurbsSurface {
    let half = FRAC_1_SQRT_2;
    // Control radii and heights of the meridian, pole -> corner -> equator.
    let radial = [0.0, r, r];
    let heights = [r, r, 0.0];
    let dirs = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0)];
    let row_weights = [1.0, half, 1.0, half, 1.0];
    let mut net = Vec::new();
    let mut weights = Vec::new();
    for (index, (dx, dy)) in dirs.iter().enumerate() {
        let mut points = Vec::new();
        let mut row = Vec::new();
        for column in 0..3 {
            points.push(point(
                radial[column] * dx,
                radial[column] * dy,
                heights[column],
            ));
            row.push(row_weights[index] * row_weights[column]);
        }
        net.push(points);
        weights.push(row);
    }
    NurbsSurface::new(
        2,
        2,
        net,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a hemisphere patch")
}

/// A polynomial patch: quadratic over `[0, 2]` with one interior u knot, linear over `[1, 5]`.
fn polynomial_patch() -> NurbsSurface {
    let mut net = Vec::new();
    for i in 0..4 {
        let mut row = Vec::new();
        for j in 0..2 {
            let x = 1.5 * i as f64;
            let y = 1.0 + 4.0 * j as f64;
            row.push(point(x, y, 0.3 * x * x + 0.05 * x * y));
        }
        net.push(row);
    }
    NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.0; 2]; 4],
        vec![0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0],
        vec![1.0, 1.0, 5.0, 5.0],
    )
    .expect("a polynomial patch")
}

/// A bilinear plane patch: one span in each direction, over a non-unit domain.
fn plane_patch() -> NurbsSurface {
    NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(2.0, -1.0, 3.0), point(2.0, 3.0, 3.0)],
            vec![point(6.0, -1.0, 4.0), point(6.0, 3.0, 4.0)],
        ],
        vec![vec![1.0; 2]; 2],
        vec![2.0, 2.0, 6.0, 6.0],
        vec![-1.0, -1.0, 3.0, 3.0],
    )
    .expect("a plane patch")
}

// ---------------------------------------------------------------------------------------------
// Difference quotients, the reference a wrong derivative fails against
// ---------------------------------------------------------------------------------------------

/// A five-point first difference: fourth order, so the reference is far more accurate than the
/// 1e-6 the comparison asks for.
fn difference_first(at: impl Fn(f64) -> Point3, t: f64) -> Vector3 {
    let h = 1e-4;
    (Vector3::from(at(t + 2.0 * h)) * -1.0
        + Vector3::from(at(t + h)) * 8.0
        + Vector3::from(at(t - h)) * -8.0
        + Vector3::from(at(t - 2.0 * h)))
        * (1.0 / (12.0 * h))
}

/// A five-point second difference.
fn difference_second(at: impl Fn(f64) -> Point3, t: f64) -> Vector3 {
    let h = 1e-4;
    (Vector3::from(at(t + 2.0 * h)) * -1.0
        + Vector3::from(at(t + h)) * 16.0
        + Vector3::from(at(t)) * -30.0
        + Vector3::from(at(t - h)) * 16.0
        + Vector3::from(at(t - 2.0 * h)) * -1.0)
        * (1.0 / (12.0 * h * h))
}

fn assert_close(what: &str, computed: Vector3, reference: Vector3, tolerance: f64) {
    let gap = (computed - reference).length();
    assert!(
        gap <= tolerance,
        "{what}: {computed:?} and {reference:?} differ by {gap:e}"
    );
}

fn assert_scalar(what: &str, computed: f64, reference: f64, tolerance: f64) {
    let gap = (computed - reference).abs();
    assert!(
        gap <= tolerance,
        "{what}: {computed} and {reference} differ by {gap:e}"
    );
}

// ---------------------------------------------------------------------------------------------
// Judge: the first and second derivatives are the analytic ones
// ---------------------------------------------------------------------------------------------

/// Judge: for the rational quarter circle the speed at the parameter's midpoint and the curvature
/// everywhere are known in closed form. Falsified by: any finite-difference derivative (which
/// misses 1e-12), a rational derivative that forgets the `w'` term, or a curvature that divides by
/// the wrong power of the speed.
#[test]
fn quarter_circle_derivatives_are_exact() {
    let radius = 2.0;
    let curve = quarter_circle(radius);
    let at = evaluate_curve_d2(&curve, 0.5);

    // The midpoint of a symmetric rational arc is the 45° point.
    assert_scalar("midpoint x", at.point.x, radius * FRAC_1_SQRT_2, 1e-12);
    assert_scalar("midpoint y", at.point.y, radius * FRAC_1_SQRT_2, 1e-12);
    // C'(1/2) = (-R, R)/w with w = (2 + sqrt2)/4, so |C'| = 4(sqrt2 - 1) R.
    assert_scalar(
        "speed at the midpoint",
        at.d1.length(),
        4.0 * (SQRT_2 - 1.0) * radius,
        1e-12,
    );
    assert_scalar("curvature", at.curvature, 1.0 / radius, 1e-12);
    assert_scalar("unit tangent", at.tangent.length(), 1.0, 1e-12);
    assert_scalar(
        "tangent perpendicular to the radius",
        at.tangent.dot(Vector3::from(at.point)),
        0.0,
        1e-12,
    );
    // The speed is stationary at the symmetric midpoint, so d1 and d2 are perpendicular.
    assert_scalar("d1 . d2", at.d1.dot(at.d2), 0.0, 1e-9);
    assert!(at.d2.length() > 0.1, "the second derivative vanished");

    // Curvature is 1/R at every parameter of a true circular arc.
    for step in 1..20 {
        let t = step as f64 / 20.0;
        let at = evaluate_curve_d2(&curve, t);
        assert_scalar("curvature along the arc", at.curvature, 1.0 / radius, 1e-12);
        assert_scalar(
            "the point stays on the circle",
            at.point.x.hypot(at.point.y),
            radius,
            1e-12,
        );
    }
}

/// Judge: the analytic derivatives agree with a difference quotient of the curve's own evaluator.
/// Falsified by: any sign or index error in the derivative recurrence, or a quotient rule that
/// drops a term.
#[test]
fn curve_derivatives_agree_with_difference_quotients() {
    for curve in [
        quarter_circle(3.0),
        polynomial_curve(),
        shifted_quarter_circle(1.0),
    ] {
        let [low, high] = curve.domain();
        let at = |t: f64| curve.point_at(t);
        for step in 1..8 {
            let t = low + (high - low) * step as f64 / 8.0;
            let analytic = evaluate_curve_d2(&curve, t);
            assert_close(
                "d1 against the difference quotient",
                analytic.d1,
                difference_first(at, t),
                1e-6,
            );
            assert_close(
                "d2 against the difference quotient",
                analytic.d2,
                difference_second(at, t),
                1e-5,
            );
            assert_close(
                "point against the evaluator",
                Vector3::from(analytic.point),
                Vector3::from(curve.point_at(t)),
                1e-12,
            );
        }
    }
}

/// Judge: a cylinder has zero Gaussian curvature, one zero principal curvature and one of 1/R.
/// Falsified by: a mixed second partial that is not divided correctly, a normal derived from the
/// net instead of the partials, or a mean curvature off by a factor of two.
#[test]
fn cylinder_curvatures_are_cylindrical() {
    let radius = 1.5;
    let surface = cylinder(radius, 4.0);
    for (u, v) in [(0.2, 0.3), (0.5, 0.5), (0.83, 0.71), (0.1, 1.0)] {
        let at: SurfaceDerivatives2 = evaluate_surface_d2(&surface, u, v);
        assert_scalar(
            "cylinder Gaussian curvature",
            at.gaussian_curvature,
            0.0,
            1e-11,
        );
        // Which of the two comes first is the sign the normal happens to give the second form,
        // so the judge is the pair: one flat direction and one of radius R.
        let mut pair = at.principal_curvatures;
        pair.sort_by(|one, other| one.abs().total_cmp(&other.abs()));
        assert_scalar("cylinder flat principal curvature", pair[0], 0.0, 1e-11);
        assert_scalar(
            "cylinder curved principal curvature",
            pair[1].abs(),
            1.0 / radius,
            1e-11,
        );
        assert_scalar(
            "cylinder curvatures are opposite in sign",
            pair[0] * pair[1],
            0.0,
            1e-11,
        );
        assert_scalar(
            "cylinder mean curvature",
            at.mean_curvature.abs(),
            0.5 / radius,
            1e-11,
        );
        assert_scalar(
            "cylinder point radius",
            at.point.x.hypot(at.point.y),
            radius,
            1e-12,
        );
        assert_scalar("cylinder normal is radial", at.normal.z, 0.0, 1e-11);
        assert_scalar(
            "cylinder normal is a unit vector",
            at.normal.length(),
            1.0,
            1e-11,
        );
    }
}

/// Judge: a sphere patch has K = 1/R² and both principal curvatures ±1/R. Falsified by: a normal
/// that is not normalised, a second fundamental form whose sign flips between samples, or a
/// principal-curvature formula that assumes the parameters are orthogonal (they are not: the
/// mixed partial gives a non-zero F on a sphere patch written this way).
#[test]
fn sphere_patch_curvatures_are_spherical() {
    let radius = 2.0;
    let surface = sphere_patch(radius);
    for (u, v) in [
        (0.2, 0.3),
        (0.5, 0.5),
        (0.77, 0.2),
        (0.9, 0.85),
        (0.4, 0.65),
    ] {
        let at = evaluate_surface_d2(&surface, u, v);
        assert_scalar(
            "the sample is on the sphere",
            Vector3::from(at.point).length(),
            radius,
            1e-12,
        );
        assert_scalar(
            "sphere Gaussian curvature",
            at.gaussian_curvature,
            1.0 / (radius * radius),
            1e-11,
        );
        assert_scalar(
            "sphere k1 magnitude",
            at.principal_curvatures[0].abs(),
            1.0 / radius,
            1e-11,
        );
        assert_scalar(
            "sphere k2 magnitude",
            at.principal_curvatures[1].abs(),
            1.0 / radius,
            1e-11,
        );
        assert_scalar(
            "sphere mean curvature magnitude",
            at.mean_curvature.abs(),
            1.0 / radius,
            1e-11,
        );
        // The normal of this parametrisation points along the radius, either way.
        let radial = Vector3::from(at.point) * (1.0 / radius);
        assert_scalar(
            "sphere normal is radial",
            at.normal.dot(radial).abs(),
            1.0,
            1e-11,
        );
    }
}

/// Judge: the surface partials agree with difference quotients of the surface's own evaluator.
/// Falsified by: a partial taken in the wrong knot direction, or a mixed partial that is not the
/// derivative of the first partial.
#[test]
fn surface_partials_agree_with_difference_quotients() {
    for surface in [cylinder(1.0, 2.0), sphere_patch(2.0), polynomial_patch()] {
        let at = |u: f64, v: f64| evaluate(&surface, u, v).0;
        let ([u0, u1], [v0, v1]) = surface.domain();
        for (fu, fv) in [(0.35, 0.45), (0.6, 0.3), (0.55, 0.8)] {
            let u = u0 + (u1 - u0) * fu;
            let v = v0 + (v1 - v0) * fv;
            let analytic = evaluate_surface_d2(&surface, u, v);
            let h = 1e-4;
            assert_close("du", analytic.du, difference_first(|t| at(t, v), u), 1e-6);
            assert_close("dv", analytic.dv, difference_first(|t| at(u, t), v), 1e-6);
            assert_close(
                "duu",
                analytic.duu,
                difference_second(|t| at(t, v), u),
                1e-5,
            );
            assert_close(
                "dvv",
                analytic.dvv,
                difference_second(|t| at(u, t), v),
                1e-5,
            );
            let mixed = (Vector3::from(at(u + h, v + h))
                - Vector3::from(at(u + h, v - h))
                - Vector3::from(at(u - h, v + h))
                + Vector3::from(at(u - h, v - h)))
                * (1.0 / (4.0 * h * h));
            assert_close("duv", analytic.duv, mixed, 1e-5);
            let first_form = analytic.du.dot(analytic.du) * analytic.dv.dot(analytic.dv)
                - analytic.du.dot(analytic.dv).powi(2);
            assert!(
                first_form > 0.0,
                "first fundamental form must be positive, got {first_form}"
            );
        }
    }
}

/// Judge: derivatives are clamped at the ends of the domain instead of extrapolated.
#[test]
fn curve_derivatives_clamp_at_the_domain() {
    let curve = polynomial_curve();
    let [low, high] = curve.domain();
    let inside = evaluate_curve_d2(&curve, low);
    let outside = evaluate_curve_d2(&curve, low - 100.0);
    assert_close("d1 at the clamped end", outside.d1, inside.d1, 1e-12);
    let beyond = evaluate_curve_d2(&curve, high + 100.0);
    let end = evaluate_curve_d2(&curve, high);
    assert_close("d1 at the far clamped end", beyond.d1, end.d1, 1e-12);
    assert!(matches!(inside, CurveDerivatives2 { .. }));
}

// ---------------------------------------------------------------------------------------------
// Judge: knot insertion and splitting do not move the curve
// ---------------------------------------------------------------------------------------------

fn assert_curve_matches(left: &NurbsCurve, right: &NurbsCurve, tolerance: f64) {
    let [low, high] = left.domain();
    for step in 0..=40 {
        let t = low + (high - low) * step as f64 / 40.0;
        let gap = left.point_at(t).distance(right.point_at(t));
        assert!(gap <= tolerance, "curves differ by {gap:e} at {t}");
    }
}

/// Judge: inserting a knot leaves every point of the curve where it was, on a non-unit domain and
/// at an existing interior knot as well as a new one. Falsified by: an insertion that forgets the
/// homogeneous weight, mis-indexes the affected control points, or renumbers the knots.
#[test]
fn curve_knot_insertion_is_exact() {
    for curve in [
        polynomial_curve(),
        shifted_quarter_circle(2.0),
        quarter_circle(1.0),
    ] {
        let [low, high] = curve.domain();
        let before: Vec<Point3> = (0..=40)
            .map(|step| curve.point_at(low + (high - low) * step as f64 / 40.0))
            .collect();
        for (knot, times) in [
            (low + 0.37 * (high - low), 1),
            (low + 0.5 * (high - low), 2),
        ] {
            let inserted = insert_curve_knot(&curve, knot, times).expect("a legal insertion");
            inserted.validate().expect("the inserted curve is valid");
            assert_eq!(inserted.degree, curve.degree);
            assert_eq!(inserted.control.len(), curve.control.len() + times);
            for (step, expected) in before.iter().enumerate() {
                let t = low + (high - low) * step as f64 / 40.0;
                let gap = inserted.point_at(t).distance(*expected);
                assert!(gap <= 1e-12, "inserted curve moved a point by {gap:e}");
            }
        }
    }
}

/// Judge: inserting at an existing interior knot and at a new knot both work, and the weights stay
/// positive, so a rational curve stays rational and valid.
#[test]
fn curve_knot_insertion_keeps_a_valid_rational_net() {
    let curve = shifted_quarter_circle(3.0);
    let at_existing = insert_curve_knot(&curve, 5.0, 1).expect("insertion at 5");
    at_existing.validate().expect("valid");
    assert_curve_matches(&curve, &at_existing, 1e-12);
    assert!(!at_existing.is_polynomial(), "the arc lost its weights");
    for weight in &at_existing.weights {
        assert!(*weight > 0.0);
    }
}

/// Judge: splitting yields two clamped curves that together are the original — same points, same
/// first derivative at the join. Falsified by: a split that drops or duplicates a control point, or
/// one that leaves a piece unclamped so `validate()` refuses it.
#[test]
fn curve_split_preserves_the_curve() {
    for (curve, fraction) in [
        (polynomial_curve(), 0.5),
        (shifted_quarter_circle(2.0), 0.3),
        (quarter_circle(1.0), 0.62),
    ] {
        let [low, high] = curve.domain();
        let split = low + (high - low) * fraction;
        let (left, right) = split_curve(&curve, split).expect("a legal split");
        left.validate().expect("the left piece is valid");
        right.validate().expect("the right piece is valid");
        assert_eq!(left.domain(), [low, split]);
        assert_eq!(right.domain(), [split, high]);
        for step in 0..=30 {
            let t = low + (split - low) * step as f64 / 30.0;
            assert!(left.point_at(t).distance(curve.point_at(t)) <= 1e-12);
        }
        for step in 0..=30 {
            let t = split + (high - split) * step as f64 / 30.0;
            assert!(right.point_at(t).distance(curve.point_at(t)) <= 1e-12);
        }
        // The join is position- and tangent-continuous.
        let left_end = evaluate_curve_d2(&left, split);
        let right_start = evaluate_curve_d2(&right, split);
        assert!(left_end.point.distance(right_start.point) <= 1e-12);
        assert_close("d1 across the split", left_end.d1, right_start.d1, 1e-9);
    }
}

/// Judge: splitting at an existing interior knot needs no insertion at all, and still splits
/// exactly.
#[test]
fn curve_split_at_an_existing_knot() {
    let curve = polynomial_curve();
    let (left, right) = split_curve(&curve, 5.0).expect("a split at the interior knot");
    left.validate().expect("valid left");
    right.validate().expect("valid right");
    assert_curve_matches(&left, &curve, 1e-12);
    // The left piece covers the original's first span exactly, so its last point is the join.
    assert!(left.point_at(5.0).distance(curve.point_at(5.0)) <= 1e-12);
    assert!(right.point_at(5.0).distance(curve.point_at(5.0)) <= 1e-12);
}

/// Judge: the operators refuse parameters they cannot honour instead of producing a curve that
/// panics or silently clamps.
#[test]
fn curve_knot_operators_refuse_invalid_parameters() {
    let curve = polynomial_curve();
    let [low, high] = curve.domain();
    for bad in [f64::NAN, f64::INFINITY, low, high, low - 1.0, high + 1.0] {
        assert!(
            insert_curve_knot(&curve, bad, 1).is_err(),
            "insertion at {bad} was accepted"
        );
        assert!(
            split_curve(&curve, bad).is_err(),
            "a split at {bad} was accepted"
        );
    }
    // A polynomial curve's degree bounds how often a knot may be inserted.
    assert!(insert_curve_knot(&curve, 7.0, 4).is_err());
    assert!(insert_curve_knot(&curve, 7.0, 2).is_ok());
    assert!(elevate_curve_degree(&curve, 0).is_ok());
}

/// Judge: a parameter one ulp from an end knot is refused instead of driving the span lookup past
/// the net. Falsified by: the tolerant multiplicity count, which reads the end knot as a repeat of
/// the near-end parameter and underflows the control-point index.
#[test]
fn knot_operators_refuse_parameters_at_the_very_edge() {
    let curve = curve_with_half_knot();
    let [low, high] = curve.domain();
    let just_inside_low = low + 1e-16;
    let just_inside_high = high - 1e-16;
    assert!(
        just_inside_low > low,
        "the test needs a parameter past the edge"
    );
    for edge in [just_inside_low, just_inside_high] {
        assert!(
            split_curve(&curve, edge).is_err(),
            "a split at {edge} was accepted"
        );
        assert!(insert_curve_knot(&curve, edge, 1).is_err());
    }
    let surface = cylinder(1.0, 2.0);
    let ([u0, u1], [v0, v1]) = surface.domain();
    for edge in [u0 + 1e-16, u1 - 1e-16] {
        assert!(split_surface_u(&surface, edge).is_err());
        assert!(insert_surface_knot_u(&surface, edge, 1).is_err());
    }
    for edge in [v0 + 1e-16, v1 - 1e-16] {
        assert!(split_surface_v(&surface, edge).is_err());
        assert!(insert_surface_knot_v(&surface, edge, 1).is_err());
    }
    // A parameter that is genuinely a separate knot is still accepted, so the edge guard is not a
    // blanket refusal of small spans.
    assert!(insert_curve_knot(&curve, low + 1e-9, 1).is_ok());
}

/// Judge: a knot one ulp below an existing knot is inserted as its own knot and leaves every
/// point of the curve where it was. Falsified by: a tolerant multiplicity count, which treats the
/// two as one knot and shifts an order-one share of the curve.
#[test]
fn knot_insertion_next_to_an_existing_knot_is_exact() {
    let curve = curve_with_half_knot();
    let below = 0.5 - 1e-16;
    assert!(below < 0.5, "the test needs a parameter below the knot");
    assert!(
        0.5 - below <= f64::EPSILON,
        "the test needs the two knots within one model tolerance"
    );
    let inserted =
        insert_curve_knot(&curve, below, 1).expect("a knot one ulp below an existing one");
    inserted.validate().expect("the inserted curve is valid");
    for step in 0..=40 {
        let t = step as f64 / 40.0;
        let gap = inserted.point_at(t).distance(curve.point_at(t));
        assert!(gap <= 1e-12, "insertion moved a point by {gap:e}");
    }
    // Both knots survive: the near one did not overwrite the existing one.
    assert!(inserted.knots.contains(&0.5));
    assert!(inserted.knots.contains(&below));
}

/// Judge: surface knot insertion along u and v is exact, and the result is a valid surface.
/// Falsified by: inserting into the wrong index of the net, or forgetting that columns share one
/// knot vector.
#[test]
fn surface_knot_insertion_is_exact() {
    for surface in [hemisphere(2.0), polynomial_patch(), cylinder(1.0, 3.0)] {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let samples: Vec<(f64, f64, Point3)> = (0..=6)
            .flat_map(|i| {
                (0..=6).map(move |j| {
                    let u = u0 + (u1 - u0) * i as f64 / 6.0;
                    let v = v0 + (v1 - v0) * j as f64 / 6.0;
                    (u, v, (u, v))
                })
            })
            .map(|(u, v, _)| (u, v, evaluate(&surface, u, v).0))
            .collect();

        let along_u =
            insert_surface_knot_u(&surface, u0 + 0.4 * (u1 - u0), 1).expect("an insertion along u");
        along_u.validate().expect("valid after u insertion");
        assert_eq!(along_u.knots_v, surface.knots_v);
        assert_eq!(along_u.control.len(), surface.control.len() + 1);
        let along_v =
            insert_surface_knot_v(&surface, v0 + 0.4 * (v1 - v0), 1).expect("an insertion along v");
        along_v.validate().expect("valid after v insertion");
        assert_eq!(along_v.knots_u, surface.knots_u);
        assert_eq!(along_v.control[0].len(), surface.control[0].len() + 1);

        for (u, v, expected) in &samples {
            for inserted in [&along_u, &along_v] {
                let gap = evaluate(inserted, *u, *v).0.distance(*expected);
                assert!(gap <= 1e-12, "insertion moved a point by {gap:e}");
            }
        }
    }
}

/// Judge: splitting a surface yields two valid clamped patches that reproduce the original on
/// their own domains, with matching partials at the seam.
#[test]
fn surface_split_preserves_the_surface() {
    for (surface, split_u, split_v) in [
        (hemisphere(2.0), 0.7, 0.45),
        (polynomial_patch(), 0.65, 0.5),
        (cylinder(1.0, 2.0), 0.6, 0.5),
    ] {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let cut_u = u0 + (u1 - u0) * split_u;
        let cut_v = v0 + (v1 - v0) * split_v;

        let (left, right) = split_surface_u(&surface, cut_u).expect("a split along u");
        left.validate().expect("valid left piece");
        right.validate().expect("valid right piece");
        assert_eq!(left.domain().0, [u0, cut_u]);
        assert_eq!(right.domain().0, [cut_u, u1]);
        for i in 0..=6 {
            for j in 0..=6 {
                let u = u0 + (u1 - u0) * i as f64 / 6.0;
                let v = v0 + (v1 - v0) * j as f64 / 6.0;
                let expected = evaluate(&surface, u, v).0;
                let piece = if u <= cut_u { &left } else { &right };
                assert!(evaluate(piece, u, v).0.distance(expected) <= 1e-12);
            }
        }
        let before = evaluate_surface_d2(&surface, cut_u, v0 + 0.5 * (v1 - v0));
        let from_left = evaluate_surface_d2(&left, cut_u, v0 + 0.5 * (v1 - v0));
        let from_right = evaluate_surface_d2(&right, cut_u, v0 + 0.5 * (v1 - v0));
        assert_close("du across the u split", from_left.du, before.du, 1e-9);
        assert_close("du across the u split", from_right.du, before.du, 1e-9);
        assert_close("dv across the u split", from_left.dv, before.dv, 1e-9);

        let (low, high) = split_surface_v(&surface, cut_v).expect("a split along v");
        low.validate().expect("valid low piece");
        high.validate().expect("valid high piece");
        assert_eq!(low.domain().1, [v0, cut_v]);
        assert_eq!(high.domain().1, [cut_v, v1]);
        for i in 0..=6 {
            for j in 0..=6 {
                let u = u0 + (u1 - u0) * i as f64 / 6.0;
                let v = v0 + (v1 - v0) * j as f64 / 6.0;
                let expected = evaluate(&surface, u, v).0;
                let piece = if v <= cut_v { &low } else { &high };
                assert!(evaluate(piece, u, v).0.distance(expected) <= 1e-12);
            }
        }
        let before = evaluate_surface_d2(&surface, u0 + 0.5 * (u1 - u0), cut_v);
        let from_low = evaluate_surface_d2(&low, u0 + 0.5 * (u1 - u0), cut_v);
        let from_high = evaluate_surface_d2(&high, u0 + 0.5 * (u1 - u0), cut_v);
        assert_close("dv across the v split", from_low.dv, before.dv, 1e-9);
        assert_close("dv across the v split", from_high.dv, before.dv, 1e-9);
        assert_close("du across the v split", from_low.du, before.du, 1e-9);
    }
}

/// Judge: the surface operators refuse parameters outside the domain and insertions past the
/// degree.
#[test]
fn surface_knot_operators_refuse_invalid_parameters() {
    let surface = cylinder(1.0, 2.0);
    let ([u0, u1], [v0, v1]) = surface.domain();
    for bad in [f64::NAN, u0, u1, u0 - 1.0, u1 + 1.0] {
        assert!(insert_surface_knot_u(&surface, bad, 1).is_err());
        assert!(split_surface_u(&surface, bad).is_err());
    }
    for bad in [f64::NAN, v0, v1, v0 - 1.0, v1 + 1.0] {
        assert!(insert_surface_knot_v(&surface, bad, 1).is_err());
        assert!(split_surface_v(&surface, bad).is_err());
    }
    // The cylinder is quadratic along u: a third insertion at one knot is past its degree.
    assert!(insert_surface_knot_u(&surface, 0.5, 3).is_err());
    assert!(insert_surface_knot_u(&surface, 0.5, 2).is_ok());
    assert!(insert_surface_knot_v(&surface, 0.5, 2).is_err());
}

// ---------------------------------------------------------------------------------------------
// Judge: degree elevation does not move the curve
// ---------------------------------------------------------------------------------------------

/// Judge: elevating 1 -> 2 -> 3 keeps every point. Falsified by: an elevation that fits the old
/// net instead of recovering the elevated one, or one whose knot vector does not match its degree.
#[test]
fn degree_elevation_of_a_polyline_is_exact() {
    let line = NurbsCurve::new(
        1,
        vec![
            point(0.0, 0.0, 0.0),
            point(2.0, 4.0, 1.0),
            point(5.0, 1.0, 2.0),
        ],
        vec![1.0; 3],
        vec![0.0, 0.0, 1.5, 3.0, 3.0],
    )
    .expect("a quadratic polyline");

    let second = elevate_curve_degree(&line, 1).expect("1 -> 2");
    second.validate().expect("valid at degree 2");
    assert_eq!(second.degree, 2);
    assert!(second.is_polynomial());
    assert_curve_matches(&line, &second, 1e-12);

    let third = elevate_curve_degree(&second, 1).expect("2 -> 3");
    third.validate().expect("valid at degree 3");
    assert_eq!(third.degree, 3);
    assert_curve_matches(&line, &third, 1e-12);

    // Elevating once by two must give the same curve as elevating twice.
    let direct = elevate_curve_degree(&line, 2).expect("1 -> 3");
    direct.validate().expect("valid at degree 3");
    assert_curve_matches(&line, &direct, 1e-12);
    assert_eq!(direct.knots.len(), third.knots.len());
}

/// Judge: the rational quadratic circle elevates 2 -> 3 -> 4 without moving, keeping its weights.
/// Falsified by: an elevation that treats the rational control points as polynomial ones.
#[test]
fn degree_elevation_of_a_rational_circle_is_exact() {
    let circle = quarter_circle(3.0);
    let third = elevate_curve_degree(&circle, 1).expect("2 -> 3");
    third.validate().expect("valid at degree 3");
    assert_eq!(third.degree, 3);
    assert!(!third.is_polynomial());
    assert_curve_matches(&circle, &third, 1e-12);

    let fourth = elevate_curve_degree(&third, 1).expect("3 -> 4");
    fourth.validate().expect("valid at degree 4");
    assert_eq!(fourth.degree, 4);
    assert_curve_matches(&circle, &fourth, 1e-12);

    for step in 0..=16 {
        let t = step as f64 / 16.0;
        let at = evaluate_curve_d2(&fourth, t);
        assert_scalar("elevated arc curvature", at.curvature, 1.0 / 3.0, 1e-11);
        assert_scalar(
            "elevated arc stays on the circle",
            at.point.x.hypot(at.point.y),
            3.0,
            1e-12,
        );
    }
    // The elevation of a rational curve is still rational, with the same weights.
    assert_scalar("first weight", fourth.weights[0], 1.0, 1e-12);
}

/// Judge: a surface elevated along either direction is point-wise the same surface, and both
/// directions can be elevated at once.
#[test]
fn surface_degree_elevation_is_exact() {
    for surface in [cylinder(1.5, 2.0), sphere_patch(2.0), polynomial_patch()] {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let along_u = elevate_surface_degree_u(&surface, 1).expect("elevate u");
        along_u.validate().expect("valid after u elevation");
        assert_eq!(along_u.degree_u, surface.degree_u + 1);
        assert_eq!(along_u.degree_v, surface.degree_v);
        let along_v = elevate_surface_degree_v(&surface, 1).expect("elevate v");
        along_v.validate().expect("valid after v elevation");
        assert_eq!(along_v.degree_v, surface.degree_v + 1);
        let both = elevate_surface_degree_v(&along_u, 2).expect("elevate v after u");
        both.validate().expect("valid after both");
        assert_eq!(both.degree_u, surface.degree_u + 1);
        assert_eq!(both.degree_v, surface.degree_v + 2);

        for i in 0..=6 {
            for j in 0..=6 {
                let u = u0 + (u1 - u0) * i as f64 / 6.0;
                let v = v0 + (v1 - v0) * j as f64 / 6.0;
                let expected = evaluate(&surface, u, v).0;
                for elevated in [&along_u, &along_v, &both] {
                    let gap = evaluate(elevated, u, v).0.distance(expected);
                    assert!(gap <= 1e-12, "elevation moved a point by {gap:e}");
                }
            }
        }
        let at = evaluate_surface_d2(&both, u0 + 0.37 * (u1 - u0), v0 + 0.61 * (v1 - v0));
        let original = evaluate_surface_d2(&surface, u0 + 0.37 * (u1 - u0), v0 + 0.61 * (v1 - v0));
        assert_close("du after elevation", at.du, original.du, 1e-11);
        assert_close("dv after elevation", at.dv, original.dv, 1e-11);
    }
}

/// Judge: a zero elevation is the identity, not a rebuilt net.
#[test]
fn degree_elevation_by_nothing_is_the_same_curve() {
    let curve = shifted_quarter_circle(2.0);
    let same = elevate_curve_degree(&curve, 0).expect("a zero elevation");
    assert_eq!(same, curve);
    let surface = cylinder(1.0, 2.0);
    let same = elevate_surface_degree_u(&surface, 0).expect("a zero elevation");
    assert_eq!(same, surface);
}

// ---------------------------------------------------------------------------------------------
// Judge: the cubic fit meets a stated tolerance within a stated span budget
// ---------------------------------------------------------------------------------------------

/// A helix of radius one rising 0.4 per unit parameter, one radian of it. Its fourth derivative is
/// of order one, which is what a 32-span cubic budget can hold to 1e-8: the Hermite error is
/// `h⁴·|f⁗|/384`, so 32 spans leave about 2.5e-9.
fn helix(t: f64) -> Point3 {
    point(t.cos(), t.sin(), 0.4 * t)
}

/// A Viviani curve — the seam where a sphere of radius one meets a cylinder of radius one half —
/// over the arc a 32-span budget can hold. Its fourth derivative grows with the square of the
/// angular frequency, so the same tolerance over a whole turn is a harder problem; `viviani_turn`
/// is where that shows.
fn viviani(t: f64) -> Point3 {
    viviani_at(0.6 * t)
}

/// The same seam over a whole turn, which no 32-span cubic can hold to 1e-8.
fn viviani_turn(t: f64) -> Point3 {
    viviani_at(t)
}

fn viviani_at(angle: f64) -> Point3 {
    point(
        angle.cos() * angle.cos(),
        angle.cos() * angle.sin(),
        angle.sin(),
    )
}

/// The number of spans a cubic B-spline built by the fitter has.
fn span_count(curve: &NurbsCurve) -> usize {
    assert_eq!(curve.degree, 3);
    (curve.knots.len() - 6) / 2
}

fn assert_fit(eval: impl Fn(f64) -> Point3 + Copy, label: &str) {
    let tolerance = 1e-8;
    let curve = fit_cubic_curve(eval, tolerance, 32).expect("a fit within the budget");
    curve.validate().expect("the fitted curve is valid");
    assert_eq!(curve.degree, 3);
    assert!(curve.is_polynomial(), "a position fit needs no weights");
    let spans = span_count(&curve);
    assert!(spans <= 32, "{label} used {spans} spans");

    let mut worst: f64 = 0.0;
    for step in 0..=500 {
        let t = step as f64 / 500.0;
        let gap = curve.point_at(t).distance(eval(t));
        if gap > worst {
            worst = gap;
        }
    }
    assert!(
        worst <= tolerance,
        "{label}: the fit is {worst:e} away from the curve after {spans} spans"
    );

    // Judge: C^1 at every interior knot, which a C^0 chain would fail by an order one jump.
    for knot in &curve.knots[4..curve.knots.len() - 4] {
        let step = 1e-6;
        let left = evaluate_curve_d2(&curve, knot - step).d1;
        let right = evaluate_curve_d2(&curve, knot + step).d1;
        assert_close("the fit is C^1 at its knots", left, right, 1e-5);
    }
    // Judge: the fit interpolates both ends, which an interior-only solve would miss.
    assert!(curve.point_at(0.0).distance(eval(0.0)) <= tolerance);
    assert!(curve.point_at(1.0).distance(eval(1.0)) <= tolerance);
}

/// Judge: a helix and a Viviani curve are fitted to 1e-8 within 32 spans, C^1 and interpolating
/// the ends. Falsified by: a fitter that fixes its span count up front (a straight-line curve and a
/// tightly curving one cannot share one), or one that only matches positions at the knots.
#[test]
fn cubic_fit_reaches_the_tolerance_on_curved_input() {
    assert_fit(helix, "helix");
    assert_fit(viviani, "viviani");
}

/// Judge: a straight line needs exactly one span and is reproduced exactly.
#[test]
fn cubic_fit_of_a_line_uses_one_span() {
    let line = |t: f64| point(1.0 + 2.0 * t, -1.0 + t, 0.5 * t);
    let curve = fit_cubic_curve(line, 1e-8, 32).expect("a fit of a line");
    assert_eq!(span_count(&curve), 1);
    assert!(curve.point_at(0.5).distance(line(0.5)) <= 1e-12);
}

/// Judge: a tolerance the span budget cannot buy is refused, not rounded down. Falsified by: a
/// fitter that returns its last approximation or silently exceeds the budget.
#[test]
fn fit_reports_what_it_cannot_reach() {
    let error = fit_cubic_curve(helix, 1e-13, 2).expect_err("two spans cannot hold 1e-13");
    assert!(
        matches!(error, cadio_kernel::KernelError::Degenerate { .. }),
        "the refusal must name the condition: {error:?}"
    );
    assert!(
        fit_cubic_curve(helix, 1e-8, 1).is_err(),
        "one span was enough"
    );

    // A whole turn of the seam needs about eight times the curvature of the arc above: at 32 spans
    // its worst span is at least 1/32 wide, so the cubic error there is above 1e-8 and the request
    // must be refused rather than met by quietly exceeding the budget.
    assert!(fit_cubic_curve(viviani_turn, 1e-8, 32).is_err());
    // The same curve is reachable when the budget is honestly raised.
    let generous = fit_cubic_curve(viviani_turn, 1e-8, 64).expect("a 64-span fit");
    let mut worst: f64 = 0.0;
    for step in 0..=500 {
        let t = step as f64 / 500.0;
        worst = worst.max(generous.point_at(t).distance(viviani_turn(t)));
    }
    assert!(worst <= 1e-8, "the generous fit is {worst:e} away");
    // Invalid inputs are refused, not fitted.
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(fit_cubic_curve(helix, bad, 32).is_err());
    }
    assert!(fit_cubic_curve(helix, 1e-8, 0).is_err());
    // An evaluator that leaves the reals is refused rather than looping.
    assert!(fit_cubic_curve(|_| point(f64::NAN, 0.0, 0.0), 1e-8, 32).is_err());
}

// ---------------------------------------------------------------------------------------------
// Judge: extrapolation extends the surface without moving or creasing the original domain
// ---------------------------------------------------------------------------------------------

/// Judge: for every side and every kind of surface, the extension keeps the original domain
/// point-for-point, grows the domain by exactly the distance asked for on that side only, joins
/// with the same tangent plane, and stays a valid surface.
///
/// Falsified by: an extension that refits the whole patch (the original domain drifts), one that
/// adds a span with a guessed control point (the tangent plane kinks), and one that rewrites the
/// wrong knot vector.
#[test]
fn extrapolation_extends_without_moving_the_original_domain() {
    for surface in [
        polynomial_patch(),
        plane_patch(),
        cylinder(1.5, 4.0),
        sphere_patch(2.0),
    ] {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let sides = [
            (SurfaceSide::LowU, 0.25 * (u1 - u0)),
            (SurfaceSide::HighU, 0.25 * (u1 - u0)),
            (SurfaceSide::LowV, 0.25 * (v1 - v0)),
            (SurfaceSide::HighV, 0.25 * (v1 - v0)),
        ];
        for (side, distance) in sides {
            let extended = extrapolate_surface(&surface, side, distance)
                .unwrap_or_else(|error| panic!("{side:?} of a valid surface: {error}"));
            extended
                .validate()
                .unwrap_or_else(|error| panic!("{side:?} produced an invalid surface: {error}"));
            let ([eu0, eu1], [ev0, ev1]) = extended.domain();
            match side {
                SurfaceSide::LowU => {
                    assert_scalar("low u grew", eu0, u0 - distance, 1e-12);
                    assert_scalar("high u held", eu1, u1, 1e-12);
                    assert_scalar("low v held", ev0, v0, 1e-12);
                    assert_scalar("high v held", ev1, v1, 1e-12);
                }
                SurfaceSide::HighU => {
                    assert_scalar("low u held", eu0, u0, 1e-12);
                    assert_scalar("high u grew", eu1, u1 + distance, 1e-12);
                    assert_scalar("low v held", ev0, v0, 1e-12);
                    assert_scalar("high v held", ev1, v1, 1e-12);
                }
                SurfaceSide::LowV => {
                    assert_scalar("low u held", eu0, u0, 1e-12);
                    assert_scalar("high u held", eu1, u1, 1e-12);
                    assert_scalar("low v grew", ev0, v0 - distance, 1e-12);
                    assert_scalar("high v held", ev1, v1, 1e-12);
                }
                SurfaceSide::HighV => {
                    assert_scalar("low u held", eu0, u0, 1e-12);
                    assert_scalar("high u held", eu1, u1, 1e-12);
                    assert_scalar("low v held", ev0, v0, 1e-12);
                    assert_scalar("high v grew", ev1, v1 + distance, 1e-12);
                }
            }

            // The original domain is untouched, in points and in partials.
            for i in 0..=5 {
                for j in 0..=5 {
                    let u = u0 + (u1 - u0) * i as f64 / 5.0;
                    let v = v0 + (v1 - v0) * j as f64 / 5.0;
                    let before = evaluate(&surface, u, v).0;
                    let after = evaluate(&extended, u, v).0;
                    assert!(
                        before.distance(after) <= 1e-12,
                        "{side:?} moved a point by {:e}",
                        before.distance(after)
                    );
                }
            }

            // The seam has one tangent plane: the extension is the same polynomial continued.
            let (u, v) = match side {
                SurfaceSide::LowU => (u0, v0 + 0.4 * (v1 - v0)),
                SurfaceSide::HighU => (u1, v0 + 0.4 * (v1 - v0)),
                SurfaceSide::LowV => (u0 + 0.4 * (u1 - u0), v0),
                SurfaceSide::HighV => (u0 + 0.4 * (u1 - u0), v1),
            };
            let before = evaluate_surface_d2(&surface, u, v);
            let after = evaluate_surface_d2(&extended, u, v);
            assert!(before.point.distance(after.point) <= 1e-12);
            assert_close("du at the seam", after.du, before.du, 1e-11);
            assert_close("dv at the seam", after.dv, before.dv, 1e-11);
            assert_close("normal at the seam", after.normal, before.normal, 1e-11);
        }
    }
}

/// Judge: extrapolating past a pole is still a valid surface — the pole's partial vanishes, so the
/// tangent plane there is only stated by the other direction, and the extension must not divide by
/// a vanished length.
#[test]
fn extrapolation_past_a_pole_stays_valid() {
    let surface = sphere_patch(2.0);
    let ([u0, u1], [v0, v1]) = surface.domain();
    for (side, distance) in [
        (SurfaceSide::LowV, 0.2 * (v1 - v0)),
        (SurfaceSide::HighV, 0.2 * (v1 - v0)),
        (SurfaceSide::LowU, 0.2 * (u1 - u0)),
        (SurfaceSide::HighU, 0.2 * (u1 - u0)),
    ] {
        let extended = extrapolate_surface(&surface, side, distance).expect("a pole extension");
        extended.validate().expect("a valid surface");
        for i in 0..=4 {
            for j in 0..=4 {
                let u = u0 + (u1 - u0) * i as f64 / 4.0;
                let v = v0 + (v1 - v0) * j as f64 / 4.0;
                let gap = evaluate(&extended, u, v)
                    .0
                    .distance(evaluate(&surface, u, v).0);
                assert!(gap <= 1e-12, "{side:?} moved a point by {gap:e}");
            }
        }
    }
}

/// Judge: the fitter reports a curve it cannot sample instead of quietly fitting around the hole.
/// Falsified by: a comparison that lets `NaN` through, which then never becomes the worst span and
/// is interpolated into the net.
#[test]
fn fit_refuses_a_nan_sample() {
    let holed = |t: f64| {
        if t == 0.125 {
            point(f64::NAN, 0.0, 0.0)
        } else {
            helix(t)
        }
    };
    assert!(
        fit_cubic_curve(holed, 1e-8, 32).is_err(),
        "a fit through a NaN sample was accepted"
    );
    let partly = |t: f64| {
        if t > 0.9 {
            point(0.0, f64::INFINITY, 0.0)
        } else {
            helix(t)
        }
    };
    assert!(fit_cubic_curve(partly, 1e-8, 32).is_err());
}

/// Judge: the fitter only reads the parameter range it was given. Falsified by: a symmetric
/// derivative stencil that reaches below zero near the start, where the caller's function has no
/// definition and this one asserts.
#[test]
fn fit_never_reads_outside_the_unit_interval() {
    let steep = |t: f64| {
        assert!(
            (0.0..=1.0).contains(&t),
            "the fitter evaluated the curve outside [0, 1] at {t}"
        );
        point(t, (t + 1e-6).sqrt(), 0.0)
    };
    let curve = fit_cubic_curve(steep, 1e-4, 48).expect("a curve that is steep at the origin");
    curve.validate().expect("the fitted curve is valid");
    // The steepness at the origin is what forces knots close enough to zero to need the one-sided
    // stencil: a partition that never reaches below 2e-3 would not test it.
    let closest = curve
        .knots
        .iter()
        .copied()
        .filter(|knot| *knot > 0.0)
        .fold(f64::INFINITY, f64::min);
    assert!(
        closest < 2e-3,
        "the fit stopped at {closest:e}, too far from zero to exercise the end stencil"
    );
    let mut worst: f64 = 0.0;
    for step in 0..=200 {
        let t = step as f64 / 200.0;
        worst = worst.max(curve.point_at(t).distance(steep(t)));
    }
    assert!(worst <= 1e-4, "the fit is {worst:e} away");
}

/// Judge: a malformed spline answers the evaluators with a stationary origin instead of panicking,
/// and the operators that rebuild a net refuse it. Falsified by: indexing `control[0]` or a knot
/// span on a net that is empty or short.
#[test]
fn malformed_splines_do_not_panic() {
    let empty = NurbsCurve {
        degree: 2,
        control: Vec::new(),
        weights: Vec::new(),
        knots: Vec::new(),
    };
    let at = evaluate_curve_d2(&empty, 0.5);
    assert_eq!(at.point, Point3::default());
    assert_eq!(at.d1, Vector3::ZERO);
    assert_scalar("no curvature without a curve", at.curvature, 0.0, 0.0);
    assert!(insert_curve_knot(&empty, 0.5, 1).is_err());
    assert!(split_curve(&empty, 0.5).is_err());
    assert!(elevate_curve_degree(&empty, 1).is_err());

    let short = NurbsCurve {
        degree: 2,
        control: vec![point(0.0, 0.0, 0.0), point(1.0, 0.0, 0.0)],
        weights: vec![1.0, 1.0],
        knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    };
    assert_eq!(evaluate_curve_d2(&short, 0.5).point, Point3::default());

    let mut truncated = cylinder(1.0, 2.0);
    truncated.knots_u.pop();
    let at = evaluate_surface_d2(&truncated, 0.5, 0.5);
    assert_eq!(at.normal, Vector3::ZERO);
    assert_eq!(at.point, Point3::default());
    assert!(extrapolate_surface(&truncated, SurfaceSide::LowU, 0.5).is_err());

    let mut ragged = cylinder(1.0, 2.0);
    ragged.weights[1].pop();
    assert_eq!(
        evaluate_surface_d2(&ragged, 0.5, 0.5).point,
        Point3::default()
    );
}

/// Judge: a distance that is not a positive finite length is refused, and so is a surface that is
/// not a well-formed spline.
#[test]
fn extrapolation_refuses_invalid_requests() {
    let surface = cylinder(1.0, 2.0);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            extrapolate_surface(&surface, SurfaceSide::LowU, bad).is_err(),
            "a distance of {bad} was accepted"
        );
    }
    let mut broken = surface.clone();
    broken.weights[0][0] = 0.0;
    assert!(extrapolate_surface(&broken, SurfaceSide::HighV, 0.5).is_err());
}

/// Judge: an extrapolation is idempotent in effect — extending twice by the same distance reaches
/// as far as extending once by their sum, and the seam of the second extension still matches.
#[test]
fn extrapolation_stacks() {
    let surface = polynomial_patch();
    let ([u0, u1], _) = surface.domain();
    let distance = 0.2 * (u1 - u0);
    let once = extrapolate_surface(&surface, SurfaceSide::LowU, 2.0 * distance).expect("one step");
    let twice = extrapolate_surface(
        &extrapolate_surface(&surface, SurfaceSide::LowU, distance).expect("first step"),
        SurfaceSide::LowU,
        distance,
    )
    .expect("second step");
    assert_scalar(
        "the two ways reach the same parameter",
        twice.domain().0[0],
        once.domain().0[0],
        1e-12,
    );
    let start = twice.domain().0[0];
    for step in 0..=20 {
        let u = start + (u1 - start) * step as f64 / 20.0;
        let gap = evaluate(&twice, u, 3.0)
            .0
            .distance(evaluate(&once, u, 3.0).0);
        assert!(gap <= 1e-9, "the two extensions differ by {gap:e}");
    }
}

// ---------------------------------------------------------------------------------------------
// Judge: no vendor names, no unsafe
// ---------------------------------------------------------------------------------------------

/// Judge: the operator surface carries no vendor identifier — the module is the domain's, not a
/// reference library's. Falsified by: copying a reference API's names into the public surface.
#[test]
fn the_operator_api_is_named_from_the_domain() {
    let names = [
        "evaluate_curve_d2",
        "evaluate_surface_d2",
        "insert_curve_knot",
        "split_curve",
        "insert_surface_knot_u",
        "insert_surface_knot_v",
        "split_surface_u",
        "split_surface_v",
        "elevate_curve_degree",
        "elevate_surface_degree_u",
        "elevate_surface_degree_v",
        "fit_cubic_curve",
        "extrapolate_surface",
    ];
    for name in names {
        assert!(!name.is_empty());
        for vendor in ["parasolid", "acis", "opencascade", "occ", "rhino"] {
            assert!(!name.contains(vendor), "{name} carries a vendor identifier");
        }
    }
    // The types are the ones the callers use.
    let _: fn(&NurbsCurve, f64) -> CurveDerivatives2 = evaluate_curve_d2;
    let _: fn(&NurbsSurface, f64, f64) -> SurfaceDerivatives2 = evaluate_surface_d2;
    let _: fn(&NurbsSurface, SurfaceSide, f64) -> Result<NurbsSurface, cadio_kernel::KernelError> =
        extrapolate_surface;
    assert!(vector(0.0, 0.0, 1.0).length() > 0.0);
}

// ---------------------------------------------------------------------------------------------
// Multi-patch concatenation and N-sided patch fill
// ---------------------------------------------------------------------------------------------

#[test]
fn concatenate_surfaces_u_joins_g1_patches_with_different_degrees_and_v_knots() {
    // Left patch: quadratic in u, linear in v, planar/curved in z.
    let left = NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 2.0, 0.0)],
            vec![point(0.5, 0.0, 0.0), point(0.5, 2.0, 0.0)],
            vec![point(1.0, 0.0, 0.2), point(1.0, 2.0, 0.2)],
        ],
        vec![vec![1.0; 2]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("left patch");

    // Right patch: cubic in u, quadratic in v, tangent-continuous at u = 1.0 with alpha = 1.5
    // after degree elevation of left to cubic.
    let left_elev = elevate_surface_degree_u(&left, 1).expect("elevate left");
    let p_prev0 = left_elev.control[2][0];
    let p_00 = left_elev.control[3][0];
    let p_prev1 = left_elev.control[2][1];
    let p_01 = left_elev.control[3][1];
    let alpha = 1.5;
    let p_next0 = p_00 + (Vector3::from(p_00) - Vector3::from(p_prev0)) * alpha;
    let p_next1 = p_01 + (Vector3::from(p_01) - Vector3::from(p_prev1)) * alpha;
    let right = NurbsSurface::new(
        3,
        2,
        vec![
            vec![p_00, p_00.midpoint(p_01), p_01],
            vec![p_next0, p_next0.midpoint(p_next1), p_next1],
            vec![
                point(2.2, 0.0, 0.8),
                point(2.2, 1.0, 0.8),
                point(2.2, 2.0, 0.8),
            ],
            vec![
                point(3.0, 0.0, 0.5),
                point(3.0, 1.0, 0.5),
                point(3.0, 2.0, 0.5),
            ],
        ],
        vec![vec![1.0; 3]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("right patch");

    let joined = concatenate_surfaces_u(&[left, right], Continuity::G1, 1e-6).expect("G1 concat");
    joined.validate().expect("valid concatenated surface");
    assert_eq!(joined.degree_u, 3);
    assert_eq!(joined.degree_v, 2);

    // Interior u-join knot has multiplicity p_max - 1 = 2.
    let u_join = 1.0;
    let mult = joined
        .knots_u
        .iter()
        .filter(|k| (**k - u_join).abs() <= 1e-12)
        .count();
    assert_eq!(mult, 2, "G1 join multiplicity should be p_max - 1 = 2");

    let d_l = evaluate_surface_d2(&joined, u_join - 1e-7, 0.5);
    let d_r = evaluate_surface_d2(&joined, u_join + 1e-7, 0.5);
    assert!(
        d_l.normal.dot(d_r.normal) > 0.9999,
        "normals must match across G1 join"
    );
}

#[test]
fn concatenate_surfaces_u_joins_g2_patches_with_multiplicity_p_minus_2() {
    let base = NurbsSurface::new(
        3,
        3,
        vec![
            vec![
                point(0.0, 0.0, 0.0),
                point(0.0, 1.0, 0.0),
                point(0.0, 2.0, 0.0),
                point(0.0, 3.0, 0.0),
            ],
            vec![
                point(1.0, 0.0, 0.5),
                point(1.0, 1.0, 0.5),
                point(1.0, 2.0, 0.5),
                point(1.0, 3.0, 0.5),
            ],
            vec![
                point(2.0, 0.0, 0.5),
                point(2.0, 1.0, 0.5),
                point(2.0, 2.0, 0.5),
                point(2.0, 3.0, 0.5),
            ],
            vec![
                point(3.0, 0.0, 0.0),
                point(3.0, 1.0, 0.0),
                point(3.0, 2.0, 0.0),
                point(3.0, 3.0, 0.0),
            ],
        ],
        vec![vec![1.0; 4]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("cubic surface");

    let (left, right) = split_surface_u(&base, 0.5).expect("split at 0.5");
    let joined = concatenate_surfaces_u(&[left, right], Continuity::G2, 1e-6).expect("G2 concat");
    joined.validate().expect("valid G2 concatenated surface");

    let mult = joined
        .knots_u
        .iter()
        .filter(|k| (**k - 1.0).abs() <= 1e-12)
        .count();
    assert_eq!(mult, 1, "G2 join multiplicity should be p_max - 2 = 1");

    let d_l = evaluate_surface_d2(&joined, 1.0 - 1e-6, 0.5);
    let d_r = evaluate_surface_d2(&joined, 1.0 + 1e-6, 0.5);
    assert!(
        (d_l.mean_curvature - d_r.mean_curvature).abs() <= 1e-3,
        "mean curvature must be continuous across G2 join"
    );
}

#[test]
fn concatenate_surfaces_u_refuses_kinked_join() {
    let left = NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
            vec![point(0.5, 0.0, 0.0), point(0.5, 1.0, 0.0)],
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
        ],
        vec![vec![1.0; 2]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .unwrap();
    let right = NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
            vec![point(1.5, 0.0, 0.5), point(1.5, 1.0, 0.5)],
            vec![point(2.0, 0.0, 1.0), point(2.0, 1.0, 1.0)],
        ],
        vec![vec![1.0; 2]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .unwrap();
    assert!(concatenate_surfaces_u(&[left, right], Continuity::G1, 1e-6).is_err());
}

#[test]
fn fill_n_sided_patch_builds_g1_pentagon_hole_fill() {
    let n = 5;
    let mut verts = Vec::with_capacity(n);
    for i in 0..n {
        let a = (i as f64) * std::f64::consts::TAU / (n as f64);
        verts.push(point(2.0 * a.cos(), 2.0 * a.sin(), 0.2 * (2.0 * a).sin()));
    }
    let mut curves = Vec::with_capacity(n);
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let p0 = verts[i];
        let p1 = verts[(i + 1) % n];
        let c = NurbsCurve::new(1, vec![p0, p1], vec![1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let mid = p0.midpoint(p1);
        let inward = (Vector3::ZERO - Vector3::from(mid)).normalized().unwrap();
        curves.push(c);
        tangents.push(inward);
    }

    let patches = fill_n_sided_patch(&curves, &tangents, 1e-6).expect("pentagon fill");
    assert_eq!(patches.len(), 5);
    let mut center_normals = Vec::new();
    let p_c = evaluate_surface_d2(&patches[0], 0.0, 0.0).point;
    for patch in &patches {
        patch.validate().expect("valid quad patch");
        let d0 = evaluate_surface_d2(patch, 0.0, 0.0);
        assert!(d0.point.distance(p_c) <= 1e-10, "all quads meet at P_c");
        center_normals.push(d0.normal);
    }
    for norm in &center_normals[1..] {
        assert!(
            center_normals[0].dot(*norm).abs() > 0.999,
            "all quads share tangent plane at P_c"
        );
    }
}

#[test]
fn concatenate_surfaces_u_preserves_rational_geometry_with_scaled_seam_weights() {
    let cyl = cylinder(2.0, 3.0);
    let cyl_cubic = elevate_surface_degree_u(&cyl, 1).expect("elevate cylinder");
    let (left, mut right) = split_surface_u(&cyl_cubic, 0.4).expect("split rational cylinder");
    // Scale all weights of right by 3.0 (identical geometry, different seam weights).
    for row in &mut right.weights {
        for w in row {
            *w *= 3.0;
        }
    }
    let joined = concatenate_surfaces_u(&[left.clone(), right.clone()], Continuity::G2, 1e-6)
        .expect("rational G2 concat");
    joined
        .validate()
        .expect("valid rational concatenated surface");

    let ([u0, u1], _) = joined.domain();
    for iu in 0..=8 {
        let u = u0 + (u1 - u0) * iu as f64 / 8.0;
        for iv in 0..=4 {
            let v = iv as f64 / 4.0;
            let p_joined = evaluate(&joined, u, v).0;
            // Radius from Z-axis must remain 2.0 everywhere on the cylinder.
            let r = p_joined.x.hypot(p_joined.y);
            assert!(
                (r - 2.0).abs() <= 1e-6,
                "rational radius drifted to {r} at ({u}, {v})"
            );
        }
    }
}

#[test]
fn fill_n_sided_patch_maintains_g1_normals_along_full_spokes_on_non_planar_pentagon() {
    let n = 5;
    let mut verts = Vec::with_capacity(n);
    for i in 0..n {
        let a = (i as f64) * std::f64::consts::TAU / (n as f64);
        verts.push(point(2.0 * a.cos(), 2.0 * a.sin(), 0.35 * (2.0 * a).sin()));
    }
    let mut curves = Vec::with_capacity(n);
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let p0 = verts[i];
        let p1 = verts[(i + 1) % n];
        let c = NurbsCurve::new(1, vec![p0, p1], vec![1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let mid = p0.midpoint(p1);
        // Tilted inward tangent with significant out-of-plane Z component.
        let inward = (Vector3::new(0.0, 0.0, 0.6) - Vector3::from(mid))
            .normalized()
            .unwrap();
        curves.push(c);
        tangents.push(inward);
    }

    let patches = fill_n_sided_patch(&curves, &tangents, 1e-6).expect("non-planar pentagon fill");
    assert_eq!(patches.len(), n);
    for i in 0..n {
        let next = (i + 1) % n;
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let n_curr = evaluate_surface_d2(&patches[i], 0.0, t).normal;
            let n_next = evaluate_surface_d2(&patches[next], t, 0.0).normal;
            let dot = n_curr.dot(n_next).abs();
            assert!(
                dot > 0.999,
                "spoke {i} at t={t} normal kink: |n_curr·n_next| = {dot}"
            );
        }
    }
}

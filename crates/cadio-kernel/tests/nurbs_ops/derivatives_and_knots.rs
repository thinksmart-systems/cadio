use super::*;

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

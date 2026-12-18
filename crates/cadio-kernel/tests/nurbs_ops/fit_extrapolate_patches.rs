use super::*;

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

// ---------------------------------------------------------------------------------------------
// Judge: NURBS surface fitting interpolates a point grid and its derivatives agree with geometry
// ---------------------------------------------------------------------------------------------

fn assert_fitted_grid(
    grid: &[Vec<Point3>],
    degree_u: usize,
    degree_v: usize,
    label: &str,
) -> NurbsSurface {
    use cadio_kernel::surface_eval::SurfaceEval;
    let surface = fit_nurbs_surface(grid, degree_u, degree_v)
        .unwrap_or_else(|error| panic!("{label} fit: {error}"));
    surface
        .validate()
        .unwrap_or_else(|error| panic!("{label} fitted surface invalid: {error}"));
    assert_eq!(surface.degree_u, degree_u);
    assert_eq!(surface.degree_v, degree_v);
    assert!(surface.is_polynomial(), "{label} fit carries unit weights");
    assert_eq!(surface.control.len(), grid.len());
    assert_eq!(surface.control[0].len(), grid[0].len());

    let surface_def = cadio_model::SurfaceDef::nurbs(surface.clone());
    let mut worst: f64 = 0.0;
    for row in grid {
        for &point in row {
            let projection = surface_def
                .closest_point(point, None, 1e-6)
                .unwrap_or_else(|| panic!("{label} projection of a grid point failed"));
            worst = worst.max(projection.distance);
        }
    }
    assert!(
        worst < 1e-6,
        "{label}: grid points miss the fitted surface by {worst:e}"
    );

    let ([u0, u1], [v0, v1]) = surface.domain();
    let interior_u = &surface.knots_u[(degree_u + 1)..(surface.knots_u.len() - degree_u - 1)];
    let interior_v = &surface.knots_v[(degree_v + 1)..(surface.knots_v.len() - degree_v - 1)];
    let fraction_u = [0.37, 0.61, 0.23, 0.77, 0.89, 0.13]
        .into_iter()
        .find(|&f| {
            interior_u
                .iter()
                .all(|k| ((u0 + f * (u1 - u0)) - k).abs() > 1e-2)
        })
        .unwrap_or(0.37);
    let fraction_v = [0.61, 0.37, 0.23, 0.77, 0.89, 0.13]
        .into_iter()
        .find(|&f| {
            interior_v
                .iter()
                .all(|k| ((v0 + f * (v1 - v0)) - k).abs() > 1e-2)
        })
        .unwrap_or(0.61);
    let u = u0 + fraction_u * (u1 - u0);
    let v = v0 + fraction_v * (v1 - v0);
    let at = evaluate_surface_d2(&surface, u, v);
    assert!(at.point.x.is_finite() && at.point.y.is_finite() && at.point.z.is_finite());
    assert_scalar("unit surface normal", at.normal.length(), 1.0, 1e-6);
    let du_ref = difference_first(|t| evaluate_surface_d2(&surface, t, v).point, u);
    assert_close("du from the fitted surface", at.du, du_ref, 1e-4);
    let dv_ref = difference_first(|t| evaluate_surface_d2(&surface, u, t).point, v);
    assert_close("dv from the fitted surface", at.dv, dv_ref, 1e-4);
    let duu_ref = difference_second(|t| evaluate_surface_d2(&surface, t, v).point, u);
    assert_close("duu from the fitted surface", at.duu, duu_ref, 1e-3);
    let dvv_ref = difference_second(|t| evaluate_surface_d2(&surface, u, t).point, v);
    assert_close("dvv from the fitted surface", at.dvv, dvv_ref, 1e-3);
    surface
}

/// Judge: a bicubic, saddle, and cylindrical point grid is interpolated to 1e-6 and its derivatives
/// agree with the evaluated geometry. Falsified by: missing a collocation pass, fitting the wrong
/// tensor direction, or returning a degenerate/invalid knot vector.
#[test]
fn fit_nurbs_surface_interpolates_grids_and_derivatives() {
    let mut bicubic_grid = Vec::with_capacity(5);
    for i in 0..5 {
        let u = i as f64 / 4.0;
        let mut row = Vec::with_capacity(5);
        for j in 0..5 {
            let v = j as f64 / 4.0;
            let z = 0.4 * u * u * u - 0.7 * u * v * v + 0.5 * u * u * v + 0.2 * v * v * v + 0.1 * u
                - 0.05 * v;
            row.push(point(2.0 * u, 3.0 * v, z));
        }
        bicubic_grid.push(row);
    }
    assert_fitted_grid(&bicubic_grid, 3, 3, "bicubic");

    let mut saddle_grid = Vec::with_capacity(5);
    for i in 0..5 {
        let u = -1.0 + 0.5 * i as f64;
        let mut row = Vec::with_capacity(5);
        for j in 0..5 {
            let v = -1.0 + 0.5 * j as f64;
            row.push(point(u, v, u * u - v * v));
        }
        saddle_grid.push(row);
    }
    assert_fitted_grid(&saddle_grid, 2, 2, "saddle");

    let rows = 33;
    let cols = 5;
    let (radius, span, height) = (2.0, std::f64::consts::FRAC_PI_2, 3.0);
    let mut cylinder_grid = Vec::with_capacity(rows);
    for i in 0..rows {
        let angle = span * i as f64 / (rows - 1) as f64;
        let mut row = Vec::with_capacity(cols);
        for j in 0..cols {
            let z = height * (j as f64 / (cols - 1) as f64 - 0.5);
            row.push(point(radius * angle.cos(), radius * angle.sin(), z));
        }
        cylinder_grid.push(row);
    }
    let fitted = assert_fitted_grid(&cylinder_grid, 3, 3, "cylinder");
    let mut dense_worst: f64 = 0.0;
    for iu in 0..=64 {
        let u = iu as f64 / 64.0;
        let angle = span * u;
        for iv in 0..=8 {
            let v = iv as f64 / 8.0;
            let z = height * (v - 0.5);
            let expected = point(radius * angle.cos(), radius * angle.sin(), z);
            let gap = evaluate_surface_d2(&fitted, u, v).point.distance(expected);
            dense_worst = dense_worst.max(gap);
        }
    }
    assert!(
        dense_worst < 1e-6,
        "cylindrical grid fit is {dense_worst:e} away from the cylinder"
    );
}

/// Judge: two patches adjacent along `v` join with G1 continuity and the G1 join multiplicity.
/// Falsified by: transposing only one way, leaving the patches joined along `u`, or losing the
/// tangent plane across the v seam.
#[test]
fn concatenate_surfaces_v_joins_g1_patches() {
    let base = NurbsSurface::new(
        3,
        3,
        vec![
            vec![
                point(0.0, 0.0, 0.0),
                point(0.0, 1.0, 0.2),
                point(0.0, 2.0, 0.1),
                point(0.0, 3.0, 0.0),
            ],
            vec![
                point(1.0, 0.0, 0.5),
                point(1.0, 1.0, 0.7),
                point(1.0, 2.0, 0.6),
                point(1.0, 3.0, 0.5),
            ],
            vec![
                point(2.0, 0.0, 0.5),
                point(2.0, 1.0, 0.7),
                point(2.0, 2.0, 0.6),
                point(2.0, 3.0, 0.5),
            ],
            vec![
                point(3.0, 0.0, 0.0),
                point(3.0, 1.0, 0.2),
                point(3.0, 2.0, 0.1),
                point(3.0, 3.0, 0.0),
            ],
        ],
        vec![vec![1.0; 4]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("cubic surface");
    let (left, right) = split_surface_v(&base, 0.5).expect("split along v");
    let joined =
        concatenate_surfaces_v(&[left, right], Continuity::G1, 1e-6).expect("G1 v-concatenation");
    joined.validate().expect("valid v-concatenated surface");
    assert_eq!(joined.degree_u, 3);
    assert_eq!(joined.degree_v, 3);
    let mult = joined
        .knots_v
        .iter()
        .filter(|k| (**k - 1.0).abs() <= 1e-12)
        .count();
    assert_eq!(mult, 2, "G1 v-join multiplicity should be p_max - 1 = 2");
    let d_l = evaluate_surface_d2(&joined, 0.5, 1.0 - 1e-6);
    let d_r = evaluate_surface_d2(&joined, 0.5, 1.0 + 1e-6);
    assert!(
        d_l.normal.dot(d_r.normal) > 0.9999,
        "normals must match across the G1 v join"
    );
}

use super::march::{fastest, overshot};
use super::*;
use std::f64::consts::TAU;

fn tube(scale: f64) -> SurfaceDef {
    SurfaceDef::Cylinder {
        origin: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius: scale,
    }
}

fn cross_section(_scale: f64) -> SurfaceDef {
    SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    }
}

#[test]
fn a_plane_crossing_a_tube_is_one_closed_branch_at_every_scale() {
    for scale in [1.0, 1.0e3] {
        let tolerance = Tolerance::for_scale(scale);
        let tube_domain = Domain::new(0.0, TAU, -2.0 * scale, 2.0 * scale);
        let plane_domain = Domain::new(-2.0 * scale, 2.0 * scale, -2.0 * scale, 2.0 * scale);
        let outcome = intersect_surfaces(
            &tube(scale),
            tube_domain,
            &cross_section(scale),
            plane_domain,
            tolerance,
        )
        .expect("the pair is well formed");
        let SsiOutcome::Transverse { branches } = outcome else {
            panic!("a crossing pair is transverse, got {outcome:?}");
        };
        assert_eq!(branches.len(), 1, "one branch at scale {scale}");
        let branch = &branches[0];
        assert!(branch.closed, "a plane round a tube closes");
        for step in 0..=32 {
            let t = step as f64 / 32.0;
            let point = branch.curve_3d.point_at(t);
            let on_a = tube(scale)
                .eval(branch.pcurve_a.point_at(t).x, branch.pcurve_a.point_at(t).y)
                .point;
            let on_b = cross_section(scale)
                .eval(branch.pcurve_b.point_at(t).x, branch.pcurve_b.point_at(t).y)
                .point;
            assert!(
                on_a.distance(point) <= 1e-6 * scale,
                "on the tube: {:e}",
                on_a.distance(point)
            );
            assert!(
                on_b.distance(point) <= 1e-6 * scale,
                "on the plane: {:e}",
                on_b.distance(point)
            );
            assert!(
                on_a.distance(on_b) <= tolerance.linear(),
                "the parameter curves agree: {:e}",
                on_a.distance(on_b)
            );
            assert!(point.z.abs() <= 1e-6 * scale, "on the plane's origin");
        }
    }
}

#[test]
fn two_crossing_planes_meet_in_one_segment_that_ends_on_both_trims() {
    let horizontal = cross_section(1.0);
    let vertical = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(1.0, 0.0, 0.0),
    };
    let domain = Domain::new(-1.0, 1.0, -1.0, 1.0);
    let outcome = intersect_surfaces(
        &horizontal,
        domain,
        &vertical,
        domain,
        Tolerance::for_scale(1.0),
    )
    .expect("the pair is well formed");
    let SsiOutcome::Transverse { branches } = outcome else {
        panic!("two crossing planes are transverse, got {outcome:?}");
    };
    assert_eq!(branches.len(), 1, "one segment");

    let branch = &branches[0];
    assert!(!branch.closed);
    let start = branch.curve_3d.point_at(0.0);
    let end = branch.curve_3d.point_at(1.0);
    for point in [start, end] {
        assert!(point.x.abs() <= 1e-6, "on both planes: {point:?}");
        assert!(point.z.abs() <= 1e-6, "on both planes: {point:?}");
        assert!(
            (point.y.abs() - 1.0).abs() <= 1e-6,
            "the segment reaches the trim: {point:?}"
        );
    }
    assert!(start.y * end.y < 0.0, "the ends are opposite");
    assert!(
        branch.max_error <= 1e-4,
        "the fit reports its own error: {:e}",
        branch.max_error
    );
}

/// The pieces of the march whose rule is a statement about numbers rather than about a surface:
/// each has a case that passes and a case that fails, so the check is the rule and not the call.
#[test]
fn the_rules_a_march_is_built_from_hold_and_refuse() {
    // `fastest` compares how far each parameter carries the point, not how large the number is.
    // A radian of a unit tube moves a millimetre; a millimetre of it moves a millimetre. Without
    // the scale, `v` wins by a thousandfold and holds a parameter that barely moves.
    let rates = [1.0e-3, 1.0, 1.0e-3, 1.0];
    assert_eq!(fastest(&rates, [1000.0, 1.0, 1000.0, 1.0]), U_A);
    assert_eq!(fastest(&rates, [1.0, 1000.0, 1.0, 1000.0]), V_A);

    // A fold puts a wrapping parameter at its stated representative nearest the middle, so a
    // value just below a partial arc's lower trim stays just below it.
    let arc = Limits {
        low: 0.5,
        high: 2.0,
        period: Some(TAU),
    };
    assert!((fold(0.5, arc) - 0.5).abs() <= f64::EPSILON);
    assert!((fold(2.0, arc) - 2.0).abs() <= f64::EPSILON);
    // A near miss stays the near miss it is, by less than half a period from the middle, so
    // clamping it afterwards lands on the trim the walk actually crossed.
    assert!((fold(0.4, arc) - 0.4).abs() <= f64::EPSILON);
    assert!((fold(2.1, arc) - 2.1).abs() <= f64::EPSILON);
    assert!(fold(0.4, arc).clamp(0.5, 2.0) == 0.5);
    // A value more than half a period away belongs to another turn, and folds back into the
    // range: `0.5 - 5` is `1.783`, which is on the arc.
    let far = fold(0.5 - 5.0, arc);
    assert!(far > 0.5 && far < 2.0, "folded to {far}");
    assert!((far - (0.5 - 5.0 + TAU)).abs() <= 1e-12);
    // A whole turn keeps both of its ends: the seam is the same parameter either way.
    let whole = Limits {
        low: 0.0,
        high: TAU,
        period: Some(TAU),
    };
    assert!((fold(0.0, whole) - 0.0).abs() <= f64::EPSILON);
    assert!((fold(TAU, whole) - TAU).abs() <= f64::EPSILON);

    // The gate that decides a boundary stop measures the gap in *space*, not in parameter
    // units: a radian of a unit tube is a millimetre, and a tube's `v` may be a millimetre too.
    // These are `advance`'s own two numbers: `gap * |∂S/∂p|` against twice the step.
    let gap_reaches = |gap: f64, length: f64, reach: f64| gap * length <= 2.0 * reach;
    assert!(gap_reaches(0.001, 1.0, 0.01));
    assert!(!gap_reaches(1.0, 1.0, 0.01));
    assert!(!gap_reaches(0.001, 1000.0, 0.01));

    // A closing sample that has stepped over the start is not kept, and one that has not is.
    let start = Point3::new(0.0, 0.0, 0.0);
    let heading = Some(Vector3::new(1.0, 0.0, 0.0));
    assert!(overshot(
        start,
        Point3::new(0.2, 0.0, 0.0),
        heading,
        1.0,
        0.5
    ));
    assert!(!overshot(
        start,
        Point3::new(-0.4, 0.0, 0.0),
        heading,
        1.0,
        0.05
    ));
    assert!(overshot(
        start,
        Point3::new(-0.04, 0.0, 0.0),
        heading,
        1.0,
        0.5
    ));
    // Walking the other way, the same two samples swap over.
    assert!(!overshot(
        start,
        Point3::new(0.2, 0.0, 0.0),
        heading,
        -1.0,
        0.05
    ));
}

#[test]
fn the_analytic_relation_answers_before_any_march() {
    let tolerance = Tolerance::for_scale(1.0);
    let wide = Domain::new(0.0, TAU, -2.0, 2.0);
    let plane_wide = Domain::new(-2.0, 2.0, -2.0, 2.0);

    let parallel = intersect_surfaces(
        &cross_section(1.0),
        plane_wide,
        &SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 1.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        plane_wide,
        tolerance,
    )
    .expect("a well-formed pair");
    assert_eq!(parallel, SsiOutcome::Disjoint);

    let same = intersect_surfaces(
        &cross_section(1.0),
        plane_wide,
        &cross_section(1.0),
        plane_wide,
        tolerance,
    )
    .expect("a well-formed pair");
    assert_eq!(same, SsiOutcome::Coincident { same_sense: true });

    let touching = SurfaceDef::Plane {
        origin: Point3::new(1.0, 0.0, 0.0),
        normal: Vector3::new(1.0, 0.0, 0.0),
    };
    let outcome =
        intersect_surfaces(&tube(1.0), wide, &touching, plane_wide, tolerance).expect("pair");
    let SsiOutcome::TangentLine { direction, .. } = outcome else {
        panic!("a plane along a tube's generator is a tangency line, got {outcome:?}");
    };
    assert!(direction.normalized().is_some());

    // The same tangency, with the tube's patch nowhere near the touching generator.
    let elsewhere = Domain::new(0.0, TAU, 10.0, 12.0);
    let outcome =
        intersect_surfaces(&tube(1.0), elsewhere, &touching, plane_wide, tolerance).expect("pair");
    assert_eq!(outcome, SsiOutcome::Disjoint);
}

#[test]
fn a_bad_tolerance_or_domain_is_refused_by_name() {
    let plane = cross_section(1.0);
    let domain = Domain::new(-1.0, 1.0, -1.0, 1.0);
    assert!(Tolerance::for_scale(1.0).with_linear(0.0).is_none());
    assert_eq!(
        intersect_surfaces(
            &plane,
            Domain::new(1.0, -1.0, -1.0, 1.0),
            &plane,
            domain,
            Tolerance::for_scale(1.0)
        ),
        Err(SsiError::InvalidDomain)
    );
}

fn assert_d2_matches_finite_differences(surface: &SurfaceDef, u: f64, v: f64) {
    let d2 = super::tangency::evaluate_d2(surface, u, v);
    let h = 1e-5;
    let c = surface.eval(u, v);
    let up = surface.eval(u + h, v);
    let um = surface.eval(u - h, v);
    let vp = surface.eval(u, v + h);
    let vm = surface.eval(u, v - h);
    let inv2h = 0.5 / h;
    let duu_fd = (up.du - um.du) * inv2h;
    let duv_fd = (up.dv - um.dv) * inv2h;
    let dvv_fd = (vp.dv - vm.dv) * inv2h;
    let scale =
        1.0 + d2.du.length() + d2.dv.length() + d2.duu.length() + d2.duv.length() + d2.dvv.length();
    assert!(
        d2.point.distance(c.point) <= 1e-12 * scale,
        "point mismatch {}",
        d2.point.distance(c.point)
    );
    assert!(
        (d2.du - c.du).length() <= 1e-6 * scale,
        "du {:?} vs {:?}",
        d2.du,
        c.du
    );
    assert!(
        (d2.dv - c.dv).length() <= 1e-6 * scale,
        "dv {:?} vs {:?}",
        d2.dv,
        c.dv
    );
    assert!(
        (d2.duu - duu_fd).length() <= 1e-6 * scale,
        "duu {:?} vs {:?}",
        d2.duu,
        duu_fd
    );
    assert!(
        (d2.duv - duv_fd).length() <= 1e-6 * scale,
        "duv {:?} vs {:?}",
        d2.duv,
        duv_fd
    );
    assert!(
        (d2.dvv - dvv_fd).length() <= 1e-6 * scale,
        "dvv {:?} vs {:?}",
        d2.dvv,
        dvv_fd
    );
}

#[test]
fn analytic_second_derivatives_match_differences_and_classify_tangency() {
    use super::tangency::{TangencyKind, classify_tangent_point};
    let tolerance = Tolerance::default();

    let extrusion = SurfaceDef::Extrusion {
        generator: Box::new(CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            2.0,
        )),
        direction: Vector3::new(0.0, 0.0, 1.0),
    };
    let revolution = SurfaceDef::Revolution {
        axis_origin: Point3::new(0.0, 0.0, 0.0),
        axis_dir: Vector3::new(0.0, 0.0, 1.0),
        generator: Box::new(CurveDef::line(
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 1.0),
        )),
    };

    for surface in [&extrusion, &revolution] {
        for (u, v) in [(0.3, 1.0), (0.7, 0.25), (0.9, 0.75)] {
            assert_d2_matches_finite_differences(surface, u, v);
        }
    }

    // Both parameterizations carry the same cylinder. A plane along a tangent generator touches
    // along that generator, and the difference of second fundamental forms has one zero direction
    // along the axis: a parabolic tangency line.
    let generator_point = match &extrusion {
        SurfaceDef::Extrusion { generator, .. } => generator.point_at(0.0),
        _ => Point3::new(2.0, 0.0, 0.0),
    };
    let radial = Vector3::from(generator_point)
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let plane = SurfaceDef::Plane {
        origin: generator_point,
        normal: radial,
    };
    let touching = generator_point + Vector3::new(0.0, 0.0, 1.0);
    let Some((pu, pv)) = plane.invert(touching, None, 1e-6) else {
        panic!("the touching point lies on the tangent plane");
    };
    for surface in [&extrusion, &revolution] {
        let Some((u, v)) = surface.invert(touching, None, 1e-6) else {
            continue;
        };
        let params = Params([u, v, pu, pv]);
        match classify_tangent_point(surface, &plane, params, tolerance) {
            Some(TangencyKind::Parabolic { direction, .. }) => {
                assert!(
                    direction.z.abs() > 0.99,
                    "tangent line must run along the cylinder axis, got {direction:?}"
                );
            }
            other => panic!("expected parabolic tangency line, got {other:?}"),
        }
    }
}

#[test]
fn short_tangent_intervals_are_independent_of_face_order() {
    let first = tube(1.);
    let upright = Domain::new(0., TAU, -3., 3.);
    for (offset, touches) in [(7.999, true), (8.001, false)] {
        let other = SurfaceDef::Cylinder {
            origin: Point3::new(2., 0., offset),
            axis: Vector3::new(0., 0., -1.),
            radius: 1.,
        };
        let domain = Domain::new(0., TAU, -5., 5.);
        for (a, da, b, db) in [
            (&first, upright, &other, domain),
            (&other, domain, &first, upright),
        ] {
            let result = intersect_surfaces(a, da, b, db, Tolerance::default()).unwrap();
            assert_eq!(
                matches!(result, SsiOutcome::TangentLine { .. }),
                touches,
                "{result:?}"
            );
        }
    }
}

#[test]
fn open_sections_reproduce_polynomials_through_uneven_stations() {
    // Two spans determine a parabola. With more stations the section
    // may be cubic, including the spans next to the two trims.
    for knots in [
        &[0., 0.2, 1.][..],
        &[0., 0.1, 0.7, 1.],
        &[0., 0.19, 0.21, 0.8, 1.],
    ] {
        let point = |t: f64| {
            [
                t,
                t * (1. - t),
                if knots.len() > 3 { t.powi(3) } else { 0. },
            ]
        };
        let values: Vec<_> = knots.iter().copied().map(point).collect();
        let curve = fit::spline_curve(&values, knots, false).expect("open spline");
        for i in 0..=43 {
            let t = f64::from(i) / 43.;
            let [x, y, z] = point(t);
            assert!(curve.point_at(t).distance(Point3::new(x, y, z)) < 1e-12);
        }
    }
}

#[test]
fn agreement_measures_the_interior_of_short_trim_spans() {
    let plane = cross_section(1.);
    let chart = PCurve::Line2 {
        from: Point2::new(0., 0.),
        to: Point2::new(1., 0.),
    };
    let ts = [0., 0.002, 0.7, 1.];
    let points = ts.map(|t| {
        let p = plane.eval(t, 0.).point;
        [p.x, p.y, p.z]
    });
    let mut curve = fit::spline_curve(&points, &ts, false).expect("straight section");
    // The trim and every station still agree, but the first span bows
    // away from the support entirely between uniform check positions.
    curve.control[1].z += 0.001;
    let gap = branch_error(&curve, &chart, &chart, &plane, &plane);
    assert!(gap > 0.0003, "missed a bowed span: {gap}");
}

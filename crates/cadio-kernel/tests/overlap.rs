//! Two surfaces, and the relation between them, at every size a model may state.
//!
//! Each pair is read with its arguments in both orders, at a millimetre, a metre and a ten-metre
//! part, and each tangency or coincidence is falsified by moving the pair ten tolerances, so an
//! answer that only holds because the numbers were exact is not what these tests accept.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::overlap::{SurfaceRelation, classify_surfaces};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_model::{CurveDef, NurbsSurface, Point3, SurfaceDef, Tolerance, Vector3};

const SCALES: [f64; 3] = [1e-3, 1.0, 1e4];

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

/// A direction off every world axis, so an orientation bug cannot hide behind an axis.
fn axis() -> Vector3 {
    vector(1.0, 2.0, 3.0).normalized().expect("a direction")
}

fn normal() -> Vector3 {
    vector(1.0, -2.0, 0.5).normalized().expect("a direction")
}

fn other_direction() -> Vector3 {
    vector(-2.0, 1.0, 0.5).normalized().expect("a direction")
}

fn check_both_orders(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: Tolerance,
    expected: SurfaceRelation,
) {
    check_one(a, b, tolerance, expected, "the pair in order");
    check_one(b, a, tolerance, expected, "the pair in reverse order");
}

fn check_one(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: Tolerance,
    expected: SurfaceRelation,
    context: &str,
) {
    let actual = classify_surfaces(a, b, tolerance)
        .unwrap_or_else(|| panic!("{context}: expected {expected:?}, got None"));
    // A tangency carries a point and a direction, and the two orders compute them by different
    // arithmetic: they agree when they state the same place, not when the floats are identical.
    let same = match (actual, expected) {
        (SurfaceRelation::Disjoint, SurfaceRelation::Disjoint)
        | (SurfaceRelation::Transverse, SurfaceRelation::Transverse) => true,
        (
            SurfaceRelation::Coincident { same_sense: left },
            SurfaceRelation::Coincident { same_sense: right },
        ) => left == right,
        (
            SurfaceRelation::TangentPoint {
                point: left_point,
                normal: left_normal,
            },
            SurfaceRelation::TangentPoint {
                point: right_point,
                normal: right_normal,
            },
        ) => {
            left_point.distance(right_point) <= tolerance.linear()
                && left_normal.dot(right_normal) >= 1.0 - 1e-9
        }
        (
            SurfaceRelation::TangentLine {
                origin: left_origin,
                direction: left_direction,
            },
            SurfaceRelation::TangentLine {
                origin: right_origin,
                direction: right_direction,
            },
        ) => {
            left_origin.distance(right_origin) <= tolerance.linear()
                && left_direction.dot(right_direction).abs() >= 1.0 - 1e-9
        }
        _ => false,
    };
    assert!(same, "{context}: expected {expected:?}, got {actual:?}");
}

#[test]
fn planes_are_the_same_one_cross_or_miss() {
    for scale in SCALES {
        let tolerance = Tolerance::for_scale(scale);
        let n = normal();
        let origin = point(0.3 * scale, -0.2 * scale, 0.5 * scale);
        let plane = SurfaceDef::plane(origin, n);

        let same = SurfaceDef::plane(origin, n);
        check_both_orders(
            &plane,
            &same,
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        let opposite = SurfaceDef::plane(origin, n * -1.0);
        check_both_orders(
            &plane,
            &opposite,
            tolerance,
            SurfaceRelation::Coincident { same_sense: false },
        );

        // Half a tolerance of offset is still the same plane; ten is a different one.
        let within = SurfaceDef::plane(origin + n * (0.5 * tolerance.linear()), n);
        check_both_orders(
            &plane,
            &within,
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        let apart = SurfaceDef::plane(origin + n * (10.0 * tolerance.linear()), n);
        check_both_orders(&plane, &apart, tolerance, SurfaceRelation::Disjoint);

        // Any other direction crosses it in a line.
        let crossing = SurfaceDef::plane(origin, other_direction());
        check_both_orders(&plane, &crossing, tolerance, SurfaceRelation::Transverse);
    }
}

#[test]
fn a_plane_meets_a_cylinder_along_a_circle_two_lines_a_line_or_not_at_all() {
    for scale in SCALES {
        let tolerance = Tolerance::for_scale(scale);
        let radius = 0.5 * scale;
        let origin = point(0.1 * scale, -0.4 * scale, 0.2 * scale);
        let direction = axis();
        let tube = SurfaceDef::cylinder(origin, direction, radius);
        let (right, _) = CurveDef::basis(direction);

        // Square to the axis: a circle, wherever the plane sits.
        let square = SurfaceDef::plane(origin + direction * (3.0 * radius), direction);
        check_both_orders(&square, &tube, tolerance, SurfaceRelation::Transverse);

        // Parallel to the axis: through the middle it cuts two lines, exactly tangent it touches
        // along one, and clear of the tube it misses.
        let through = SurfaceDef::plane(origin, right);
        check_both_orders(&through, &tube, tolerance, SurfaceRelation::Transverse);
        let inside =
            SurfaceDef::plane(origin + right * (radius - 10.0 * tolerance.linear()), right);
        check_both_orders(&inside, &tube, tolerance, SurfaceRelation::Transverse);

        let tangent = SurfaceDef::plane(origin + right * radius, right);
        let relation = classify_surfaces(&tangent, &tube, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentLine {
            origin: contact,
            direction: along,
        } = relation
        else {
            panic!("expected a tangency line, got {relation:?}");
        };
        let offset = contact - origin;
        let across = offset - direction * offset.dot(direction);
        assert!((across.length() - radius).abs() <= 1e-9 * scale);
        assert!(((contact - (origin + right * radius)).length()) <= 1e-9 * scale);
        assert!((along.dot(direction).abs() - 1.0).abs() <= 1e-9);
        check_both_orders(&tangent, &tube, tolerance, relation);

        let clear = SurfaceDef::plane(origin + right * (radius + 10.0 * tolerance.linear()), right);
        check_both_orders(&clear, &tube, tolerance, SurfaceRelation::Disjoint);

        // Oblique: every generator is crossed once, so the plane always cuts an ellipse.
        let oblique = SurfaceDef::plane(
            origin,
            (direction + right).normalized().expect("a direction"),
        );
        check_both_orders(&oblique, &tube, tolerance, SurfaceRelation::Transverse);
    }
}

#[test]
fn a_plane_meets_a_sphere_in_a_circle_a_point_or_not_at_all() {
    for scale in SCALES {
        let tolerance = Tolerance::for_scale(scale);
        let radius = 0.75 * scale;
        let centre = point(0.3 * scale, 0.4 * scale, -0.1 * scale);
        let ball = SurfaceDef::sphere(centre, radius);
        let n = normal();

        check_both_orders(
            &SurfaceDef::plane(centre, n),
            &ball,
            tolerance,
            SurfaceRelation::Transverse,
        );
        check_both_orders(
            &SurfaceDef::plane(centre + n * (radius - 10.0 * tolerance.linear()), n),
            &ball,
            tolerance,
            SurfaceRelation::Transverse,
        );

        let tangent = SurfaceDef::plane(centre + n * radius, n);
        let relation = classify_surfaces(&tangent, &ball, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentPoint {
            point: contact,
            normal: at_contact,
        } = relation
        else {
            panic!("expected a tangency point, got {relation:?}");
        };
        assert!((contact.distance(centre) - radius).abs() <= 1e-9 * scale);
        assert!(
            (contact - centre)
                .normalized()
                .expect("a direction")
                .dot(at_contact)
                >= 1.0 - 1e-9
        );
        check_both_orders(&tangent, &ball, tolerance, relation);

        let clear = SurfaceDef::plane(centre + n * (radius + 10.0 * tolerance.linear()), n);
        check_both_orders(&clear, &ball, tolerance, SurfaceRelation::Disjoint);
    }
}

#[test]
fn two_cylinders_are_one_tangent_or_apart() {
    for scale in SCALES {
        let tolerance = Tolerance::for_scale(scale);
        let radius = 0.5 * scale;
        let origin = point(0.1 * scale, -0.4 * scale, 0.2 * scale);
        let direction = axis();
        let tube = SurfaceDef::cylinder(origin, direction, radius);

        // Coaxial: the same tube, or a different radius that never meets it.
        let same = SurfaceDef::cylinder(origin + direction * (3.0 * scale), direction, radius);
        check_both_orders(
            &tube,
            &same,
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        let reversed = SurfaceDef::cylinder(origin, direction * -1.0, radius);
        check_both_orders(
            &tube,
            &reversed,
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        // The sense the relation states is the one the two evaluators give at the same point.
        let shared = tube.eval(0.7, 3.0 * scale);
        let (u, v) = reversed
            .invert(shared.point, None, 1e-9 * scale)
            .expect("a point of the tube inverts on the same tube");
        assert!(shared.normal.dot(reversed.eval(u, v).normal) > 1.0 - 1e-9);
        let thicker = SurfaceDef::cylinder(origin, direction, radius + 10.0 * tolerance.linear());
        check_both_orders(&tube, &thicker, tolerance, SurfaceRelation::Disjoint);

        // Parallel axes side by side: a gap, two crossing lines, or one touching line.
        let (right, up) = CurveDef::basis(direction);
        let apart =
            |distance: f64| SurfaceDef::cylinder(origin + right * distance, direction, radius);
        check_both_orders(
            &tube,
            &apart(2.0 * radius + 10.0 * tolerance.linear()),
            tolerance,
            SurfaceRelation::Disjoint,
        );
        check_both_orders(
            &tube,
            &apart(2.0 * radius - 10.0 * tolerance.linear()),
            tolerance,
            SurfaceRelation::Transverse,
        );
        let tangent = apart(2.0 * radius);
        let relation = classify_surfaces(&tube, &tangent, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentLine {
            origin: contact,
            direction: along,
        } = relation
        else {
            panic!("expected a tangency line, got {relation:?}");
        };
        assert!((along.dot(direction).abs() - 1.0).abs() <= 1e-9);
        let offset = contact - origin;
        let across = offset - direction * offset.dot(direction);
        assert!((across.length() - radius).abs() <= 1e-9 * scale);
        check_both_orders(&tube, &tangent, tolerance, relation);

        // One tube inside another, touching from within.
        let outer = SurfaceDef::cylinder(origin, direction, 2.0 * radius);
        let inner = SurfaceDef::cylinder(origin + right * radius, direction, radius);
        let relation = classify_surfaces(&outer, &inner, tolerance).expect("a classified pair");
        assert!(
            matches!(relation, SurfaceRelation::TangentLine { .. }),
            "expected an internal tangency, got {relation:?}"
        );
        check_both_orders(&outer, &inner, tolerance, relation);

        // Skew axes: how close the two lines come decides. At exactly the two radii the tubes
        // touch at one point, and one point off either way is a gap or a crossing.
        let clear = SurfaceDef::cylinder(origin + up * (3.0 * radius), right, radius);
        check_both_orders(&tube, &clear, tolerance, SurfaceRelation::Disjoint);
        let crossing = SurfaceDef::cylinder(origin + up * (0.5 * radius), right, radius);
        check_both_orders(&tube, &crossing, tolerance, SurfaceRelation::Transverse);
        check_both_orders(
            &tube,
            &SurfaceDef::cylinder(
                origin + up * (2.0 * radius + 10.0 * tolerance.linear()),
                right,
                radius,
            ),
            tolerance,
            SurfaceRelation::Disjoint,
        );
        check_both_orders(
            &tube,
            &SurfaceDef::cylinder(
                origin + up * (2.0 * radius - 10.0 * tolerance.linear()),
                right,
                radius,
            ),
            tolerance,
            SurfaceRelation::Transverse,
        );
        let skew = SurfaceDef::cylinder(origin + up * (2.0 * radius), right, radius);
        let relation = classify_surfaces(&tube, &skew, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentPoint {
            point: contact,
            normal: at_contact,
        } = relation
        else {
            panic!("expected a point tangency, got {relation:?}");
        };
        // Both tubes are one radius from the contact, and each states it outward from its axis.
        let on_tube = contact - origin;
        assert!((on_tube.length() - radius).abs() <= 1e-9 * scale);
        let on_skew = contact - (origin + up * (2.0 * radius));
        assert!((on_skew.length() - radius).abs() <= 1e-9 * scale);
        assert!((at_contact.dot(on_skew.normalized().expect("a direction"))).abs() > 1.0 - 1e-9);
        check_both_orders(&tube, &skew, tolerance, relation);

        // Parallel axes that are offset along the axis: the touching line is the same line, so
        // the point it is stated at does not depend on which tube came first.
        let offset_tangent = SurfaceDef::cylinder(
            origin + right * (2.0 * radius) + direction * (3.0 * scale),
            direction,
            radius,
        );
        let relation =
            classify_surfaces(&tube, &offset_tangent, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentLine {
            origin: contact,
            direction: along,
        } = relation
        else {
            panic!("expected a tangency line, got {relation:?}");
        };
        assert!((along.dot(direction).abs() - 1.0).abs() <= 1e-9);
        // The stated point is the one on the line closest to the world origin.
        assert!(Vector3::from(contact).dot(direction).abs() <= 1e-9 * scale);
        let on_tube = contact - origin;
        let across = on_tube - direction * on_tube.dot(direction);
        assert!((across.length() - radius).abs() <= 1e-9 * scale);
        check_both_orders(&tube, &offset_tangent, tolerance, relation);
    }
}

#[test]
fn two_spheres_are_one_tangent_or_apart() {
    for scale in SCALES {
        let tolerance = Tolerance::for_scale(scale);
        let radius = 0.75 * scale;
        let centre = point(0.3 * scale, 0.4 * scale, -0.1 * scale);
        let ball = SurfaceDef::sphere(centre, radius);
        let direction = vector(1.0, 1.0, 1.0).normalized().expect("a direction");

        check_both_orders(
            &ball,
            &SurfaceDef::sphere(centre, radius),
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        check_both_orders(
            &ball,
            &SurfaceDef::sphere(centre, radius + 10.0 * tolerance.linear()),
            tolerance,
            SurfaceRelation::Disjoint,
        );
        check_both_orders(
            &ball,
            &SurfaceDef::sphere(centre + direction * (1.2 * radius), radius),
            tolerance,
            SurfaceRelation::Transverse,
        );
        check_both_orders(
            &ball,
            &SurfaceDef::sphere(centre + direction * (3.0 * radius), radius),
            tolerance,
            SurfaceRelation::Disjoint,
        );

        // External tangency: the far side of each ball meets the far side of the other.
        let outside = SurfaceDef::sphere(centre + direction * (2.0 * radius), radius);
        let relation = classify_surfaces(&ball, &outside, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentPoint {
            point: contact,
            normal: at_contact,
        } = relation
        else {
            panic!("expected a tangency point, got {relation:?}");
        };
        assert!((contact - (centre + direction * radius)).length() <= 1e-9 * scale);
        assert!(at_contact.dot(direction).abs() >= 1.0 - 1e-9);
        check_both_orders(&ball, &outside, tolerance, relation);

        // Internal tangency: a small ball inside the big one, touching its wall.
        let inside = SurfaceDef::sphere(centre + direction * (0.5 * radius), 0.5 * radius);
        let relation = classify_surfaces(&ball, &inside, tolerance).expect("a classified pair");
        let SurfaceRelation::TangentPoint { point: contact, .. } = relation else {
            panic!("expected a tangency point, got {relation:?}");
        };
        assert!((contact - (centre + direction * radius)).length() <= 1e-9 * scale);
        check_both_orders(&ball, &inside, tolerance, relation);
    }
}

#[test]
fn two_coaxial_cones_are_one_cross_or_are_refused() {
    for scale in SCALES {
        let tolerance = Tolerance::for_scale(scale);
        let apex = point(-0.2 * scale, 0.1 * scale, 0.4 * scale);
        let direction = axis();
        let cone = SurfaceDef::cone(apex, direction, 0.5);

        check_both_orders(
            &cone,
            &SurfaceDef::cone(apex, direction, 0.5),
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        // The same surface stated about the opposed axis and the opposed slope. The evaluator's
        // normal is outward on both nappes, so the two statements share a sense at every point.
        let reversed = SurfaceDef::cone(apex, direction * -1.0, -0.5);
        check_both_orders(
            &cone,
            &reversed,
            tolerance,
            SurfaceRelation::Coincident { same_sense: true },
        );
        let shared = cone.eval(1.1, 0.6 * scale);
        let (u, v) = reversed
            .invert(shared.point, None, 1e-9 * scale)
            .expect("a point of the cone inverts on the same cone");
        assert!(shared.normal.dot(reversed.eval(u, v).normal) > 1.0 - 1e-9);

        // Same slope, an apex moved along the axis: parallel generators never meet.
        let shifted = SurfaceDef::cone(apex + direction * scale, direction, 0.5);
        check_both_orders(&cone, &shifted, tolerance, SurfaceRelation::Disjoint);
        // Half an angular tolerance of slope is still the same stated slope.
        let within = SurfaceDef::cone(
            apex + direction * scale,
            direction,
            0.5 + 0.5 * tolerance.angular(),
        );
        check_both_orders(&cone, &within, tolerance, SurfaceRelation::Disjoint);
        // Ten angular tolerances of slope is another cone, and the two cross on a circle.
        let turned = SurfaceDef::cone(
            apex + direction * scale,
            direction,
            0.5 + 10.0 * tolerance.angular(),
        );
        check_both_orders(&cone, &turned, tolerance, SurfaceRelation::Transverse);
        check_both_orders(
            &cone,
            &SurfaceDef::cone(apex + direction * scale, direction, 0.75),
            tolerance,
            SurfaceRelation::Transverse,
        );

        // Apexes on different lines, or axes of different directions: refused, not guessed.
        let (right, _) = CurveDef::basis(direction);
        let off_axis = SurfaceDef::cone(apex + right * (0.5 * scale), direction, 0.5);
        assert_eq!(classify_surfaces(&cone, &off_axis, tolerance), None);
        let turned_axis = SurfaceDef::cone(apex, other_direction(), 0.5);
        assert_eq!(classify_surfaces(&cone, &turned_axis, tolerance), None);
    }
}

#[test]
fn free_form_and_unclassified_pairs_are_refused_rather_than_guessed() {
    let tolerance = Tolerance::for_scale(1.0);
    let plane = SurfaceDef::plane(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0));
    let swept = SurfaceDef::Extrusion {
        generator: Box::new(CurveDef::line(point(0.0, 0.0, 0.0), point(1.0, 0.0, 0.0))),
        direction: vector(0.0, 1.0, 0.0),
    };
    let spline = SurfaceDef::nurbs(
        NurbsSurface::new(
            1,
            1,
            vec![
                vec![point(0.0, 0.0, 0.0), point(0.0, 1.0, 0.0)],
                vec![point(1.0, 0.0, 0.0), point(1.0, 1.0, 0.0)],
            ],
            vec![vec![1.0, 1.0], vec![1.0, 1.0]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("a plane patch"),
    );

    assert_eq!(classify_surfaces(&plane, &swept, tolerance), None);
    assert_eq!(classify_surfaces(&plane, &spline, tolerance), None);
    assert_eq!(classify_surfaces(&swept, &spline, tolerance), None);
    assert_eq!(classify_surfaces(&swept, &swept, tolerance), None);
    assert_eq!(classify_surfaces(&spline, &spline, tolerance), None);

    // Mixed analytic pairs this classifier does not answer.
    let tube = SurfaceDef::cylinder(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    let ball = SurfaceDef::sphere(point(0.0, 0.0, 0.0), 1.0);
    let coned = SurfaceDef::cone(point(0.0, 0.0, 1.0), vector(0.0, 0.0, 1.0), 0.5);
    assert_eq!(classify_surfaces(&plane, &coned, tolerance), None);
    assert_eq!(classify_surfaces(&coned, &plane, tolerance), None);
    assert_eq!(classify_surfaces(&tube, &ball, tolerance), None);
    assert_eq!(classify_surfaces(&tube, &coned, tolerance), None);
    assert_eq!(classify_surfaces(&ball, &coned, tolerance), None);
}

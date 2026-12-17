//! A coedge states its rim in its face's parameter plane, over the same unit interval as its 3D edge.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{
    Coedge, EntityId, NurbsCurve, NurbsCurve2, PCurve, Point2, Point3, Sense, Vector2,
};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

fn close(found: Point2, expected: Point2, what: &str) {
    let off = found.x - expected.x;
    let off_y = found.y - expected.y;
    assert!(
        off.abs() <= 1e-12 && off_y.abs() <= 1e-12,
        "{what}: {found:?} is not {expected:?}"
    );
}

/// A rim that crosses a cylinder's seam runs from `0.75 τ` to `1.25 τ`: the parameter plane stores the
/// angle unwrapped, so the run is still monotone where the surface closes on itself.
#[test]
fn a_line_pcurve_reads_its_two_ends_and_its_middle() {
    let from = Point2::new(0.75 * TAU, 2.0);
    let to = Point2::new(1.25 * TAU, 2.0);
    let pcurve = PCurve::Line2 { from, to };
    close(pcurve.point_at(0.0), from, "t = 0");
    close(
        pcurve.point_at(0.5),
        Point2::new(TAU, 2.0),
        "t = 0.5 crosses the seam at one whole turn",
    );
    close(pcurve.point_at(1.0), to, "t = 1");
}

/// A negative span runs the arc the other way round, and a quarter turn is a quarter turn whichever way
/// it is walked.
#[test]
fn a_circle_pcurve_reads_its_ends_and_its_middle() {
    let centre = Point2::new(1.0, 2.0);
    let pcurve = PCurve::Circle2 {
        centre,
        radius: 0.5,
        start: 0.25 * PI,
        span: -0.5 * PI,
    };
    let at = |angle: f64| Point2::new(centre.x + 0.5 * angle.cos(), centre.y + 0.5 * angle.sin());
    close(pcurve.point_at(0.0), at(0.25 * PI), "t = 0");
    close(pcurve.point_at(0.5), at(0.0), "t = 0.5");
    close(
        pcurve.point_at(1.0),
        at(-0.25 * PI),
        "t = 1 runs the other way",
    );
}

/// The major axis is carried, so an ellipse whose axes are swapped is a different curve from one whose
/// axes are not: a rotated axis has to turn the parameterisation with it.
#[test]
fn an_ellipse_pcurve_turns_with_its_rotated_axis() {
    let centre = Point2::new(3.0, -1.0);
    let pcurve = PCurve::Ellipse2 {
        centre,
        // Major along +y: the minor axis is then -x.
        x_axis: Vector2::new(0.0, 1.0),
        major: 2.0,
        minor: 1.0,
        start: 0.0,
        span: TAU,
    };
    close(
        pcurve.point_at(0.0),
        Point2::new(3.0, 1.0),
        "t = 0 is the major axis",
    );
    close(
        pcurve.point_at(0.25),
        Point2::new(2.0, -1.0),
        "a quarter turn is the minor axis",
    );
    close(
        pcurve.point_at(0.5),
        Point2::new(3.0, -3.0),
        "a half turn is the major axis again, negated",
    );
    close(
        pcurve.point_at(1.0),
        Point2::new(3.0, 1.0),
        "a whole turn closes the ellipse",
    );
}

/// The unit quarter circle as a rational quadratic, stated on the knot domain `[2, 5]`: the case that
/// tells a remapping parameter from a forwarded one, because a raw `0.5` would read knot `0.5` (outside
/// the domain, clamped to the start) instead of knot `3.5`.
#[test]
fn a_nurbs_pcurve_reads_the_unit_interval_onto_its_own_knot_domain() {
    let curve = NurbsCurve2::new(
        2,
        vec![
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
        ],
        vec![1.0, FRAC_1_SQRT_2, 1.0],
        vec![2.0, 2.0, 2.0, 5.0, 5.0, 5.0],
    )
    .expect("a valid rational quadratic");
    assert_eq!(curve.domain(), [2.0, 5.0]);
    let pcurve = PCurve::Nurbs2(curve);
    close(pcurve.point_at(0.0), Point2::new(1.0, 0.0), "t = 0");
    close(
        pcurve.point_at(0.5),
        Point2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        "t = 0.5 is the 45 degree point, at knot 3.5",
    );
    close(pcurve.point_at(1.0), Point2::new(0.0, 1.0), "t = 1");
}

/// A pcurve that closes on itself — a rim round a bore, seen in the surface's plane — comes back to where
/// it started, still on a knot domain that is not the unit interval.
#[test]
fn a_closed_nurbs_pcurve_comes_back_to_where_it_started() {
    let r = FRAC_1_SQRT_2;
    let curve = NurbsCurve2::new(
        2,
        vec![
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
            Point2::new(-1.0, 1.0),
            Point2::new(-1.0, 0.0),
            Point2::new(-1.0, -1.0),
            Point2::new(0.0, -1.0),
            Point2::new(1.0, -1.0),
            Point2::new(1.0, 0.0),
        ],
        vec![1.0, r, 1.0, r, 1.0, r, 1.0, r, 1.0],
        vec![
            2.0, 2.0, 2.0, 2.75, 2.75, 3.5, 3.5, 4.25, 4.25, 5.0, 5.0, 5.0,
        ],
    )
    .expect("a valid closed rational quadratic");
    let spatial = NurbsCurve::new(
        curve.degree,
        curve
            .control
            .iter()
            .map(|p| Point3::new(p.x, p.y, 0.0))
            .collect(),
        curve.weights.clone(),
        curve.knots.clone(),
    )
    .expect("the same circle in space");
    let pcurve = PCurve::Nurbs2(curve);
    for t in [
        -1.0, 0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0, 2.0,
    ] {
        let expected = spatial.point_at(2.0 + 3.0 * t);
        assert_eq!(pcurve.point_at(t), Point2::new(expected.x, expected.y));
    }
    close(
        pcurve.point_at(0.625),
        Point2::new(-r, -r),
        "inside the third arc",
    );
    close(pcurve.point_at(0.0), Point2::new(1.0, 0.0), "t = 0");
    close(
        pcurve.point_at(0.25),
        Point2::new(0.0, 1.0),
        "one quarter round",
    );
    close(
        pcurve.point_at(0.75),
        Point2::new(0.0, -1.0),
        "three quarters round",
    );
    close(pcurve.point_at(1.0), Point2::new(1.0, 0.0), "t = 1 closes");
}

/// A spline a caller cannot evaluate is refused when it is stated, not when it is first asked a point.
#[test]
fn a_malformed_nurbs_pcurve_is_refused() {
    let refused = NurbsCurve2::new(
        1,
        vec![Point2::new(0.0, 0.0), Point2::new(1.0, 0.0)],
        vec![1.0, 1.0],
        vec![0.0, 0.0, 1.0],
    );
    assert!(
        refused.is_err(),
        "a knot vector of the wrong length is refused"
    );
}

fn coedge(pcurve: Option<PCurve>, sense: Sense) -> Coedge {
    Coedge {
        pcurve,
        edge: EntityId::new(7),
        sense,
    }
}

/// The pcurve runs the way its edge runs, so a reversed coedge reads both curves backwards — one rule, or a
/// face would be trimmed in one plane and built in the other.
#[test]
fn a_reversed_coedge_reads_its_pcurve_backwards() {
    let pcurve = PCurve::Line2 {
        from: Point2::new(0.0, 0.0),
        to: Point2::new(2.0, 0.0),
    };
    let forward = coedge(Some(pcurve.clone()), Sense::Forward);
    let reversed = coedge(Some(pcurve), Sense::Reversed);
    close(
        forward.pcurve_at(0.0).expect("the coedge states a pcurve"),
        Point2::new(0.0, 0.0),
        "forward at t = 0",
    );
    close(
        reversed.pcurve_at(0.0).expect("the coedge states a pcurve"),
        Point2::new(2.0, 0.0),
        "reversed at t = 0 is the forward end",
    );
    close(
        reversed.pcurve_at(1.0).expect("the coedge states a pcurve"),
        Point2::new(0.0, 0.0),
        "reversed at t = 1 is the forward start",
    );
    assert_eq!(coedge(None, Sense::Forward).pcurve_at(0.5), None);
}

/// A body written before a coedge carried its pcurve still loads: the datum is absent, not a default curve.
#[test]
fn a_coedge_written_without_a_pcurve_still_loads() {
    let written = serde_json::to_value(coedge(None, Sense::Forward)).expect("a coedge writes");
    let mut object = written
        .as_object()
        .expect("a coedge writes as an object")
        .clone();
    object.remove("pcurve");
    let back: Coedge =
        serde_json::from_value(object.into()).expect("a coedge reads without a pcurve");
    assert_eq!(back.pcurve, None);
}

/// Every variant a coedge can state comes back as the value it was.
#[test]
fn a_coedge_round_trips_the_pcurve_it_states() {
    let stated = PCurve::Ellipse2 {
        centre: Point2::new(0.0, 1.0),
        x_axis: Vector2::new(0.0, 1.0),
        major: 2.0,
        minor: 0.5,
        start: 0.0,
        span: TAU,
    };
    let coedge = coedge(Some(stated), Sense::Reversed);
    let text = serde_json::to_string(&coedge).expect("a coedge writes");
    let back: Coedge = serde_json::from_str(&text).expect("and reads back");
    assert_eq!(back, coedge);
}

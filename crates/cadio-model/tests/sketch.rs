//! A profile is a closed loop of lines and arcs, and its area is exact.
//!
//! The numbers here are closed-form values a person can check on paper: that is the
//! point of integrating segments instead of sampling an outline.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{
    NurbsError, Point2, Profile, ProfileError, ProjectedEdgeLink, Segment, SketchSpline, Turn,
};
use serde_json::json;

#[test]
fn a_rectangle_is_four_lines_around_a_region() {
    let profile = Profile::rectangle(40.0, 30.0);
    assert_eq!(profile.segments().len(), 4);
    assert!(profile.is_closed());
    assert!(profile.is_valid());
    assert!((profile.area() - 1200.0).abs() < 1e-9);
    assert_eq!(profile.as_rectangle(), Some((40.0, 30.0)));
    assert_eq!(profile.as_circle(), None);
}

#[test]
fn a_circle_is_one_full_arc() {
    let profile = Profile::circle(2.0);
    assert_eq!(profile.segments().len(), 1);
    assert!(profile.is_valid());
    assert!((profile.area() - std::f64::consts::PI * 4.0).abs() < 1e-9);
    assert_eq!(profile.as_circle(), Some(2.0));
    assert_eq!(profile.as_rectangle(), None);
}

#[test]
fn a_slot_is_exact_with_its_two_semicircular_ends() {
    // 30 long over the ends, 8 wide: a 22 x 8 rectangle plus two half discs of r = 4.
    let profile = Profile::slot(30.0, 8.0);
    assert_eq!(profile.segments().len(), 4);
    assert!(profile.is_valid());
    let expected = 22.0 * 8.0 + std::f64::consts::PI * 16.0;
    assert!(
        (profile.area() - expected).abs() < 1e-9,
        "{:?}",
        profile.area()
    );
}

#[test]
fn a_gap_makes_the_loop_closed_in_geometry_only() {
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(10.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 0.0),
            to: Point2::new(10.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 10.0),
            to: Point2::new(0.0, 10.0),
        },
    ]);
    assert!(!profile.is_closed());
    assert!(!profile.is_valid());
}

#[test]
fn an_arc_whose_end_is_off_its_circle_is_refused() {
    let profile = Profile::from_segments(vec![
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 5.0,
            from: Point2::new(5.0, 0.0),
            to: Point2::new(0.0, 4.0),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(0.0, 4.0),
            to: Point2::new(5.0, 0.0),
        },
    ]);
    assert!(
        !profile.is_valid(),
        "a stated radius must match its endpoints"
    );
}

#[test]
fn an_arc_past_a_half_turn_is_refused_unless_it_is_the_whole_circle() {
    // From (1, 0) to (-1, 0) the long way round: a full circle is allowed, three
    // quarters is not, because it is expressible as two arcs.
    let three_quarters = Profile::from_segments(vec![
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 1.0,
            from: Point2::new(1.0, 0.0),
            to: Point2::new(0.0, -1.0),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(0.0, -1.0),
            to: Point2::new(1.0, 0.0),
        },
    ]);
    assert!(!three_quarters.is_valid());
    assert!(Profile::circle(1.0).is_valid());
}

#[test]
fn a_counter_clockwise_loop_has_positive_area_and_a_clockwise_one_negative() {
    let ccw = Profile::rectangle(4.0, 6.0);
    assert!(ccw.signed_area() > 0.0);
    let reversed = Profile::from_segments(
        ccw.segments()
            .iter()
            .rev()
            .map(|s| match *s {
                Segment::Line { from, to } => Segment::Line { from: to, to: from },
                Segment::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    turn,
                } => Segment::Arc {
                    centre,
                    radius,
                    from: to,
                    to: from,
                    turn: match turn {
                        Turn::Ccw => Turn::Cw,
                        Turn::Cw => Turn::Ccw,
                    },
                },
            })
            .collect(),
    );
    assert!(reversed.signed_area() < 0.0);
    assert!((reversed.area() - ccw.area()).abs() < 1e-9);
}

/// Points in order, for the polyline constructor.
fn points(list: &[(f64, f64)]) -> Vec<Point2> {
    list.iter().map(|(x, y)| Point2::new(*x, *y)).collect()
}

#[test]
fn a_polyline_closes_itself_into_a_region() {
    // An L: two rectangles sharing a corner, drawn as six points.
    let l = Profile::polyline(&points(&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 6.0),
        (6.0, 6.0),
        (6.0, 12.0),
        (0.0, 12.0),
    ]))
    .expect("an L is a region");
    assert_eq!(l.segments().len(), 6, "six segments, the last one closing");
    assert!(l.is_valid());
    assert!((l.area() - (20.0 * 6.0 + 6.0 * 6.0)).abs() < 1e-9);
    assert_eq!(l.as_rectangle(), None, "an L is not a rectangle");
}

#[test]
fn a_polyline_keeps_a_concave_outline() {
    // A star-like cross: concave at four corners, and still one simple loop.
    let cross = Profile::polyline(&points(&[
        (1.0, 0.0),
        (3.0, 0.0),
        (3.0, 1.0),
        (4.0, 1.0),
        (4.0, 3.0),
        (3.0, 3.0),
        (3.0, 4.0),
        (1.0, 4.0),
        (1.0, 3.0),
        (0.0, 3.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ]))
    .expect("a cross is a region");
    assert!(cross.is_valid());
    // A vertical bar 2 x 4 plus a horizontal bar 4 x 2, sharing a 2 x 2 centre.
    assert!(
        (cross.area() - (8.0 + 8.0 - 4.0)).abs() < 1e-9,
        "{}",
        cross.area()
    );
}

#[test]
fn a_polyline_is_refused_for_the_reason_it_is_wrong() {
    // Fewer than three points bounds no region.
    assert_eq!(
        Profile::polyline(&points(&[])).expect_err("no points"),
        cadio_model::ProfileError::Empty
    );
    assert_eq!(
        Profile::polyline(&points(&[(0.0, 0.0)])).expect_err("one point"),
        cadio_model::ProfileError::NoArea
    );
    assert_eq!(
        Profile::polyline(&points(&[(0.0, 0.0), (1.0, 0.0)])).expect_err("two points"),
        cadio_model::ProfileError::NoArea
    );

    // Three points in a line bound no area either, and the check says so.
    assert_eq!(
        Profile::polyline(&points(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)])).expect_err("a line"),
        cadio_model::ProfileError::NoArea
    );

    // A repeated point is a segment of zero length, which a profile cannot carry.
    assert_eq!(
        Profile::polyline(&points(&[(0.0, 0.0), (2.0, 0.0), (2.0, 0.0), (2.0, 2.0)]))
            .expect_err("a repeated point"),
        cadio_model::ProfileError::ZeroLengthSegment
    );

    // A bow tie crosses itself. It is written counter-clockwise and with a non-zero signed
    // area, so the crossing is the reason it is refused and not an accident of area.
    assert_eq!(
        Profile::polyline(&points(&[(0.0, 0.0), (0.0, 1.0), (4.0, 0.0), (4.0, 2.0)]))
            .expect_err("a bow tie"),
        cadio_model::ProfileError::SelfCrossing
    );

    // A clockwise loop is refused rather than reversed behind the person's back.
    assert_eq!(
        Profile::polyline(&points(&[(0.0, 0.0), (0.0, 2.0), (2.0, 2.0), (2.0, 0.0)]))
            .expect_err("clockwise"),
        cadio_model::ProfileError::NotOriented
    );
}

#[test]
fn an_arc_through_three_points_turns_a_rectangle_into_a_bowed_outline() {
    // The top edge of a 20 x 10 rectangle, bulged upward as a semicircle of radius 10:
    // the region is the rectangle plus half the disc.
    let arc = Segment::arc_through(
        Point2::new(20.0, 10.0),
        Point2::new(10.0, 20.0),
        Point2::new(0.0, 10.0),
    )
    .expect("three points on a circle");
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(20.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(20.0, 0.0),
            to: Point2::new(20.0, 10.0),
        },
        arc,
        Segment::Line {
            from: Point2::new(0.0, 10.0),
            to: Point2::new(0.0, 0.0),
        },
    ]);
    profile
        .check()
        .expect("a closed, simple, counter-clockwise loop");
    let expected = 200.0 + std::f64::consts::PI * 100.0 * 0.5;
    assert!(
        (profile.area() - expected).abs() < 1e-9,
        "area {} against {expected}",
        profile.area()
    );
}

#[test]
fn three_points_on_a_line_are_refused_as_an_arc() {
    let problem = Segment::arc_through(
        Point2::new(0.0, 0.0),
        Point2::new(5.0, 0.0),
        Point2::new(10.0, 0.0),
    )
    .expect_err("a line is not an arc");
    assert_eq!(problem, ProfileError::ArcCollinear);
    assert_eq!(
        problem.words(),
        "three points on a line are a segment, not an arc"
    );
}

#[test]
fn an_arc_that_dips_across_the_outline_is_refused_as_a_crossing() {
    // A 20 x 2 strip whose top edge is an arc that dips below the bottom edge: the arc is the
    // minor one (it turns about 63 degrees), so it is not the sweep rule that refuses it — the
    // loop crosses itself, and the profile says so.
    let arc = Segment::arc_through(
        Point2::new(20.0, 2.0),
        Point2::new(10.0, -0.5),
        Point2::new(0.0, 2.0),
    )
    .expect("three points on a circle");
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(20.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(20.0, 0.0),
            to: Point2::new(20.0, 2.0),
        },
        arc,
        Segment::Line {
            from: Point2::new(0.0, 2.0),
            to: Point2::new(0.0, 0.0),
        },
    ]);
    assert_eq!(profile.check(), Err(ProfileError::SelfCrossing));
}

#[test]
fn an_arc_with_no_radius_is_refused() {
    // Three coincident points describe no circle, and a record that says radius zero does not
    // either: both are refused by name rather than given a radius of zero.
    assert!(
        Segment::arc_through(
            Point2::new(1.0, 1.0),
            Point2::new(1.0, 1.0),
            Point2::new(1.0, 1.0),
        )
        .is_err()
    );

    let zero = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(10.0, 0.0),
        },
        Segment::Arc {
            centre: Point2::new(5.0, 2.0),
            radius: 0.0,
            from: Point2::new(10.0, 0.0),
            to: Point2::new(0.0, 4.0),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(0.0, 4.0),
            to: Point2::new(0.0, 0.0),
        },
    ]);
    assert_eq!(zero.check(), Err(ProfileError::ArcRadius));
    assert_eq!(
        ProfileError::ArcRadius.words(),
        "an arc in the profile has no positive radius"
    );
}

#[test]
fn sketch_spline_evaluates_round_trips_and_validates() {
    let uniform = SketchSpline::uniform(
        Some("sp1".to_owned()),
        3,
        vec![
            Point2::new(0.0, 0.0),
            Point2::new(5.0, 10.0),
            Point2::new(15.0, 10.0),
            Point2::new(20.0, 0.0),
        ],
    )
    .expect("cubic uniform spline");
    uniform.validate().expect("valid spline");
    assert_eq!(uniform.domain(), [0.0, 1.0]);
    assert_eq!(uniform.point_at(0.0), Point2::new(0.0, 0.0));
    assert_eq!(uniform.point_at(1.0), Point2::new(20.0, 0.0));
    assert_eq!(uniform.sample(8).len(), 9);

    // Rational 2D quarter-circle arc matches exact radius 1.
    let quarter = SketchSpline::new(
        None,
        2,
        vec![
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
        ],
        vec![1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("rational quarter circle");
    let mid = quarter.point_at(0.5);
    assert!(((mid.x * mid.x + mid.y * mid.y).sqrt() - 1.0).abs() <= 1e-12);

    // Round-trip serialization and closed schema rejection.
    let val = serde_json::to_value(&uniform).unwrap();
    let back: SketchSpline = serde_json::from_value(val).unwrap();
    assert_eq!(back, uniform);
    assert!(serde_json::to_value(schemars::schema_for!(SketchSpline)).is_ok());

    assert!(
        serde_json::from_value::<SketchSpline>(json!({
            "degree": 1,
            "control_points": [{ "x": 0.0, "y": 0.0 }, { "x": 1.0, "y": 0.0 }],
            "weights": [1.0, 1.0],
            "knots": [0.0, 0.0, 1.0, 1.0],
            "extra": 1
        }))
        .is_err()
    );

    // Validation refusals.
    assert_eq!(
        SketchSpline::uniform(None, 0, vec![Point2::new(0.0, 0.0), Point2::new(1.0, 0.0)]),
        Err(NurbsError::Degree)
    );
    assert_eq!(
        SketchSpline::uniform(None, 3, vec![Point2::new(0.0, 0.0), Point2::new(1.0, 0.0)]),
        Err(NurbsError::TooFewControlPoints { direction: "curve" })
    );
    let bad_id = SketchSpline {
        id: Some(" ".to_owned()),
        ..uniform.clone()
    };
    assert!(bad_id.validate().is_err());
    let bad_weight = SketchSpline::new(
        None,
        1,
        vec![Point2::new(0.0, 0.0), Point2::new(1.0, 0.0)],
        vec![1.0, 0.0],
        vec![0.0, 0.0, 1.0, 1.0],
    );
    assert!(matches!(bad_weight, Err(NurbsError::Weight { .. })));
}

#[test]
fn projected_edge_link_round_trips_and_validates() {
    let link = ProjectedEdgeLink::new(
        Some("proj1".to_owned()),
        "b1",
        3,
        vec![Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)],
        vec![Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(10.0, 0.0),
        }],
    )
    .expect("valid projected edge link");
    link.validate().expect("validate passes");

    let val = serde_json::to_value(&link).unwrap();
    let back: ProjectedEdgeLink = serde_json::from_value(val).unwrap();
    assert_eq!(back, link);
    assert!(serde_json::to_value(schemars::schema_for!(ProjectedEdgeLink)).is_ok());

    // Unknown fields refused on ProjectedEdgeLink and Segment.
    assert!(
        serde_json::from_value::<ProjectedEdgeLink>(json!({
            "entity": "b1",
            "edge": 0,
            "points": [{ "x": 0.0, "y": 0.0 }],
            "extra": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<Segment>(json!({
            "kind": "line",
            "from": { "x": 0.0, "y": 0.0 },
            "to": { "x": 1.0, "y": 0.0 },
            "extra": 1
        }))
        .is_err()
    );

    // Semantic validation refusals.
    assert!(
        ProjectedEdgeLink::new(
            Some(" ".to_owned()),
            "b1",
            0,
            vec![Point2::default()],
            vec![]
        )
        .is_err()
    );
    assert!(ProjectedEdgeLink::new(None, " ", 0, vec![Point2::default()], vec![]).is_err());
    assert!(ProjectedEdgeLink::new(None, "b1", 0, vec![], vec![]).is_err());
    assert!(
        ProjectedEdgeLink::new(None, "b1", 0, vec![Point2::new(f64::NAN, 0.0)], vec![]).is_err()
    );
    assert!(
        ProjectedEdgeLink::new(
            None,
            "b1",
            0,
            vec![],
            vec![Segment::Arc {
                centre: Point2::new(0.0, 0.0),
                radius: 0.0,
                from: Point2::new(1.0, 0.0),
                to: Point2::new(0.0, 1.0),
                turn: Turn::Ccw,
            }]
        )
        .is_err()
    );
}

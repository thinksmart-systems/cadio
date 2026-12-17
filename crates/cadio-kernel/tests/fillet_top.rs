//! A constant-radius fillet on one convex top edge of a prism.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::Limit;
use cadio_kernel::fillet_top::fillet_top_edge;
use cadio_kernel::{extrude, mass, validate};
use cadio_model::{CurveDef, Profile, Tolerance};

fn plate() -> cadio_model::Body {
    extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a 20 x 10 x 10 plate")
}

#[test]
fn the_side_faces_lose_their_corners_to_quarter_circles() {
    // The arcs are the first thing to check: the long way round passes a topology check and
    // changes what the face contributes to every integral.
    let filleted = fillet_top_edge(&plate(), 0, 2.0, Tolerance::default()).expect("a fillet");
    let mut spans: Vec<f64> = filleted
        .curves
        .iter()
        .filter_map(|curve| match curve {
            CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .collect();
    spans.sort_by(f64::total_cmp);
    assert_eq!(spans.len(), 2, "two quarter circles, one per side face");
    for span in &spans {
        assert!(
            (span - std::f64::consts::FRAC_PI_2).abs() < 1e-9,
            "each arc is a quarter turn, not {span} radians"
        );
    }
}

#[test]
fn rounding_one_top_edge_removes_a_quarter_cylinder() {
    let body = plate();
    assert!((mass::volume(&body) - 2000.0).abs() < 1e-9);
    let filleted = fillet_top_edge(&body, 0, 2.0, Tolerance::default()).expect("a fillet");
    validate::validate(&filleted).expect("one closed manifold");

    let removed = 20.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (mass::volume(&filleted) - (2000.0 - removed)).abs() < 1e-9,
        "volume {} against {}",
        mass::volume(&filleted),
        2000.0 - removed
    );

    // The surface area, face by face: the cap lost the strip the fillet took, each side face
    // lost its corner square and gained the quarter disc, and the blend is a quarter cylinder.
    let expected_area = 200.0
        + 160.0
        + 160.0
        + 200.0
        + 2.0 * (96.0 + std::f64::consts::PI)
        + std::f64::consts::FRAC_PI_2 * 2.0 * 20.0;
    assert!(
        (mass::area(&filleted) - expected_area).abs() < 1e-9,
        "area {} against {expected_area}",
        mass::area(&filleted)
    );
    assert_eq!(
        filleted.shells[0].faces.len(),
        7,
        "four walls, two caps, one blend"
    );
    let cylinders = filleted
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Cylinder { .. }))
        .count();
    assert_eq!(cylinders, 1, "the fillet is the only curved face");
}

#[test]
fn the_removed_volume_follows_the_radius() {
    for radius in [0.5, 1.0, 2.0] {
        let filleted = fillet_top_edge(&plate(), 0, radius, Tolerance::default()).expect("built");
        let removed = 20.0 * radius * radius * (1.0 - std::f64::consts::PI / 4.0);
        assert!(
            (mass::volume(&filleted) - (2000.0 - removed)).abs() < 1e-9,
            "radius {radius}: {} against {}",
            mass::volume(&filleted),
            2000.0 - removed
        );
    }
}

#[test]
fn a_body_that_was_not_swept_from_a_profile_is_refused() {
    let boxed = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    let rounded = fillet_top_edge(&boxed, 0, 1.0, Tolerance::default()).expect("a fillet");
    // A body rebuilt by a boolean keeps no sweep, so it has no top edge to read.
    let mut rebuilt = rounded.clone();
    rebuilt.sweep = None;
    let refused =
        fillet_top_edge(&rebuilt, 0, 1.0, Tolerance::default()).expect_err("no sweep, no top edge");
    assert!(
        refused.to_string().contains("not swept from a profile"),
        "{refused}"
    );
}

#[test]
fn a_radius_longer_than_the_neighbouring_edge_is_refused() {
    // A prism taller than it is wide: the radius passes the height rule and fails the one
    // about the edge beside it.
    let tall = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(20.0),
        Limit::offset(20.0),
        Tolerance::default(),
    )
    .expect("a tall plate");
    let refused = fillet_top_edge(&tall, 0, 15.0, Tolerance::default())
        .expect_err("fifteen is longer than the side can give");
    assert!(
        refused.to_string().contains("longer than the edge beside"),
        "{refused}"
    );
}

#[test]
fn an_index_the_outline_does_not_have_is_refused() {
    let refused =
        fillet_top_edge(&plate(), 9, 1.0, Tolerance::default()).expect_err("no ninth segment");
    assert!(
        refused.to_string().contains("no segment with that index"),
        "{refused}"
    );
}

#[test]
fn a_second_fillet_is_refused_rather_than_silently_rebuilt() {
    let once = fillet_top_edge(&plate(), 0, 2.0, Tolerance::default()).expect("a fillet");
    let twice = fillet_top_edge(&once, 1, 2.0, Tolerance::default())
        .expect_err("a body that already carries a blend");
    assert!(
        twice.to_string().contains("already carries a blend"),
        "{twice}"
    );
}

#[test]
fn an_edge_beside_a_concave_corner_is_refused() {
    // An L: the inside corner is concave, and a fillet on the edge beside it lies in the notch.
    let l = Profile::from_segments(vec![
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(0.0, 0.0),
            to: cadio_model::Point2::new(20.0, 0.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(20.0, 0.0),
            to: cadio_model::Point2::new(20.0, 6.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(20.0, 6.0),
            to: cadio_model::Point2::new(6.0, 6.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(6.0, 6.0),
            to: cadio_model::Point2::new(6.0, 12.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(6.0, 12.0),
            to: cadio_model::Point2::new(0.0, 12.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(0.0, 12.0),
            to: cadio_model::Point2::new(0.0, 0.0),
        },
    ]);
    let body = extrude(
        &l,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("an L prism");
    // Segment 2 runs from (20,6) to (6,6); its start corner is the notch's inside corner.
    let refused =
        fillet_top_edge(&body, 2, 1.0, Tolerance::default()).expect_err("a concave corner");
    assert!(refused.to_string().contains("concave"), "{refused}");
}

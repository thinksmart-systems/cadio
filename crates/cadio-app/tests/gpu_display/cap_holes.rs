//! A cap with more than one hole, measured from the pieces drawn for it.

use cadio_app::session::Placement;
use cadio_app::session::display;
use cadio_kernel::capability::Limit;
use cadio_model::{Body, Point2, Profile, Segment, Tolerance};
use cadio_viewer::Vec3;

/// A square hole of half-width `1` centred at `(x, y)`, wound clockwise, which is a hole's way round.
fn square_hole(x: f64, y: f64) -> Vec<Segment> {
    let corners = [
        Point2::new(x - 1.0, y - 1.0),
        Point2::new(x - 1.0, y + 1.0),
        Point2::new(x + 1.0, y + 1.0),
        Point2::new(x + 1.0, y - 1.0),
    ];
    (0..4)
        .map(|i| Segment::Line {
            from: corners[i],
            to: corners[(i + 1) % 4],
        })
        .collect()
}

fn plate_with_two_holes() -> Body {
    cadio_kernel::extrude(
        &Profile::rectangle(24.0, 24.0)
            .with_holes(vec![square_hole(-6.0, 0.0), square_hole(6.0, 0.0)]),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a plate with two holes extrudes")
}

fn on_the_top_cap(piece: &[Vec3]) -> bool {
    piece.iter().all(|point| (point.z - 3.0).abs() < 1e-9)
}

fn inside(polygon: &[Vec3], x: f32, y: f32) -> bool {
    let mut within = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        if (a.y > y) != (b.y > y) && x < a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y) {
            within = !within;
        }
        j = i;
    }
    within
}

#[test]
fn a_cap_with_two_holes_paints_neither_hole() {
    let body = plate_with_two_holes();
    let entity = display::entity(&body, "f1", true, Placement::default());
    let cap: Vec<&Vec<Vec3>> = entity
        .faces
        .iter()
        .filter(|piece| on_the_top_cap(piece))
        .collect();
    assert!(!cap.is_empty(), "the cap is drawn");

    for (hole, centre) in [("left", (-6.0f32, 0.0f32)), ("right", (6.0f32, 0.0f32))] {
        let covered = cap
            .iter()
            .filter(|piece| inside(piece, centre.0, centre.1))
            .count();
        assert_eq!(
            covered,
            0,
            "the {hole} hole's centre is covered by {covered} of {} cap pieces: a band's rays run from \
             its own hole to the *outer* boundary, so one hole's pieces cross the other",
            cap.len()
        );
    }
}

/// An L-shaped cap is one concave loop: the renderer cuts a piece with a fan from its own first
/// point, so a concave piece paints outside itself.
#[test]
fn an_l_shaped_cap_is_drawn_from_convex_pieces() {
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(-6.0, -6.0),
            to: Point2::new(6.0, -6.0),
        },
        Segment::Line {
            from: Point2::new(6.0, -6.0),
            to: Point2::new(6.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(6.0, 0.0),
            to: Point2::new(0.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(0.0, 6.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 6.0),
            to: Point2::new(-6.0, 6.0),
        },
        Segment::Line {
            from: Point2::new(-6.0, 6.0),
            to: Point2::new(-6.0, -6.0),
        },
    ]);
    let body = cadio_kernel::extrude(
        &profile,
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("an L extrudes");
    let entity = display::entity(&body, "f1", true, Placement::default());
    let cap: Vec<&Vec<Vec3>> = entity
        .faces
        .iter()
        .filter(|piece| on_the_top_cap(piece))
        .collect();
    assert!(!cap.is_empty(), "the cap is drawn");

    // A ring is convex when every turn about its own normal goes the same way.
    let concave = cap
        .iter()
        .filter(|piece| {
            let count = piece.len();
            let normal = {
                let (one, two, three) = (piece[0], piece[1], piece[2]);
                (two - one).cross(three - one)
            };
            let mut turned = 0i32;
            for index in 0..count {
                let (a, b, c) = (
                    piece[index],
                    piece[(index + 1) % count],
                    piece[(index + 2) % count],
                );
                let cross = (b - a).cross(c - b);
                let sign = if cross.dot(normal) > 0.0 { 1 } else { -1 };
                if cross.length() > 1e-9 {
                    if turned == 0 {
                        turned = sign;
                    } else if sign != turned {
                        return true;
                    }
                }
            }
            false
        })
        .count();
    assert_eq!(
        concave,
        0,
        "{concave} of {} cap pieces are concave",
        cap.len()
    );
}

//! An extruded profile with a hole says so on both caps.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::{Limit, extrude};
use cadio_model::{Point2, Profile, Segment, SurfaceDef, Tolerance};

fn ring_of(radius: f64, sides: usize) -> Vec<Segment> {
    (0..sides)
        .map(|index| {
            let angle = |step: usize| {
                let turn = step as f64 / sides as f64 * std::f64::consts::TAU;
                Point2::new(radius * turn.cos(), radius * turn.sin())
            };
            // A hole is written the other way round from the outer boundary, and the chain still has to
            // run: each segment starts where the last one stopped.
            Segment::Line {
                from: angle(sides - index),
                to: angle(sides - index - 1),
            }
        })
        .collect()
}

#[test]
fn both_caps_of_an_extruded_plate_with_a_hole_state_it() {
    let profile = Profile::rectangle(20.0, 20.0).with_holes(vec![ring_of(5.0, 16)]);
    let body = extrude(
        &profile,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    let mut caps = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        if let Some(SurfaceDef::Plane { .. }) = body.surface(face.surface) {
            if face.loops.len() < 2 {
                continue;
            }
            caps += 1;
            assert!(
                face.states_holes(),
                "the cap has two loops and one is a hole"
            );
            assert_eq!(
                face.loops.iter().filter(|loop_| loop_.internal).count(),
                1,
                "exactly one of the cap's loops is the hole"
            );
            assert!(
                !face.outer_loop().expect("a boundary").internal,
                "the boundary is the square, not the ring"
            );
        }
    }
    assert_eq!(caps, 2, "both caps carry the hole");
}

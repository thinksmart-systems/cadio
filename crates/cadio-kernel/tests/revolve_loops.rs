//! A revolved ring says which of its loops is the hole — on **both** of its planar caps.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::revolve;
use cadio_model::{Axis, Plane, Point2, Point3, Profile, Segment, SurfaceDef, Tolerance, Vector3};

fn polygon(points: &[(f64, f64)]) -> Profile {
    let segments = (0..points.len())
        .map(|index| {
            let (from, to) = (points[index], points[(index + 1) % points.len()]);
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    Profile::from_segments(segments)
}

/// A hollow cylinder: the profile is a rectangle 1 to 3 out from the axis, 0 to 4 along it.
fn washer() -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    revolve(&profile, plane, Axis::Z, Tolerance::default()).expect("a washer")
}

#[test]
fn both_end_caps_of_a_revolved_ring_state_their_hole() {
    let body = washer();
    let mut caps = 0;
    let mut bands = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        match body.surface(face.surface) {
            Some(SurfaceDef::Plane { .. }) => {
                caps += 1;
                assert!(
                    face.states_holes(),
                    "an annulus has a hole: {:?}",
                    face.loops.len()
                );
                let holes = face.loops.iter().filter(|loop_| loop_.internal).count();
                assert_eq!(holes, 1, "exactly one loop of an annulus is the hole");
                assert!(
                    !face.outer_loop().expect("a boundary").internal,
                    "the loop the face calls its boundary is not the hole"
                );
            }
            Some(SurfaceDef::Cylinder { .. }) => {
                bands += 1;
                assert!(
                    face.loops.iter().all(|loop_| !loop_.internal),
                    "a band's two rims are both its boundary"
                );
            }
            _ => {}
        }
    }
    assert_eq!(caps, 2, "a washer has two planar caps");
    assert_eq!(bands, 2, "and two cylindrical bands");
}

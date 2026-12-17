//! Moving a body: the same shape, somewhere else.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_kernel::mass::volume;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance};

fn plate() -> cadio_model::Body {
    extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

#[test]
fn a_moved_body_keeps_its_volume_faces_and_edges() {
    let plate = plate();
    let moved = plate.translated([30.0, -12.0, 5.0]);
    assert!((volume(&moved) - volume(&plate)).abs() < 1e-9);
    assert_eq!(moved.face_count(), plate.face_count());
    assert_eq!(moved.edges.len(), plate.edges.len());
}

#[test]
fn every_point_the_body_is_described_by_moves() {
    let plate = plate();
    let offset = [30.0, -12.0, 5.0];
    let moved = plate.translated(offset);
    for (before, after) in plate.vertices.iter().zip(&moved.vertices) {
        assert!((after.point.x - (before.point.x + offset[0])).abs() < 1e-12);
        assert!((after.point.y - (before.point.y + offset[1])).abs() < 1e-12);
        assert!((after.point.z - (before.point.z + offset[2])).abs() < 1e-12);
        assert_eq!(before.id, after.id, "identity does not move");
    }
    // The sweep a fillet or a shell asks about moves with the body, so the fact stays true.
    let sweep = moved.sweep.expect("a swept body");
    assert!((sweep.plane.origin.x - offset[0]).abs() < 1e-12);
    assert!((sweep.plane.origin.z - offset[2]).abs() < 1e-12);
}

#[test]
fn a_plane_and_a_cylinder_keep_their_directions() {
    let plate = plate();
    let moved = plate.translated([5.0, 5.0, 5.0]);
    for (before, after) in plate.surfaces.iter().zip(&moved.surfaces) {
        match (before, after) {
            (
                cadio_model::SurfaceDef::Plane {
                    normal: one,
                    origin: one_origin,
                },
                cadio_model::SurfaceDef::Plane {
                    normal: other,
                    origin: other_origin,
                },
            ) => {
                assert_eq!(one, other, "a direction is not a place");
                assert!((other_origin.x - (one_origin.x + 5.0)).abs() < 1e-12);
            }
            (
                cadio_model::SurfaceDef::Cylinder { axis: one, .. },
                cadio_model::SurfaceDef::Cylinder { axis: other, .. },
            ) => {
                assert_eq!(one, other)
            }
            _ => {}
        }
    }
}

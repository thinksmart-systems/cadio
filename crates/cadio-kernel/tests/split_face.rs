//! A sampled loop splitting a planar face in two: a step that changes no volume.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::trim::split_face_with_loop;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Point3, Profile, SurfaceDef, Tolerance};

fn plate() -> cadio_model::Body {
    extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

fn top_face(body: &cadio_model::Body) -> cadio_model::EntityId {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            face.sense == cadio_model::Sense::Forward
                && matches!(body.surface(face.surface), Some(SurfaceDef::Plane { origin, .. }) if origin.z > 0.0)
        })
        .expect("the top face")
        .id
}

/// A 64-point circle on the top face splits it into a disc and a frame: the volume is the plate's
/// either way, the mesh still closes, and the face count goes up by one.
#[test]
fn splitting_a_face_with_a_loop_changes_no_volume() {
    let body = plate();
    let before = mass::volume(&body);
    let faces = body
        .shells
        .iter()
        .map(|shell| shell.faces.len())
        .sum::<usize>();
    let mut cut = Vec::new();
    for step in 0..64 {
        let angle = step as f64 / 64.0 * std::f64::consts::TAU;
        cut.push(Point3::new(6.0 * angle.cos(), 6.0 * angle.sin(), 4.0));
    }
    let split = split_face_with_loop(&body, top_face(&body), &cut, Tolerance::default())
        .expect("the face splits");
    let after = mass::volume(&split);
    assert!(
        (after - before).abs() <= before * 1e-9,
        "the split reads {after} against {before}"
    );
    let now = split
        .shells
        .iter()
        .map(|shell| shell.faces.len())
        .sum::<usize>();
    assert_eq!(now, faces + 1, "one face became two");
    let mesh = tessellate(&split, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the split body still closes");
    // Both pieces share the loop's edges, so the body is still one shell of edges each used twice.
    match cadio_kernel::validate::validate(&split) {
        Ok(()) => {}
        Err(error) => panic!("the split body must validate: {error:?}"),
    }
}

/// A loop that is not on the face's plane is refused, because it cannot cut a face it is not in.
#[test]
fn a_loop_off_the_face_is_refused() {
    let body = plate();
    let cut = vec![
        Point3::new(0.0, 0.0, 40.0),
        Point3::new(1.0, 0.0, 40.0),
        Point3::new(0.0, 1.0, 40.0),
    ];
    match split_face_with_loop(&body, top_face(&body), &cut, Tolerance::default()) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("plane"), "{reason}");
        }
        other => panic!("expected the plane refusal, got {other:?}"),
    }
}

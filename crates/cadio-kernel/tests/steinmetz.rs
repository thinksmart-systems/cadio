//! Two equal cylinders whose perpendicular axes meet: the boolean body, not just its curves.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate, tessellate_faces};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point3, Profile, Tolerance, Vector3};

fn cylinder(about_z: bool, radius: f64) -> Body {
    let plane = if about_z {
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
    } else {
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
    };
    extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// The bicylinder: its boundary is four lobe faces, each `16 r² / 4 = 100` mm² for `r = 5`, and its
/// volume is `16 r³ / 3 = 666.6667`. Every edge of the crossing lies on the cylinder it bounds, so the
/// body validates too: the mesh closes, weighs what the closed form says, and has nothing to refuse.
#[test]
fn two_crossing_cylinders_combine_into_the_steinmetz_solid() {
    let radius: f64 = 5.0;
    let body = combine_bodies(
        &cylinder(true, radius),
        &cylinder(false, radius),
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the entries intersect two curved bodies");
    let faces: usize = body.shells.iter().map(|shell| shell.faces.len()).sum();
    let areas: Vec<f64> = tessellate_faces(&body, Tolerance::default())
        .expect("faces")
        .into_iter()
        .map(|(_, triangles)| {
            triangles
                .iter()
                .map(|triangle| {
                    let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
                    let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
                    0.5 * ab.cross(ac).length()
                })
                .sum::<f64>()
        })
        .collect();
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let from_mesh = mesh_volume(&mesh);
    let closed = 16.0 / 3.0 * radius.powi(3);
    let lobe = 16.0 * radius * radius / 4.0;
    assert_eq!(faces, 4, "the solid is four lobe faces");
    for area in &areas {
        assert!(
            (area - lobe).abs() <= lobe * 1e-2,
            "a lobe face covers {area} against {lobe}"
        );
    }
    assert!(is_closed(&mesh), "the Steinmetz solid's mesh closes");
    assert!(
        (from_mesh - closed).abs() <= closed * 1e-2,
        "the mesh weighs {from_mesh} against {closed}"
    );
    // `general_fuse` carries the crossing as a curve on both cylinders, so there is no chord for
    // `CurveOffSurface` to refuse: the solid is valid as well as closed.
    assert_eq!(
        cadio_kernel::validate::validate(&body),
        Ok(()),
        "the Steinmetz solid validates cleanly"
    );
}

/// A face's loop carries each coedge's pcurve — the rim in the face's own parameters — so the side of a
/// rim is a fact about the face's own domain rather than a guess about the order its rims were built in.
#[test]
fn a_patch_face_carries_its_parameter_domain() {
    let body = combine_bodies(
        &cylinder(true, 5.0),
        &cylinder(false, 5.0),
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the entries intersect two curved bodies");
    let mut with_domain = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for loop_ in &face.loops {
            if loop_.coedges.iter().all(|coedge| coedge.pcurve.is_some()) {
                with_domain += 1;
                assert!(loop_.split.is_some(), "a band loop says where it turns");
            }
        }
    }
    assert_eq!(
        with_domain, 4,
        "every lobe face carries its (angle, height) domain"
    );
}

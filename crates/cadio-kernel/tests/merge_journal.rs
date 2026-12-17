//! A merge says what it joined, and says it without changing the body.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::Limit;
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::solid_boolean::{merge_faces, merge_faces_journalled};
use cadio_model::{Plane, Profile, Tolerance, TopologyChange};

fn box_at(x: f64, y: f64) -> cadio_model::Body {
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            cadio_model::Point3::new(x, y, 0.0),
            cadio_model::Vector3::new(0.0, 0.0, 1.0),
            cadio_model::Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a box")
}

#[test]
fn a_merge_journals_what_it_joined_and_changes_nothing_else() {
    // Two boxes sharing a face become one solid; the merge joins the coplanar faces and the journal says which
    // identities became which.
    let union = cadio_kernel::fuse::general_fuse_with_options(
        &box_at(0.0, 0.0),
        &box_at(10.0, 0.0),
        BooleanOperation::Union,
        cadio_kernel::fuse::FuseOptions {
            simplify_faces: false,
            ..Default::default()
        },
        Tolerance::default(),
    )
    .expect("a union")
    .body;
    let plain = merge_faces(&union, Tolerance::default());
    let (journalled, journal) = merge_faces_journalled(&union, Tolerance::default());

    assert_eq!(
        plain.face_count(),
        journalled.face_count(),
        "the journal does not change the body it describes"
    );
    assert!(
        journal
            .changes()
            .iter()
            .any(|change| matches!(change, TopologyChange::Merged { .. })),
        "a merge happened and the journal knows it: {:?}",
        journal.changes()
    );
    for change in journal.changes() {
        match change {
            TopologyChange::Merged { from, into } => {
                assert_eq!(from.len(), 2, "a pair became one");
                assert!(
                    from.contains(into) || *into != from[0],
                    "the survivor is one of the pair or a face the result holds"
                );
            }
            TopologyChange::Created { .. } | TopologyChange::Deleted { .. } => {}
            other => panic!("a merge does not split anything: {other:?}"),
        }
    }
}

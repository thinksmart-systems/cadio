//! An exported mesh is checked against the body it came from, not against itself.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, is_closed, mass, mesh_volume};
use cadio_model::{Profile, Tolerance};

#[test]
fn a_box_exported_to_stl_is_the_box() {
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");

    let text = cadio_exchange::write_ascii(&body, "mm", Tolerance::default()).expect("written");
    assert!(text.starts_with("solid cadio mm"), "{}", &text[..40]);
    assert_eq!(text.matches("facet normal").count(), 12, "two per face");
    assert!(text.trim_end().ends_with("endsolid cadio mm"));

    // The three invariants, measured on what the file says rather than on the mesh the
    // writer had in hand: a writer that emitted the wrong vertices with the right counts
    // would pass otherwise.
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert_eq!(parsed.len(), 12);
    assert!(is_closed(&parsed), "the file's triangles close the surface");
    assert!(
        (mesh_volume(&parsed) - mass::volume(&body)).abs() < 1e-9,
        "{} against {}",
        mesh_volume(&parsed),
        mass::volume(&body)
    );
    assert_eq!(text.matches("vertex").count(), parsed.len() * 3);
}

#[test]
fn a_cylinder_exports_a_closed_mesh_whose_volume_is_close() {
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let text = cadio_exchange::write_ascii(&body, "mm", Tolerance::default()).expect("written");
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert_eq!(text.matches("facet normal").count(), parsed.len());
    assert!(is_closed(&parsed), "the export closes when it is read back");
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&parsed);
    assert!(
        (meshed - exact).abs() / exact < 1e-3,
        "{meshed} against {exact}"
    );
}

#[test]
fn a_plate_with_a_hole_exports_a_closed_mesh_for_the_plate() {
    // The case that used to be refused: a face with a hole is bridged and clipped, so the
    // plate exports and its volume is the plate's, not the plate plus its bore.
    let hole: Vec<cadio_model::Segment> = cadio_model::Profile::circle(2.0).loops()[0]
        .iter()
        .map(|segment| match segment {
            cadio_model::Segment::Arc {
                centre,
                radius,
                from,
                to,
                ..
            } => cadio_model::Segment::Arc {
                centre: *centre,
                radius: *radius,
                from: *from,
                to: *to,
                turn: cadio_model::Turn::Cw,
            },
            other => *other,
        })
        .collect();
    let holed = extrude(
        &Profile::rectangle(20.0, 10.0).with_holes(vec![hole]),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    let text = cadio_exchange::write_ascii(&holed, "mm", Tolerance::default()).expect("written");
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert!(is_closed(&parsed), "the exported plate closes");
    let exact = mass::volume(&holed);
    let meshed = mesh_volume(&parsed);
    assert!(
        (meshed - exact).abs() / exact < 5e-3,
        "{meshed} against {exact}: the bore is cut out, not filled"
    );
}

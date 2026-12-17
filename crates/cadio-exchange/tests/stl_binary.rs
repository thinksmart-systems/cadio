//! A binary export is checked the way the ASCII one is: against the body it came from.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, is_closed, mass, mesh_volume, tessellate};
use cadio_model::{Profile, Tolerance};

/// A path in the temporary directory: an export test never writes into the repository.
fn scratch(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("cadio-exchange-stl-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a temporary directory");
    directory.join(name)
}

#[test]
fn a_box_written_as_binary_stl_is_the_box() {
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    let path = scratch("box.stl");
    cadio_exchange::write_binary(&path, &triangles, "mm").expect("written");

    // The header's own number, against the file's own length: a file that declares fewer
    // triangles than it holds, or more, is refused before it is read as a smaller shape.
    let bytes = std::fs::read(&path).expect("the written bytes");
    let declared = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    assert_eq!(declared, triangles.len());
    assert_eq!(bytes.len(), 84 + 50 * declared);

    let (parsed, unit) = cadio_exchange::read_binary(&path).expect("read back");
    assert_eq!(unit, "mm", "the header carries the unit and it reads back");
    assert_eq!(parsed.len(), triangles.len(), "two triangles per face");
    assert!(is_closed(&parsed), "the file's triangles close the surface");
    assert!(
        (mesh_volume(&parsed) - mass::volume(&body)).abs() < 1e-9,
        "{} against {}",
        mesh_volume(&parsed),
        mass::volume(&body)
    );
}

#[test]
fn a_cylinder_written_as_binary_stl_is_closed_and_close_in_volume() {
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    let path = scratch("cylinder.stl");
    cadio_exchange::write_binary(&path, &triangles, "mm").expect("written");

    let bytes = std::fs::read(&path).expect("the written bytes");
    let declared = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    assert_eq!(bytes.len(), 84 + 50 * declared);

    let (parsed, unit) = cadio_exchange::read_binary(&path).expect("read back");
    assert_eq!(unit, "mm");
    assert_eq!(parsed.len(), declared);
    assert!(is_closed(&parsed), "the export closes when it is read back");
    // Single precision is the format's, not ours: the coordinates are stored as f32.
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&parsed);
    assert!(
        (meshed - exact).abs() / exact < 1e-3,
        "{meshed} against {exact}"
    );
}

#[test]
fn a_file_whose_count_disagrees_with_its_length_is_refused() {
    let path = scratch("short.stl");
    let mut bytes = vec![b' '; 80];
    bytes[.."Cadio binary STL unit: mm".len()].copy_from_slice(b"Cadio binary STL unit: mm");
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&[0u8; 50]);
    std::fs::write(&path, &bytes).expect("written");

    let error = cadio_exchange::read_binary(&path).expect_err("one triangle, declared as two");
    assert_eq!(
        error.words(),
        "the header declares 2 triangles, which needs 184 bytes, but the file is 134 bytes"
    );
}

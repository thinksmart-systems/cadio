#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_exchange::{
    ThreeMfError, ThreeMfItem, ThreeMfObject, ThreeMfUnit, ieee_crc32, placement_to_transform,
    read_3mf, read_3mf_bytes, transform_to_placement, write_3mf, write_3mf_bytes,
};
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, is_closed, mass, mesh_volume, tessellate};
use cadio_model::{OccurrencePlacement, Point3, Profile, Tolerance, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("cadio-exchange-3mf-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn ieee_crc32_matches_standard_check_value() {
    assert_eq!(ieee_crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(ieee_crc32(b""), 0x0000_0000);
}

#[test]
fn box_round_trips_with_unit_color_volume_and_triangle_count() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box");
    let expected_tris = tessellate(&body, tol).expect("meshed");

    let objects = [ThreeMfObject {
        id: "plate_box".to_owned(),
        body: &body,
        color_srgb: Some([214, 72, 48]),
        mesh: None,
    }];
    let items = [ThreeMfItem {
        object_index: 0,
        placement: OccurrencePlacement::at_origin(),
    }];

    let path = scratch("box.3mf");
    write_3mf(&path, &objects, &items, Unit::Millimetre, tol).expect("write 3mf");

    let parsed = read_3mf(&path).expect("read 3mf");
    assert_eq!(parsed.unit, ThreeMfUnit::Millimeter);
    assert_eq!(parsed.model_unit(), Unit::Millimetre);
    assert_eq!(parsed.objects.len(), 1);
    assert_eq!(parsed.objects[0].name, "plate_box");
    assert_eq!(parsed.objects[0].color_srgb, Some([214, 72, 48]));
    assert_eq!(parsed.objects[0].triangles.len(), expected_tris.len());
    assert!(is_closed(&parsed.objects[0].triangles));
    assert!(
        (mesh_volume(&parsed.objects[0].triangles) - mass::volume(&body)).abs() < 1e-9,
        "mesh volume mismatch"
    );
}

#[test]
fn multi_body_cylinder_and_box_assembly_preserves_transforms_colors_and_units() {
    let tol = Tolerance::default();
    let box_body = extrude(
        &Profile::rectangle(16.0, 12.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("box");
    let cyl_body = extrude(
        &Profile::circle(5.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .expect("cylinder");

    let box_tris = tessellate(&box_body, tol).expect("box tris");
    let cyl_tris = tessellate(&cyl_body, tol).expect("cyl tris");

    let placement_a = OccurrencePlacement {
        x: 10.0,
        y: -4.5,
        z: 2.25,
        spin: 90.0,
        tilt: 0.0,
        roll: 0.0,
    };
    let placement_b = OccurrencePlacement {
        x: -12.0,
        y: 8.0,
        z: 5.5,
        spin: 35.0,
        tilt: 25.0,
        roll: -15.0,
    };

    let objects = [
        ThreeMfObject {
            id: "base_box".to_owned(),
            body: &box_body,
            color_srgb: Some([34, 139, 230]),
            mesh: None,
        },
        ThreeMfObject {
            id: "pin_cyl".to_owned(),
            body: &cyl_body,
            color_srgb: Some([64, 192, 87]),
            mesh: Some(cyl_tris.clone()),
        },
    ];
    let items = [
        ThreeMfItem {
            object_index: 0,
            placement: placement_a,
        },
        ThreeMfItem {
            object_index: 1,
            placement: placement_b,
        },
    ];

    let bytes = write_3mf_bytes(&objects, &items, Unit::Inch, tol).expect("write bytes");
    let parsed = read_3mf_bytes(&bytes).expect("read bytes");

    assert_eq!(parsed.unit, ThreeMfUnit::Inch);
    assert_eq!(parsed.model_unit(), Unit::Inch);
    assert_eq!(parsed.objects.len(), 2);
    assert_eq!(parsed.objects[0].name, "base_box");
    assert_eq!(parsed.objects[0].color_srgb, Some([34, 139, 230]));
    assert_eq!(parsed.objects[0].triangles.len(), box_tris.len());
    assert_eq!(parsed.objects[1].name, "pin_cyl");
    assert_eq!(parsed.objects[1].color_srgb, Some([64, 192, 87]));
    assert_eq!(parsed.objects[1].triangles.len(), cyl_tris.len());

    assert_eq!(parsed.items.len(), 2);
    for (got, expected) in [
        (parsed.items[0].placement, placement_a),
        (parsed.items[1].placement, placement_b),
    ] {
        assert!((got.x - expected.x).abs() < 1e-9);
        assert!((got.y - expected.y).abs() < 1e-9);
        assert!((got.z - expected.z).abs() < 1e-9);
        assert!((got.spin - expected.spin).abs() < 1e-9);
        assert!((got.tilt - expected.tilt).abs() < 1e-9);
        assert!((got.roll - expected.roll).abs() < 1e-9);
    }

    // Verify transformed meshes remain closed and preserve each solid's volume.
    let item0_tris = parsed.item_triangles(0).expect("item 0");
    let item1_tris = parsed.item_triangles(1).expect("item 1");
    assert!(is_closed(&item0_tris));
    assert!(is_closed(&item1_tris));
    assert!((mesh_volume(&item0_tris) - mesh_volume(&box_tris)).abs() < 1e-9);
    assert!((mesh_volume(&item1_tris) - mesh_volume(&cyl_tris)).abs() < 1e-9);

    // Verify 90-degree Z spin row-major transform maps (8, 0, 0) -> (10, 3.5, 2.25) = (10+0, -4.5+8, 2.25).
    let tf = placement_to_transform(placement_a);
    let p_in = Point3::new(8.0, 0.0, 0.0);
    let px = p_in.x * tf[0] + p_in.y * tf[3] + p_in.z * tf[6] + tf[9];
    let py = p_in.x * tf[1] + p_in.y * tf[4] + p_in.z * tf[7] + tf[10];
    let pz = p_in.x * tf[2] + p_in.y * tf[5] + p_in.z * tf[8] + tf[11];
    assert!((px - 10.0).abs() < 1e-9);
    assert!((py - 3.5).abs() < 1e-9);
    assert!((pz - 2.25).abs() < 1e-9);

    let back = transform_to_placement(tf);
    assert!((back.spin - 90.0).abs() < 1e-9);
}

#[test]
fn corrupted_crc32_is_refused_by_entry_name() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box");
    let objects = [ThreeMfObject {
        id: "cube".to_owned(),
        body: &body,
        color_srgb: None,
        mesh: None,
    }];
    let items = [ThreeMfItem {
        object_index: 0,
        placement: OccurrencePlacement::at_origin(),
    }];

    let mut bytes = write_3mf_bytes(&objects, &items, Unit::Centimetre, tol).expect("write");
    // Locate "<model" inside 3D/3dmodel.model payload and flip one character without updating CRC.
    let needle = b"<model";
    let pos = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("model tag in zip");
    bytes[pos + 1] ^= 0x01;

    let err = read_3mf_bytes(&bytes).expect_err("corrupted CRC must fail");
    match err {
        ThreeMfError::Zip {
            entry: Some(entry),
            what,
        } => {
            assert_eq!(entry, "3D/3dmodel.model");
            assert!(what.contains("CRC-32"), "unexpected error: {what}");
        }
        other => panic!("expected Zip CRC error, got {other:?}"),
    }
}

#[test]
fn out_of_range_build_item_is_refused() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box");
    let objects = [ThreeMfObject {
        id: "cube".to_owned(),
        body: &body,
        color_srgb: None,
        mesh: None,
    }];
    let items = [ThreeMfItem {
        object_index: 3,
        placement: OccurrencePlacement::at_origin(),
    }];
    let err =
        write_3mf_bytes(&objects, &items, Unit::Metre, tol).expect_err("out of range object_index");
    assert!(matches!(err, ThreeMfError::InvalidInput(_)));
}

#[test]
fn open_empty_and_inverted_meshes_are_explicitly_refused() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box");
    let closed_tris = tessellate(&body, tol).expect("box tris");
    let items = [ThreeMfItem {
        object_index: 0,
        placement: OccurrencePlacement::at_origin(),
    }];

    // 1. Empty mesh is refused.
    let empty_obj = [ThreeMfObject {
        id: "empty_shell".to_owned(),
        body: &body,
        color_srgb: None,
        mesh: Some(Vec::new()),
    }];
    let err = write_3mf_bytes(&empty_obj, &items, Unit::Millimetre, tol)
        .expect_err("empty mesh must be refused");
    match err {
        ThreeMfError::InvalidMesh { id, reason } => {
            assert_eq!(id, "empty_shell");
            assert!(reason.contains("no triangles"), "unexpected: {reason}");
        }
        other => panic!("expected InvalidMesh, got {other:?}"),
    }

    // 2. Open / non-manifold mesh (one triangle removed) is refused.
    let mut open_tris = closed_tris.clone();
    open_tris.pop();
    let open_obj = [ThreeMfObject {
        id: "open_shell".to_owned(),
        body: &body,
        color_srgb: None,
        mesh: Some(open_tris),
    }];
    let err = write_3mf_bytes(&open_obj, &items, Unit::Millimetre, tol)
        .expect_err("open mesh must be refused");
    match err {
        ThreeMfError::InvalidMesh { id, reason } => {
            assert_eq!(id, "open_shell");
            assert!(
                reason.contains("open") || reason.contains("non-manifold"),
                "unexpected: {reason}"
            );
        }
        other => panic!("expected InvalidMesh, got {other:?}"),
    }

    // 3. Inverted winding (negative enclosed volume) is refused.
    let inverted_tris: Vec<_> = closed_tris
        .iter()
        .map(|t| cadio_kernel::Triangle {
            a: t.a,
            b: t.c,
            c: t.b,
        })
        .collect();
    let inverted_obj = [ThreeMfObject {
        id: "inverted_shell".to_owned(),
        body: &body,
        color_srgb: None,
        mesh: Some(inverted_tris),
    }];
    let err = write_3mf_bytes(&inverted_obj, &items, Unit::Millimetre, tol)
        .expect_err("negative-volume mesh must be refused");
    match err {
        ThreeMfError::InvalidMesh { id, reason } => {
            assert_eq!(id, "inverted_shell");
            assert!(
                reason.contains("non-positive volume"),
                "unexpected: {reason}"
            );
        }
        other => panic!("expected InvalidMesh, got {other:?}"),
    }
}

#[test]
fn large_3mf_model_uses_deflate_compression_and_round_trips() {
    let tol = Tolerance::default();
    let cyl = extrude(
        &Profile::circle(15.0),
        Limit::offset(40.0),
        Limit::offset(40.0),
        tol,
    )
    .expect("cylinder");
    let objects = [ThreeMfObject {
        id: "cylinder".to_owned(),
        body: &cyl,
        color_srgb: Some([120, 130, 140]),
        mesh: None,
    }];
    let items = [ThreeMfItem {
        object_index: 0,
        placement: OccurrencePlacement::at_origin(),
    }];

    let bytes = write_3mf_bytes(&objects, &items, Unit::Millimetre, tol).expect("write deflated");
    assert!(
        bytes.len() < 40_000,
        "expected DEFLATE-compressed 3MF under 40 KB, got {} bytes",
        bytes.len()
    );
    let parsed = read_3mf_bytes(&bytes).expect("read deflated 3MF back");
    assert_eq!(parsed.objects.len(), 1);
    assert!(parsed.objects[0].triangles.len() >= 1000);
    assert_eq!(parsed.objects[0].color_srgb, Some([120, 130, 140]));
}

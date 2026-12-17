#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_exchange::{
    GltfError, GltfMaterial, GltfMeshObject, GltfNode, read_glb_summary, read_glb_summary_bytes,
    write_glb, write_glb_bytes, write_gltf, write_gltf_json,
};
use cadio_kernel::{Limit, Triangle, extrude, tessellate};
use cadio_model::{OccurrencePlacement, Point3, Profile, Tolerance, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-w21-gltf-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn glb_and_gltf_export_pack_metres_pbr_bounds_and_trs_transforms() {
    // 20x10x10 mm box centred at origin: [-10..10] x [-5..5] x [-5..5] mm.
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let triangles = tessellate(&body, body.tolerance).expect("tessellate");

    let materials = vec![GltfMaterial {
        name: "anodized_blue".to_owned(),
        base_color_factor: [0.1, 0.3, 0.9, 1.0],
        metallic_factor: 0.85,
        roughness_factor: 0.25,
    }];
    let meshes = vec![GltfMeshObject {
        name: "plate".to_owned(),
        triangles: triangles.clone(),
        material: 0,
    }];
    // Place two instances: one at origin, one shifted +100 mm along X and spun 90 deg about Z.
    let nodes = vec![
        GltfNode {
            name: "plate_origin".to_owned(),
            mesh: 0,
            placement: OccurrencePlacement::at_origin(),
        },
        GltfNode {
            name: "plate_rotated".to_owned(),
            mesh: 0,
            placement: OccurrencePlacement {
                x: 100.0,
                y: 0.0,
                z: 0.0,
                spin: 90.0,
                tilt: 0.0,
                roll: 0.0,
            },
        },
    ];

    let glb_path = scratch("scene.glb");
    write_glb(&glb_path, &meshes, &nodes, &materials, Unit::Millimetre).expect("write glb");

    let raw = std::fs::read(&glb_path).expect("read glb bytes");
    assert_eq!(&raw[0..4], b"glTF");
    assert_eq!(u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]), 2);
    let total_len = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    assert_eq!(total_len, raw.len());
    assert_eq!(&raw[16..20], b"JSON");

    let summary = read_glb_summary(&glb_path).expect("summary");
    assert_eq!(summary.generator, "cadio-exchange");
    assert_eq!(summary.mesh_count, 1);
    assert_eq!(summary.node_count, 2);
    assert_eq!(summary.material_count, 1);
    assert_eq!(summary.triangle_count, triangles.len());
    assert_eq!(summary.byte_length, raw.len());

    // Box at origin: [-0.01, 0.01] x [-0.005, 0.005] x [-0.005, 0.005] m.
    // Rotated 90 deg about Z at X=+0.100m: [0.095, 0.105] x [-0.010, 0.010] x [-0.005, 0.005] m.
    assert!((summary.bounds_min[0] - (-0.01)).abs() < 1e-5);
    assert!((summary.bounds_max[0] - 0.105).abs() < 1e-5);
    assert!((summary.bounds_min[1] - (-0.01)).abs() < 1e-5);
    assert!((summary.bounds_max[1] - 0.01).abs() < 1e-5);
    assert!((summary.bounds_min[2] - (-0.005)).abs() < 1e-5);
    assert!((summary.bounds_max[2] - 0.005).abs() < 1e-5);

    // Self-contained glTF JSON with embedded base64 buffer
    let gltf_path = scratch("scene.gltf");
    write_gltf(&gltf_path, &meshes, &nodes, &materials, Unit::Inch).expect("write gltf");
    let json = write_gltf_json(&meshes, &nodes, &materials, Unit::Inch).expect("gltf json");
    assert!(json.contains("\"version\":\"2.0\""));
    assert!(json.contains("\"pbrMetallicRoughness\""));
    assert!(json.contains("data:application/octet-stream;base64,"));
    assert!(json.contains("\"NORMAL\""));
    assert!(json.contains("\"POSITION\""));
    assert!(json.contains("\"min\":["));
    assert!(json.contains("\"max\":["));

    // Bytes helper matches file output
    let bytes = write_glb_bytes(&meshes, &nodes, &materials, Unit::Millimetre).expect("bytes");
    let summary2 = read_glb_summary_bytes(&bytes).expect("summary bytes");
    assert_eq!(summary2, summary);

    let _ = std::fs::remove_file(&glb_path);
    let _ = std::fs::remove_file(&gltf_path);
}

#[test]
fn gltf_refuses_unclosed_mesh_and_empty_scene_without_writing_files() {
    let open_tri = vec![Triangle {
        a: Point3::new(0.0, 0.0, 0.0),
        b: Point3::new(1.0, 0.0, 0.0),
        c: Point3::new(0.0, 1.0, 0.0),
    }];
    let materials = vec![GltfMaterial::default()];
    let bad_meshes = vec![GltfMeshObject {
        name: "open_sheet".to_owned(),
        triangles: open_tri,
        material: 0,
    }];
    let nodes = vec![GltfNode {
        name: "n0".to_owned(),
        mesh: 0,
        placement: OccurrencePlacement::at_origin(),
    }];

    let out_path = scratch("should_not_exist.glb");
    let _ = std::fs::remove_file(&out_path);
    let err = write_glb(&out_path, &bad_meshes, &nodes, &materials, Unit::Millimetre)
        .expect_err("unclosed mesh must be refused");
    assert!(matches!(err, GltfError::UnclosedMesh(_)));
    assert!(!out_path.exists(), "no file written on closure refusal");

    let empty_err = write_glb_bytes(&[], &nodes, &materials, Unit::Millimetre)
        .expect_err("empty meshes must be refused");
    assert!(matches!(empty_err, GltfError::InvalidInput(_)));
}

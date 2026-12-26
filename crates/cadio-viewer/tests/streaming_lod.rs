//! Integration tests for pure-std out-of-core mesh streaming, bounded LRU disk cache,
//! corrupt-cache recovery, and 6-plane frustum + screen-size LOD `StreamingBvh`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::f32::consts::TAU;
use std::fs;
use std::path::PathBuf;

use cadio_viewer::instancing::{DefinitionId, DefinitionMesh, LodTier, transform_bounds};
use cadio_viewer::streaming::{
    BvhOccurrence, CodecError, ContentDigest, DiskMeshCache, FrustumPlanes, LodPolicy,
    MeshCacheKey, StreamingBvh, decode_definition_mesh, encode_definition_mesh,
    hash_definition_mesh, hash_scene_entity, mesh_resident_bytes,
};
use cadio_viewer::{
    Bounds, CameraState, Emphasis, EntityId, Projection, SceneBand, SceneCurve, SceneEntity, Vec3,
    Viewport, wound_outward,
};

struct TempCacheDir(PathBuf);

impl TempCacheDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-streaming-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp cache dir");
        Self(dir)
    }
}

impl Drop for TempCacheDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_cylinder_entity(name: &str, radius: f32, height: f32) -> SceneEntity {
    let half = height * 0.5;
    let top_ring = wound_outward(
        vec![
            Vec3::new(-radius, -radius, half),
            Vec3::new(radius, -radius, half),
            Vec3::new(radius, radius, half),
            Vec3::new(-radius, radius, half),
        ],
        Vec3::new(0.0, 0.0, 1.0),
    );
    let bottom_ring = wound_outward(
        vec![
            Vec3::new(-radius, -radius, -half),
            Vec3::new(-radius, radius, -half),
            Vec3::new(radius, radius, -half),
            Vec3::new(radius, -radius, -half),
        ],
        Vec3::new(0.0, 0.0, -1.0),
    );
    let band = SceneBand {
        low: Vec3::new(0.0, 0.0, -half),
        low_radius: radius,
        high: Vec3::new(0.0, 0.0, half),
        high_radius: radius,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: TAU,
        outward: true,
    };
    SceneEntity {
        id: EntityId::new(name),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![top_ring, bottom_ring],
        face_owners: vec![0, 1],
        face_normals: vec![Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -1.0)],
        face_axes: vec![None, None],
        edges: vec![SceneCurve::arc(
            Vec3::new(0.0, 0.0, half),
            Vec3::new(0.0, 0.0, 1.0),
            radius,
            0.0,
            TAU,
        )],
        bands: vec![band],
        band_owners: vec![2],
        edge_owners: vec![0],
    }
}

fn translate_mat(tx: f32, ty: f32, tz: f32) -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [tx, ty, tz, 1.0],
    ]
}

#[test]
fn sha256_known_vector_and_cadm_codec_roundtrip_and_corruption_detection() {
    // FIPS 180-4 test vector: SHA-256("abc")
    let digest = ContentDigest::sha256(b"abc");
    assert_eq!(
        digest.to_hex(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(ContentDigest::from_hex(&digest.to_hex()), Some(digest));

    let entity = make_cylinder_entity("shaft", 6.0, 20.0);
    let cam = CameraState::new(Vec3::ZERO, 120.0);
    let vp = Viewport::new(1024.0, 768.0);
    let mesh = DefinitionMesh::from_local_entity(
        DefinitionId::new("shaft"),
        LodTier::Medium,
        &entity,
        &cam,
        vp,
    );

    let encoded1 = encode_definition_mesh(&mesh);
    let encoded2 = encode_definition_mesh(&mesh);
    assert_eq!(encoded1, encoded2, "CADM encoding must be K0 bit-identical");

    let decoded = decode_definition_mesh(&encoded1).expect("decode valid CADM");
    assert_eq!(decoded, mesh);
    assert_eq!(hash_definition_mesh(&decoded), hash_definition_mesh(&mesh));

    // Corrupt payload byte -> checksum mismatch
    let mut flipped = encoded1.clone();
    let mid = flipped.len() - 5;
    flipped[mid] ^= 0x01;
    assert_eq!(
        decode_definition_mesh(&flipped),
        Err(CodecError::ChecksumMismatch)
    );

    // Truncated payload -> length mismatch or truncated
    let truncated = &encoded1[..encoded1.len() - 10];
    assert!(matches!(
        decode_definition_mesh(truncated),
        Err(CodecError::PayloadLengthMismatch { .. } | CodecError::Truncated)
    ));

    // Bad magic -> InvalidMagic
    let mut bad_magic = encoded1.clone();
    bad_magic[0] = b'X';
    assert!(matches!(
        decode_definition_mesh(&bad_magic),
        Err(CodecError::InvalidMagic(_))
    ));
}

#[test]
fn disk_mesh_cache_enforces_lru_budget_reloads_from_disk_and_recovers_corrupt_entries() {
    let dir = TempCacheDir::new("lru-corrupt");
    let cam = CameraState::new(Vec3::ZERO, 150.0);
    let vp = Viewport::new(1280.0, 720.0);

    // Build 12 distinct definitions so we can size the budget to hold ~3 meshes at once.
    let mut entities = Vec::new();
    let mut reference_meshes = Vec::new();
    let mut keys = Vec::new();
    for i in 0..12usize {
        let def_id = DefinitionId::new(format!("def_{i:02}"));
        let entity = make_cylinder_entity(def_id.as_str(), 4.0 + i as f32 * 0.5, 12.0 + i as f32);
        let digest = hash_scene_entity(&def_id, LodTier::Medium, &entity);
        let mesh =
            DefinitionMesh::from_local_entity(def_id.clone(), LodTier::Medium, &entity, &cam, vp);
        keys.push(MeshCacheKey::new(def_id, digest, LodTier::Medium));
        entities.push(entity);
        reference_meshes.push(mesh);
    }

    let single_mesh_bytes = mesh_resident_bytes(&reference_meshes[0]);
    let budget = single_mesh_bytes * 3 + 64;
    let mut cache = DiskMeshCache::new(&dir.0, budget).expect("init DiskMeshCache");

    // Load all 12 definitions: forces >= 9 evictions while never exceeding `budget`.
    for i in 0..12 {
        let entity = &entities[i];
        let key = &keys[i];
        let mesh = cache
            .get_or_load(key, || {
                DefinitionMesh::from_local_entity(
                    key.definition_id.clone(),
                    key.lod,
                    entity,
                    &cam,
                    vp,
                )
            })
            .expect("load def");
        assert_eq!(mesh, &reference_meshes[i]);
        let stats = cache.stats();
        assert!(
            stats.resident_bytes <= budget,
            "resident bytes {} exceeded budget {}",
            stats.resident_bytes,
            budget
        );
    }
    let stats_after_first = cache.stats();
    assert!(stats_after_first.peak_resident_bytes <= budget);
    assert!(stats_after_first.eviction_count >= 9);
    assert_eq!(stats_after_first.disk_write_count, 12);
    assert_eq!(stats_after_first.regeneration_count, 12);

    // Re-load an evicted entry (`keys[0]`): must come from disk without regenerating!
    assert!(!cache.contains_resident(&keys[0]));
    let reloaded = cache
        .get_or_load(&keys[0], || {
            panic!("evicted intact entry must reload from disk, not regenerate")
        })
        .expect("reload from disk");
    assert_eq!(reloaded, &reference_meshes[0]);
    assert_eq!(cache.stats().cache_hit_disk_count, 1);
    assert_eq!(cache.stats().disk_read_count, 1);

    // Corrupt `keys[1]` on disk (flip payload bytes) and `keys[2]` (truncate) while evicted.
    cache.evict_all_unpinned();
    let path1 = cache.disk_path(keys[1].digest, keys[1].lod);
    let mut bytes1 = fs::read(&path1).expect("read cached file 1");
    let idx = bytes1.len() - 4;
    bytes1[idx] ^= 0xff;
    fs::write(&path1, &bytes1).expect("write corrupted file 1");

    let path2 = cache.disk_path(keys[2].digest, keys[2].lod);
    let bytes2 = fs::read(&path2).expect("read cached file 2");
    fs::write(&path2, &bytes2[..20]).expect("write truncated file 2");

    for i in [1usize, 2usize] {
        let entity = &entities[i];
        let key = &keys[i];
        let recovered = cache
            .get_or_load(key, || {
                DefinitionMesh::from_local_entity(
                    key.definition_id.clone(),
                    key.lod,
                    entity,
                    &cam,
                    vp,
                )
            })
            .expect("recover corrupt cache entry");
        assert_eq!(recovered, &reference_meshes[i]);
    }
    assert_eq!(cache.stats().corrupt_recovery_count, 2);

    // Subsequent reload of healed `keys[1]` after eviction must hit disk cleanly.
    cache.evict_all_unpinned();
    let healed = cache
        .get_or_load(&keys[1], || panic!("healed entry must hit disk cleanly"))
        .expect("disk hit after recovery");
    assert_eq!(healed, &reference_meshes[1]);
}

#[test]
fn streaming_bvh_has_zero_false_negatives_and_culls_out_of_frustum_subtrees() {
    let local = Bounds::new(Vec3::new(-4.0, -4.0, -4.0), Vec3::new(4.0, 4.0, 4.0));
    let mut occurrences = Vec::with_capacity(2_500);
    let mut idx = 0usize;
    for gy in 0..50 {
        for gx in 0..50 {
            let x = (gx as f32 - 25.0) * 30.0;
            let y = (gy as f32 - 25.0) * 30.0;
            let z = ((gx + gy) % 5) as f32 * 10.0;
            let model_mat = translate_mat(x, y, z);
            let world_bounds = transform_bounds(local, model_mat);
            occurrences.push(BvhOccurrence {
                occurrence_index: idx,
                entity_id: EntityId::new(&format!("occ_{idx}")),
                definition_id: DefinitionId::new(format!("def_{}", idx % 20)),
                local_bounds: local,
                world_bounds,
                model_mat,
            });
            idx += 1;
        }
    }

    let bvh = StreamingBvh::build(occurrences.clone());
    assert_eq!(bvh.len(), 2_500);

    // Exact global world bounds parity against brute-force union.
    let expected_bounds = occurrences
        .iter()
        .map(|o| o.world_bounds)
        .reduce(Bounds::union);
    assert_eq!(bvh.world_bounds(), expected_bounds);

    let viewport = Viewport::new(1280.0, 720.0);
    for projection in [Projection::Perspective, Projection::Orthographic] {
        let mut cam = CameraState::new(Vec3::new(0.0, 0.0, 20.0), 180.0);
        cam.set_projection(projection);
        cam.set_orbit(0.45, 0.35);

        let frustum = FrustumPlanes::from_camera(&cam, viewport).expect("extract frustum");
        let res1 = bvh.visible_occurrences(&frustum, &cam, viewport, LodPolicy::default());
        let res2 = bvh.visible_occurrences(&frustum, &cam, viewport, LodPolicy::default());
        assert_eq!(res1, res2, "BVH query must be K0 bit-identical");

        // Brute-force oracle: exact 100% parity with zero false negatives.
        let expected_indices: Vec<usize> = occurrences
            .iter()
            .filter(|o| frustum.intersects_bounds(o.world_bounds))
            .map(|o| o.occurrence_index)
            .collect();
        let actual_indices: Vec<usize> = res1.visible.iter().map(|v| v.occurrence_index).collect();
        assert_eq!(
            actual_indices, expected_indices,
            "BVH frustum culling must have 0 false negatives and exact parity ({projection:?})"
        );

        assert!(
            res1.subtrees_culled > 0,
            "tight camera view must cull out-of-frustum subtrees ({projection:?})"
        );
        assert!(
            res1.visible.len() < occurrences.len() / 2,
            "expected significant frustum culling reduction ({projection:?}), got {}/{}",
            res1.visible.len(),
            occurrences.len()
        );
    }
}

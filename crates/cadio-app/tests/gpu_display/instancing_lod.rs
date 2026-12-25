//! GPU shared `DefinitionId` instancing, screen-size LOD tier bucketing, and exact
//! `(occurrence_id, local_face_owner)` ID-buffer picking parity tests.

use std::collections::BTreeMap;

use cadio_app::gpu::{GpuPickHit, Renderer};
use cadio_app::session::{Registry, Session, UiSnapshot, builtin, program};
use cadio_viewer::{CameraState, LodTier, NamedView, SceneEntity, Vec3, Viewport};
use serde_json::json;

fn call(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|e| panic!("command `{id}` failed: {e}"))
        .result
}

/// Project an interior point of one upward-facing (`+Z`) face of `entity` into viewport pixels.
fn project_top_face(
    entity: &SceneEntity,
    camera: &CameraState,
    viewport: Viewport,
) -> Option<([f32; 2], u32)> {
    for (piece, ring) in entity.faces.iter().enumerate() {
        let Some(normal) = entity.face_normals.get(piece).copied() else {
            continue;
        };
        if normal.z <= 0.85 || ring.len() < 3 {
            continue;
        }
        let centre =
            ring.iter().copied().fold(Vec3::ZERO, |acc, p| acc + p) * (1.0 / ring.len() as f32);
        let projected = camera.project(centre, viewport)?;
        let owner = entity.face_owners.get(piece).copied().unwrap_or(piece) as u32;
        return Some(([projected.screen.x, projected.screen.y], owner));
    }
    None
}

#[test]
fn thousand_occurrence_assembly_reduces_gpu_vertex_memory_and_buckets_lods() {
    let Some(renderer) = Renderer::new(640, 480) else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let registry = Registry::new(builtin());
    let mut builder = Session::new();

    // 20 unique definitions (cylinders + boxes) instantiated 50 times each = 1,000 occurrences.
    let mut def_ids = Vec::with_capacity(20);
    for i in 0..20usize {
        let res = if i == 0 {
            // Large foreground housing cylinder placed near the camera for LodTier::Fine.
            call(
                &registry,
                &mut builder,
                "doc.create_cylinder",
                json!({ "radius": 28.0, "height": 40.0 }),
            )
        } else if i < 12 {
            // Cylindrical fasteners and rollers exercising curved-band LOD tiers.
            call(
                &registry,
                &mut builder,
                "doc.create_cylinder",
                json!({ "radius": 2.5 + (i as f64) * 0.25, "height": 8.0 + (i as f64) * 0.5 }),
            )
        } else {
            call(
                &registry,
                &mut builder,
                "doc.create_body",
                json!({
                    "width": 10.0 + (i as f64),
                    "height": 8.0,
                    "above": 6.0,
                    "plane": "xy"
                }),
            )
        };
        def_ids.push(res["id"].as_str().expect("def id").to_owned());
    }

    // Place 50 occurrences per definition = 1,000 occurrences spanning near, mid, and far distances.
    for (d_idx, def_id) in def_ids.iter().enumerate() {
        let count = 50u32;
        if d_idx == 0 {
            // First instance close to origin for foreground Fine LOD; rest stepped back in depth.
            call(
                &registry,
                &mut builder,
                cadio_model::commands::PATTERN_LINEAR,
                json!({
                    "definition": def_id,
                    "direction": [0.0, 1.0, 0.0],
                    "count": count,
                    "spacing": 90.0,
                    "offset": [0.0, 0.0, 0.0]
                }),
            );
        } else {
            call(
                &registry,
                &mut builder,
                cadio_model::commands::PATTERN_LINEAR,
                json!({
                    "definition": def_id,
                    "direction": [1.0, 0.0, 0.0],
                    "count": count,
                    "spacing": 30.0,
                    "offset": [-750.0, 140.0 + (d_idx as f64) * 140.0, 0.0]
                }),
            );
        }
    }

    // Replay into a clean session with no undo baggage.
    let saved = program::save(&builder);
    let session = program::replay(&registry, &saved).expect("replay 1,000-occ assembly");

    // Perspective camera looking from close in front of occurrence 0 across the deep field so
    // foreground housing gets Fine (>= 120px), mid-ground gets Medium, far fasteners get Coarse.
    let viewport = Viewport::new(800.0, 600.0);
    let mut camera = CameraState::new(Vec3::new(0.0, 0.0, 15.0), 140.0);
    camera.set_z_up(true);
    camera.set_orbit(0.0, 0.25);
    let matrix = camera.view_projection(viewport).expect("view projection");

    let instanced_scene = session.instanced_scene(&camera, viewport);
    assert_eq!(
        instanced_scene.instances.len(),
        1_000,
        "all 1,000 placed occurrences must be instanced while hidden definitions stay excluded"
    );
    assert_eq!(instanced_scene.unique_definition_count(), 20);

    let lods = instanced_scene.lod_histogram();
    eprintln!(
        "1,000-occ LOD histogram: coarse={} medium={} fine={}",
        lods.get(&LodTier::Coarse).copied().unwrap_or(0),
        lods.get(&LodTier::Medium).copied().unwrap_or(0),
        lods.get(&LodTier::Fine).copied().unwrap_or(0),
    );
    assert!(
        lods.get(&LodTier::Fine).copied().unwrap_or(0) >= 1,
        "foreground housing must select LodTier::Fine"
    );
    assert!(
        lods.get(&LodTier::Coarse).copied().unwrap_or(0) >= 100,
        "distant fasteners must select LodTier::Coarse"
    );

    let instanced_mesh = renderer.upload_instanced(&instanced_scene, &camera);
    let report = instanced_mesh.memory_report();
    eprintln!(
        "1,000-occ GPU instancing: batches={} unique_defs={} shared_vbytes={} inst_bytes={} uninst_vbytes={} v_ratio={:.4} total_ratio={:.4}",
        report.definition_batches,
        report.unique_definitions,
        report.shared_face_vertex_bytes,
        report.instance_buffer_bytes,
        report.uninstanced_face_vertex_bytes,
        report.vertex_memory_ratio,
        report.total_memory_ratio,
    );
    assert!(
        report.vertex_memory_ratio <= 0.15,
        "shared instanced vertex bytes must be <= 15% of uninstanced, got {:.2}%",
        report.vertex_memory_ratio * 100.0
    );
    assert!(
        report.total_memory_ratio <= 0.15,
        "shared vertices + instance table bytes must stay <= 15% of uninstanced, got {:.2}%",
        report.total_memory_ratio * 100.0
    );

    // Verify rendering executes cleanly and produces non-empty painted pixels.
    let pixels = renderer.render_instanced(&instanced_mesh, matrix);
    let painted = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0)
        .count();
    assert!(
        painted > 500,
        "instanced GPU render must paint visible assembly pixels, got {painted}"
    );
}

#[test]
fn instanced_gpu_id_buffer_pick_matches_uninstanced_across_occurrences_and_rotations() {
    let Some(renderer) = Renderer::new(640, 480) else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let registry = Registry::new(builtin());
    let mut session = Session::new();

    let box_def = call(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 16.0, "height": 14.0, "above": 8.0, "plane": "xy" }),
    )["id"]
        .as_str()
        .expect("box id")
        .to_owned();
    let cyl_def = call(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 6.0, "height": 12.0 }),
    )["id"]
        .as_str()
        .expect("cyl id")
        .to_owned();

    // Place 8 occurrences (4 boxes + 4 cylinders) with mixed translations and rotations.
    for (i, (def, x, y, spin)) in [
        (&box_def, -45.0, -25.0, 0.0),
        (&box_def, 0.0, -25.0, 30.0),
        (&box_def, 45.0, -25.0, 45.0),
        (&box_def, 90.0, -25.0, 90.0),
        (&cyl_def, -45.0, 25.0, 0.0),
        (&cyl_def, 0.0, 25.0, 15.0),
        (&cyl_def, 45.0, 25.0, 60.0),
        (&cyl_def, 90.0, 25.0, 120.0),
    ]
    .into_iter()
    .enumerate()
    {
        let _ = i;
        call(
            &registry,
            &mut session,
            cadio_model::commands::OCCURRENCE,
            json!({
                "definition": def,
                "x": x,
                "y": y,
                "z": 0.0,
                "spin": spin
            }),
        );
    }

    let viewport = Viewport::new(640.0, 480.0);
    let bounds = session.scene_bounds().expect("assembly bounds");
    {
        let cam = session.view_mut().camera_mut();
        cam.set_named_view(NamedView::Iso);
        cam.fit(bounds, viewport);
    }
    let camera = *session.view().camera();
    let matrix = camera.view_projection(viewport).expect("view projection");

    let flat_scene = session.scene_shared();
    let inst_scene = session.instanced_scene(&camera, viewport);

    let flat_mesh = renderer.upload_studio_shared(&flat_scene, &camera, viewport, false);
    let inst_mesh = renderer.upload_instanced(&inst_scene, &camera);

    assert_eq!(flat_mesh.entity_count(), 8);
    assert_eq!(inst_mesh.entity_count(), 8);
    assert_eq!(inst_scene.unique_definition_count(), 2);

    // World AABB parity: transformed local-AABB union encloses exact flat bounds (exact on Z).
    let inst_bounds = inst_scene.world_bounds().expect("instanced world bounds");
    assert!(inst_bounds.min.x <= bounds.min.x + 1e-3);
    assert!(inst_bounds.min.y <= bounds.min.y + 1e-3);
    assert!(inst_bounds.max.x >= bounds.max.x - 1e-3);
    assert!(inst_bounds.max.y >= bounds.max.y - 1e-3);
    assert!((inst_bounds.min.z - bounds.min.z).abs() < 1e-3);
    assert!((inst_bounds.max.z - bounds.max.z).abs() < 1e-3);

    let drawn: Vec<&SceneEntity> = flat_scene
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|e| cadio_app::gpu::drawn(e))
        .collect();

    let mut matched: BTreeMap<String, GpuPickHit> = BTreeMap::new();
    for entity in &drawn {
        let (pt, expected_face) =
            project_top_face(entity, &camera, viewport).expect("visible top face");
        let flat_hit = renderer
            .pick_logical(&flat_mesh, matrix, pt, [viewport.width, viewport.height])
            .unwrap_or_else(|| panic!("expected uninstanced pick on {}", entity.id));
        let inst_hit = renderer
            .pick_instanced_logical(&inst_mesh, matrix, pt, [viewport.width, viewport.height])
            .unwrap_or_else(|| panic!("expected instanced pick on {}", entity.id));

        assert_eq!(
            inst_hit, flat_hit,
            "instanced GPU pick must match uninstanced pick identically for {}",
            entity.id
        );
        assert_eq!(inst_hit.entity_id, entity.id);
        assert_eq!(inst_hit.face_index, expected_face);
        matched.insert(entity.id.to_string(), inst_hit);
    }
    assert_eq!(matched.len(), 8);

    // Background corner must return None identically.
    assert_eq!(
        renderer.pick_instanced_entity(&inst_mesh, matrix, 2, 2),
        None
    );

    // Section clipping invalidation must drop clipped faces identically.
    let (sample_pt, _) = project_top_face(drawn[0], &camera, viewport).expect("sample");
    renderer.set_section_plane([0.0, 0.0, 1.0, 100.0]);
    assert_eq!(
        renderer.pick_instanced_logical(
            &inst_mesh,
            matrix,
            sample_pt,
            [viewport.width, viewport.height]
        ),
        None,
        "section-clipped instanced face must not be picked"
    );
}

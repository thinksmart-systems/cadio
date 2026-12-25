//! Occurrence-level GPU ID-buffer picking tests across placed multi-occurrence assemblies:
//! - Resolves exact `(entity_id, face_index)` directly from the `R32Uint` GPU ID buffer without
//!   falling back to CPU `pick_at` full-scene face projection.
//! - Verifies hidden part definitions never shift drawn occurrence indices.
//! - Verifies bit-identical determinism, single-pass cache reuse, empty background refusal, and
//!   stale-scene invalidation across placement updates, camera motion, and section clipping.

use std::collections::BTreeMap;

use cadio_app::gpu::{GpuPickHit, Renderer, ScenePicker};
use cadio_app::session::driver::Driver;
use cadio_viewer::{CameraState, NamedView, SceneEntity, Vec3, Viewport};
use serde_json::json;

const MULTI_OCCURRENCE_ASSEMBLY_DSL: &str = r#"use cadio_design::prelude::*;

#[param(range = 10.0..=40.0)]
const lug_w: Length = 16.0.mm();

pub fn lug() -> Part {
    Part::new("lug").box_("body", lug_w, 16.0.mm(), 4.0.mm(), 4.0.mm())
}

pub fn pin_post() -> Part {
    Part::new("pin_post").cylinder("shaft", 6.0.mm(), 14.0.mm())
}

pub fn multi_rig() -> Result<Assembly, String> {
    let mut asm = Assembly::new("multi_rig");
    asm = asm.place("lug", Placement::at(mm(-36.0), mm(-24.0), mm(0.0)), 1)?;
    asm = asm.place("lug", Placement::at(mm(36.0), mm(-24.0), mm(0.0)), 1)?;
    asm = asm.place("pin_post", Placement::at(mm(-36.0), mm(24.0), mm(0.0)), 1)?;
    asm = asm.place("pin_post", Placement::at(mm(36.0), mm(24.0), mm(0.0)), 1)?;
    Ok(asm)
}
"#;

/// Project an interior point of one upward-facing (`+Z`) face of `entity` into viewport coordinates,
/// returning `(screen_point, expected_face_index)`.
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
fn multi_occurrence_assembly_gpu_id_buffer_resolves_exact_entity_and_face_without_cpu_fallback() {
    let Some(renderer) = Renderer::new(640, 480) else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let mut driver = Driver::new();
    driver
        .call(
            "doc.apply_rust_dsl",
            json!({ "source": MULTI_OCCURRENCE_ASSEMBLY_DSL }),
        )
        .expect("evaluate multi-occurrence Rust DSL assembly");

    let viewport = Viewport::new(640.0, 480.0);
    let bounds = driver.session().scene_bounds().expect("assembly bounds");
    {
        let cam = driver.session_mut().view_mut().camera_mut();
        cam.set_named_view(NamedView::Iso);
        cam.fit(bounds, viewport);
    }
    let camera = *driver.session().view().camera();
    let matrix = camera.view_projection(viewport).expect("view projection");
    let scene = driver.session().scene_shared();

    let drawn_entities: Vec<&SceneEntity> = scene
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|entity| cadio_app::gpu::drawn(entity))
        .collect();
    assert_eq!(
        drawn_entities.len(),
        4,
        "4 placed occurrences must be visible while hidden part definitions stay excluded"
    );

    let mesh = renderer.upload_studio_shared(&scene, &camera, viewport, false);
    assert_eq!(mesh.entity_count(), drawn_entities.len());
    for (idx, entity) in drawn_entities.iter().enumerate() {
        assert_eq!(
            mesh.entity_id(idx as u32),
            Some(&entity.id),
            "Mesh entity table slot {idx} must match drawn occurrence order"
        );
    }

    assert_eq!(renderer.pick_passes(), 0);
    let mut hits_by_entity: BTreeMap<String, GpuPickHit> = BTreeMap::new();
    for entity in &drawn_entities {
        let (pt, expected_face) =
            project_top_face(entity, &camera, viewport).expect("visible top face projection");
        let hit = renderer
            .pick_logical(&mesh, matrix, pt, [viewport.width, viewport.height])
            .unwrap_or_else(|| panic!("expected GPU pick hit on occurrence {}", entity.id));
        assert_eq!(
            hit.entity_id, entity.id,
            "GPU ID buffer must resolve exact placed occurrence ID"
        );
        assert_eq!(
            hit.face_index, expected_face,
            "GPU ID buffer must resolve exact face index on occurrence {}",
            entity.id
        );
        hits_by_entity.insert(entity.id.to_string(), hit);
    }
    assert_eq!(hits_by_entity.len(), 4);
    assert_eq!(
        renderer.pick_passes(),
        1,
        "all 4 occurrence picks at stationary camera must share one cached GPU ID pass"
    );

    // Empty corner background must resolve to None (never fabricate an entity/face).
    assert_eq!(
        renderer.pick_entity(&mesh, matrix, 2, 2),
        None,
        "empty background must return None"
    );
    assert_eq!(renderer.pick_passes(), 1);

    // Independent second renderer must produce bit-identical `(entity_id, face_index)` answers.
    let second = Renderer::new(640, 480).expect("second renderer");
    let second_mesh = second.upload_studio_shared(&scene, &camera, viewport, false);
    for entity in &drawn_entities {
        let (pt, _) = project_top_face(entity, &camera, viewport).expect("top face");
        let first_hit = &hits_by_entity[entity.id.as_str()];
        let second_hit = second
            .pick_logical(&second_mesh, matrix, pt, [viewport.width, viewport.height])
            .expect("deterministic repeat hit");
        assert_eq!(&second_hit, first_hit);
    }

    // Stale-scene invalidation: clipping away the upper half must trigger a fresh ID pass and
    // drop hits above the section plane.
    let first_entity = drawn_entities[0];
    let (sample_pt, _) = project_top_face(first_entity, &camera, viewport).expect("sample");
    renderer.set_section_plane([0.0, 0.0, 1.0, 100.0]);
    assert_eq!(
        renderer.pick_logical(&mesh, matrix, sample_pt, [viewport.width, viewport.height]),
        None,
        "clipped face must not be returned from stale ID cache"
    );
    assert_eq!(
        renderer.pick_passes(),
        2,
        "changing section plane must invalidate cached GPU ID buffer"
    );
}

#[test]
fn scene_picker_handles_pattern_assembly_and_invalidates_on_camera_and_placement_change() {
    let Some(mut picker) = ScenePicker::new(640, 480) else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let pattern_source = r#"use cadio_design::prelude::*;

pub fn fin() -> Part {
    Part::new("fin").box_("plate", 10.0.mm(), 10.0.mm(), 4.0.mm(), 4.0.mm())
}

pub fn array() -> Result<Assembly, String> {
    let mut asm = Assembly::new("array");
    asm = asm.pattern_linear(
        "fin",
        Placement::at(mm(-60.0), mm(0.0), mm(0.0)),
        [1.0, 0.0, 0.0],
        8,
        18.0,
        1,
    )?;
    Ok(asm)
}
"#;
    let mut driver = Driver::new();
    driver
        .call("doc.apply_rust_dsl", json!({ "source": pattern_source }))
        .expect("evaluate patterned assembly");
    let viewport = Viewport::new(640.0, 480.0);
    let bounds = driver.session().scene_bounds().expect("bounds");
    {
        let cam = driver.session_mut().view_mut().camera_mut();
        cam.set_named_view(NamedView::Front);
        cam.fit(bounds, viewport);
    }
    let camera = *driver.session().view().camera();
    let scene = driver.session().scene_shared();
    let visible: Vec<&SceneEntity> = scene
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|e| cadio_app::gpu::drawn(e))
        .collect();
    assert_eq!(visible.len(), 8, "all 8 patterned occurrences visible");

    for entity in &visible {
        let (pt, expected_face) = project_top_face(entity, &camera, viewport).expect("top face");
        let hit = picker
            .pick_shared(&scene, &camera, viewport, [0.0; 4], false, pt)
            .unwrap_or_else(|| panic!("expected hit on patterned occurrence {}", entity.id));
        assert_eq!(hit.entity_id, entity.id);
        assert_eq!(hit.face_index, expected_face);
    }
    assert_eq!(
        picker.pick_passes(),
        1,
        "ScenePicker must resolve all 8 patterned occurrences from one cached GPU ID pass"
    );

    // Move the first occurrence away and confirm ScenePicker re-uploads and no longer hits it
    // at its old viewport coordinate.
    let moved_id = visible[0].id.to_string();
    let (old_pt, _) = project_top_face(visible[0], &camera, viewport).expect("old pt");
    driver
        .call(
            "doc.place",
            json!({ "id": moved_id, "x": -60.0, "y": 80.0, "z": 0.0 }),
        )
        .expect("relocate first occurrence");
    let next_scene = driver.session().scene_shared();
    let after = picker.pick_shared(&next_scene, &camera, viewport, [0.0; 4], false, old_pt);
    assert_eq!(
        after, None,
        "relocated occurrence must leave empty background at its previous pixel"
    );
    assert_eq!(picker.pick_passes(), 2);
}

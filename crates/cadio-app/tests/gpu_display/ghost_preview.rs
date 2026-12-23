//! GPU 3D Ghost Preview pass verification: unchanged opaque geometry + translucent emerald
//! added delta + translucent Signal Vermilion removed delta.

use cadio_app::gpu::{GhostDeltaKind, GhostPreviewEntry, Renderer, linear};
use cadio_viewer::{
    CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport, wound_outward,
};
use std::sync::Arc;

fn box_entity(name: &str, centre: Vec3, half: Vec3) -> SceneEntity {
    let min = centre - half;
    let max = centre + half;
    let c = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);

    let p000 = c(min.x, min.y, min.z);
    let p100 = c(max.x, min.y, min.z);
    let p110 = c(max.x, max.y, min.z);
    let p010 = c(min.x, max.y, min.z);
    let p001 = c(min.x, min.y, max.z);
    let p101 = c(max.x, min.y, max.z);
    let p111 = c(max.x, max.y, max.z);
    let p011 = c(min.x, max.y, max.z);

    let faces = vec![
        wound_outward(vec![p001, p101, p111, p011], Vec3::new(0.0, 0.0, 1.0)),
        wound_outward(vec![p000, p010, p110, p100], Vec3::new(0.0, 0.0, -1.0)),
        wound_outward(vec![p000, p100, p101, p001], Vec3::new(0.0, -1.0, 0.0)),
        wound_outward(vec![p010, p011, p111, p110], Vec3::new(0.0, 1.0, 0.0)),
        wound_outward(vec![p000, p001, p011, p010], Vec3::new(-1.0, 0.0, 0.0)),
        wound_outward(vec![p100, p110, p111, p101], Vec3::new(1.0, 0.0, 0.0)),
    ];

    SceneEntity {
        id: EntityId::new(name),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: (0..6).collect(),
        face_normals: Vec::new(),
        face_axes: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        edges: Vec::new(),
        edge_owners: Vec::new(),
    }
}

#[test]
fn gpu_ghost_preview_renders_added_emerald_and_removed_vermilion_over_unchanged() {
    let (width, height) = (300, 180);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("skipping gpu ghost preview test: no wgpu adapter available");
        return;
    };

    let unchanged = box_entity(
        "unchanged",
        Vec3::new(-24.0, 0.0, 0.0),
        Vec3::new(6.0, 6.0, 6.0),
    );
    let added = Arc::new(box_entity(
        "added_rib",
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(6.0, 6.0, 6.0),
    ));
    let removed = Arc::new(box_entity(
        "removed_boss",
        Vec3::new(24.0, 0.0, 0.0),
        Vec3::new(6.0, 6.0, 6.0),
    ));

    let vp = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Front);
    let all_bounds = unchanged
        .bounds()
        .unwrap()
        .union(added.bounds().unwrap())
        .union(removed.bounds().unwrap());
    camera.fit(all_bounds, vp);

    let mesh = renderer.upload(&[unchanged], &camera, vp);
    let tokens = cadio_app::theme::tokens(false);
    let entries = vec![
        GhostPreviewEntry {
            entity: added.clone(),
            kind: GhostDeltaKind::Added,
            rgba: linear(tokens.ok.r, tokens.ok.g, tokens.ok.b, 0.50),
        },
        GhostPreviewEntry {
            entity: removed.clone(),
            kind: GhostDeltaKind::Removed,
            rgba: linear(tokens.accent.r, tokens.accent.g, tokens.accent.b, 0.50),
        },
    ];

    renderer.set_studio_backdrop(false);
    renderer.set_camera(&camera);
    renderer.set_ghost_preview(&entries, &camera, vp);
    let (total, added_v, removed_v) = renderer.ghost_preview_counts();
    assert!(total > 0 && added_v > 0 && removed_v > 0);
    assert_eq!(total, added_v + removed_v);

    let matrix = camera.view_projection(vp).expect("usable camera");
    let frame = renderer.render(&mesh, matrix);

    // Sample the projected centers of the added (emerald) and removed (vermilion) boxes.
    // `renderer.render` returns BGRA bytes.
    let sample_rgb = |world: Vec3| -> [u8; 3] {
        let p = camera.project(world, vp).expect("world point projects");
        let x = (p.screen.x.round() as u32).clamp(0, width - 1);
        let y = (p.screen.y.round() as u32).clamp(0, height - 1);
        let idx = ((y * width + x) * 4) as usize;
        [frame[idx + 2], frame[idx + 1], frame[idx]]
    };

    let added_px = sample_rgb(Vec3::new(0.0, 0.0, 0.0));
    let removed_px = sample_rgb(Vec3::new(24.0, 0.0, 0.0));

    assert!(
        added_px[1] > added_px[0] + 10,
        "added ghost delta must tint emerald green (G > R): {added_px:?}"
    );
    assert!(
        removed_px[0] > removed_px[1] + 20 && removed_px[0] > removed_px[2] + 20,
        "removed ghost delta must tint Signal Vermilion (R > G, B): {removed_px:?}"
    );

    // Clearing ghost preview resets vertex counts to zero.
    renderer.set_ghost_preview(&[], &camera, vp);
    assert_eq!(renderer.ghost_preview_counts(), (0, 0, 0));
}

#[test]
fn gpu_ghost_preview_renders_over_transmissive_unchanged_body() {
    let (width, height) = (300, 180);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("skipping transmissive ghost preview test: no wgpu adapter available");
        return;
    };

    let unchanged = box_entity(
        "unchanged",
        Vec3::new(-24.0, 0.0, 0.0),
        Vec3::new(6.0, 6.0, 6.0),
    );
    let added = Arc::new(box_entity(
        "added_rib",
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(6.0, 6.0, 6.0),
    ));
    let removed = Arc::new(box_entity(
        "removed_boss",
        Vec3::new(24.0, 0.0, 0.0),
        Vec3::new(6.0, 6.0, 6.0),
    ));

    let vp = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Front);
    let all_bounds = unchanged
        .bounds()
        .unwrap()
        .union(added.bounds().unwrap())
        .union(removed.bounds().unwrap());
    camera.fit(all_bounds, vp);

    let scene = [unchanged];
    let mesh = renderer.upload(&scene, &camera, vp);
    let mut overrides = std::collections::BTreeMap::new();
    overrides.insert("unchanged".to_owned(), "clear_acrylic".to_owned());
    renderer.apply_entity_materials(&scene, &overrides);

    let tokens = cadio_app::theme::tokens(false);
    let entries = vec![
        GhostPreviewEntry {
            entity: added,
            kind: GhostDeltaKind::Added,
            rgba: linear(tokens.ok.r, tokens.ok.g, tokens.ok.b, 0.50),
        },
        GhostPreviewEntry {
            entity: removed,
            kind: GhostDeltaKind::Removed,
            rgba: linear(tokens.accent.r, tokens.accent.g, tokens.accent.b, 0.50),
        },
    ];

    renderer.set_studio_backdrop(false);
    renderer.set_camera(&camera);
    renderer.set_ghost_preview(&entries, &camera, vp);

    let matrix = camera.view_projection(vp).expect("usable camera");
    let frame = renderer.render(&mesh, matrix);
    let sample_rgb = |world: Vec3| -> [u8; 3] {
        let p = camera.project(world, vp).expect("world point projects");
        let x = (p.screen.x.round() as u32).clamp(0, width - 1);
        let y = (p.screen.y.round() as u32).clamp(0, height - 1);
        let idx = ((y * width + x) * 4) as usize;
        [frame[idx + 2], frame[idx + 1], frame[idx]]
    };

    let added_px = sample_rgb(Vec3::new(0.0, 0.0, 0.0));
    let removed_px = sample_rgb(Vec3::new(24.0, 0.0, 0.0));

    assert!(
        added_px[1] > added_px[0] + 10,
        "transmissive path must still render added emerald ghost delta: {added_px:?}"
    );
    assert!(
        removed_px[0] > removed_px[1] + 20 && removed_px[0] > removed_px[2] + 20,
        "transmissive path must still render removed vermilion ghost delta: {removed_px:?}"
    );
}
